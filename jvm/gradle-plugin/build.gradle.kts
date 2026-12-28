import com.vanniktech.maven.publish.GradlePublishPlugin
import java.util.zip.ZipFile
import org.gradle.api.attributes.plugin.GradlePluginApiVersion
import org.gradle.plugin.compatibility.compatibility

plugins {
    id("com.gradle.plugin-publish") version "2.2.1"
    id("robusta.plugin-setup")
}

// Differs from the project name.
val publishedArtifactId = "robusta-gradle-plugin"
val minimumGradleVersion = "7.3"
val latestGradle8Version = "8.14.5"
val compatibilityGradleVersions = listOf(
    minimumGradleVersion,
    "8.1",
    latestGradle8Version,
    gradle.gradleVersion,
).distinct()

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
val thirdPartyLicense = repositoryRoot.resolve("THIRD-PARTY-LICENSE")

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

// The jar holds the manifest version and `common`'s classes.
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
    inputs.files(projectLicense, thirdPartyLicense)
    inputs.file(tasks.jar.flatMap { it.archiveFile })
    doLast {
        ZipFile(tasks.jar.get().archiveFile.get().asFile).use { archive ->
            mapOf(
                "META-INF/LICENSE" to projectLicense,
                "META-INF/THIRD-PARTY-LICENSE" to thirdPartyLicense,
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

// The published plugin needs the binary jars.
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

val testKitRoot = layout.buildDirectory.dir("testkit")

// Before the tests, since Windows cannot delete files the test process or a live daemon holds.
val deleteTestKitDirectories = tasks.register<Delete>("deleteTestKitDirectories") {
    delete(testKitRoot)
}

tasks.withType<Test>().configureEach {
    dependsOn(deleteTestKitDirectories)
    // Outside the test projects, since Windows cannot delete files a live TestKit daemon holds.
    systemProperty("robusta.testkit.root", testKitRoot.get().asFile)
    // TestKit captures output in the default charset.
    jvmArgs("-Dfile.encoding=UTF-8")
}

val functionalTest = tasks.named<Test>("functionalTest")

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

tasks.named<Test>("jvmCompatibilityTest") {
    systemProperty("robusta.test.latestGradle8Version", latestGradle8Version)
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

// The jar holds code ported from Spotless.
tasks.processResources {
    from(thirdPartyLicense) {
        into("META-INF")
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
        verifyDistributionLicenses,
        verifyPluginMetadata,
    )
}
