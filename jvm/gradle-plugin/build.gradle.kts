import com.vanniktech.maven.publish.GradlePublishPlugin
import java.util.zip.ZipFile
import org.gradle.api.attributes.plugin.GradlePluginApiVersion
import org.gradle.plugin.compatibility.compatibility

plugins {
    id("com.gradle.plugin-publish") version "2.2.1"
    id("robusta.plugin-setup")
}

// The published artifact name. Pinned rather than derived from the project
// name: this module became `:gradle-plugin` inside a multi-project build, and
// the coordinate a consumer already depends on must not follow it.
val publishedArtifactId = "robusta-gradle-plugin"
val minimumGradleVersion = "7.3"
val latestGradle8Version = "8.14.5"
val compatibilityGradleVersions = listOf(
    minimumGradleVersion,
    "8.1",
    latestGradle8Version,
    gradle.gradleVersion,
).distinct()
val consumerJvmVersions = listOf(PLUGIN_JAVA_VERSION, 11, BUILD_JAVA_VERSION)

base {
    archivesName = publishedArtifactId
}

listOf("apiElements", "runtimeElements").forEach { configurationName ->
    configurations.named(configurationName) {
        attributes {
            attribute(
                GradlePluginApiVersion.GRADLE_PLUGIN_API_VERSION_ATTRIBUTE,
                objects.named(minimumGradleVersion),
            )
        }
    }
}

val projectLicense = repositoryRoot.resolve("LICENSE")

dependencies {
    testImplementation(gradleApi())
    testImplementation(gradleTestKit())
}

gradlePlugin {
    website = "https://github.com/robusta-rs/robusta"
    vcsUrl = "https://github.com/robusta-rs/robusta"
    plugins {
        create("robusta") {
            id = "rs.robusta"
            implementationClass = "rs.robusta.gradle.RobustaPlugin"
            displayName = "Robusta"
            description = project.description
            tags.set(listOf("java", "formatter", "linter", "code-quality"))
            compatibility {
                features {
                    configurationCache = true
                }
            }
        }
    }
    testSourceSets(sourceSets["functionalTest"])
}

// TestKit injects the built jar rather than the class directories, so the plugin
// under test reads its version from the manifest, as a published one does, and
// carries the classes `jar` packages from `common`.
tasks.pluginUnderTestMetadata {
    pluginClasspath.setFrom(tasks.jar)
}

mavenPublishing {
    configure(GradlePublishPlugin())
    coordinates(group.toString(), publishedArtifactId, version.toString())

    pom {
        name.set("Robusta Gradle Plugin")
        description.set(project.description)
    }
}

val verifyDistributionLicenses = tasks.register("verifyDistributionLicenses") {
    description = "Verifies the license files shipped in the plugin jar."
    group = LifecycleBasePlugin.VERIFICATION_GROUP
    dependsOn(tasks.jar)
    inputs.files(projectLicense)
    inputs.file(tasks.jar.flatMap { it.archiveFile })
    doLast {
        ZipFile(tasks.jar.get().archiveFile.get().asFile).use { archive ->
            mapOf(
                "META-INF/LICENSE" to projectLicense,
            ).forEach { (path, expected) ->
                val entry = requireNotNull(archive.getEntry(path)) {
                    "Plugin jar is missing $path"
                }
                val actual = archive.getInputStream(entry).use { it.readBytes() }
                require(actual.contentEquals(expected.readBytes())) {
                    "Plugin jar contains stale $path"
                }
            }
        }
    }
}

tasks.withType<PublishToMavenLocal>().configureEach {
    dependsOn(verifyDistributionLicenses)
}

tasks.named("prepareMavenCentralPublishing") {
    dependsOn(
        ":verifyReleaseVersion",
        ":validateMavenCentralSigning",
        verifyDistributionLicenses,
        "verifyPluginMetadata",
    )
}

// The plugin runs only once the release's binary jars resolve beside it.
tasks.named("publishPlugins") {
    dependsOn(
        ":verifyReleaseVersion",
        ":binary:verifyBinaryJars",
        verifyDistributionLicenses,
        "verifyPluginMetadata",
    )
}

tasks.withType<PublishToMavenRepository>().configureEach {
    dependsOn(verifyDistributionLicenses)
}

tasks.withType<Test>().configureEach {
    // TestKit daemons outlive individual JUnit tests. Keep their working state in the
    // task-owned temporary directory so each test project can be deleted on Windows.
    systemProperty("robusta.testkit.root", temporaryDir)
    // TestKit captures build output in the test JVM's default charset, which
    // Java 17 takes from the Windows ANSI code page.
    jvmArgs("-Dfile.encoding=UTF-8")
}

val functionalTest = tasks.named<Test>("functionalTest")

fun Test.useFunctionalTests(className: String) {
    group = LifecycleBasePlugin.VERIFICATION_GROUP
    testClassesDirs = sourceSets["functionalTest"].output.classesDirs
    classpath = sourceSets["functionalTest"].runtimeClasspath
    filter {
        includeTestsMatching("rs.robusta.gradle.$className")
    }
}

val compatibilityTest = tasks.register<Test>("compatibilityTest") {
    description = "Runs focused TestKit checks across supported Gradle versions."
    useFunctionalTests("GradleCompatibilityFunctionalTest")
    useFakeRobusta()
    systemProperty("robusta.functionalTest.pluginVersion", version.toString())
    systemProperty(
        "robusta.test.gradleVersions",
        compatibilityGradleVersions.joinToString(","),
    )
    shouldRunAfter(functionalTest)
}

// Gradle 9 requires a Java 17 daemon, so an older consumer JVM is paired with the last
// Gradle 8 release. The Gradle axis itself is covered by compatibilityTest.
fun consumerGradleVersion(javaVersion: Int): String =
    if (javaVersion >= 17) gradle.gradleVersion else latestGradle8Version

// A machine without an old JDK verifies fewer JVMs; CI sets requireAllConsumerJvms so a
// missing installation fails the gate instead of quietly shrinking it.
val requireAllConsumerJvms = providers.gradleProperty("requireAllConsumerJvms")

fun consumerJvmTargets(toolchains: JavaToolchainService): String =
    consumerJvmVersions.mapNotNull { javaVersion ->
        val installation = try {
            toolchains.launcherFor {
                languageVersion = JavaLanguageVersion.of(javaVersion)
            }.get().metadata.installationPath.asFile.absolutePath
        } catch (error: GradleException) {
            require(!requireAllConsumerJvms.orNull.toBoolean()) {
                "No Java $javaVersion installation found for the consumer JVM check"
            }
            logger.lifecycle("No Java $javaVersion installation found; skipping its consumer check")
            null
        }
        installation?.let { "$javaVersion|${consumerGradleVersion(javaVersion)}|$it" }
    }.joinToString(",")

val jvmCompatibilityTest = tasks.register<Test>("jvmCompatibilityTest") {
    description = "Runs the plugin on every supported consumer JVM that is installed."
    useFunctionalTests("JvmCompatibilityFunctionalTest")
    useFakeRobusta()
    systemProperty("robusta.functionalTest.pluginVersion", version.toString())
    systemProperty(
        "robusta.test.jvmTargets",
        consumerJvmTargets(project.extensions.getByType<JavaToolchainService>()),
    )
    shouldRunAfter(compatibilityTest)
}

val publicationTest = tasks.register<Test>("publicationTest") {
    description = "Runs the final plugin and binary jars from the rehearsal Maven repository."
    val releaseRehearsalRepository = localRepository("releaseRehearsal")
    dependsOn(
        "publishAllPublicationsToReleaseRehearsalRepository",
        ":binary:publishAllPublicationsToReleaseRehearsalRepository",
    )
    inputs.dir(releaseRehearsalRepository)
    useFunctionalTests("PublishedPluginFunctionalTest")
    systemProperty(
        "robusta.published.repository",
        releaseRehearsalRepository.get().asFile.absolutePath,
    )
    systemProperty("robusta.published.version", version.toString())
    shouldRunAfter(functionalTest)
}

val pluginModuleMetadata = layout.buildDirectory.file("publications/pluginMaven/module.json")
val verifyPluginMetadata = tasks.register("verifyPluginMetadata") {
    description = "Verifies the published Gradle and Java compatibility attributes."
    group = LifecycleBasePlugin.VERIFICATION_GROUP
    dependsOn("generateMetadataFileForPluginMavenPublication")
    inputs.file(pluginModuleMetadata)
    doLast {
        val metadata = pluginModuleMetadata.get().asFile.readText()
        require(Regex("\\\"org\\.gradle\\.jvm\\.version\\\"\\s*:\\s*$PLUGIN_JAVA_VERSION").containsMatchIn(metadata)) {
            "Plugin module metadata does not declare Java $PLUGIN_JAVA_VERSION compatibility"
        }
        require(Regex("\\\"org\\.gradle\\.plugin\\.api-version\\\"\\s*:\\s*\\\"$minimumGradleVersion\\\"").containsMatchIn(metadata)) {
            "Plugin module metadata does not declare Gradle $minimumGradleVersion compatibility"
        }
    }
}

tasks.jar {
    manifest {
        attributes["Implementation-Version"] = project.version
    }
}

tasks.check {
    dependsOn(
        compatibilityTest,
        jvmCompatibilityTest,
        verifyDistributionLicenses,
        verifyPluginMetadata,
    )
}
