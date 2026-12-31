plugins {
    id("com.vanniktech.maven.publish")
    id("robusta.java-setup")
    id("robusta.publish")
}

val common = project(":common")

val functionalTestSourceSet = sourceSets.create("functionalTest")

configurations["functionalTestImplementation"].extendsFrom(configurations.testImplementation.get())
configurations["functionalTestRuntimeOnly"].extendsFrom(configurations.testRuntimeOnly.get())

dependencies {
    compileOnly(common)
    testImplementation(common)
    "functionalTestImplementation"(testFixtures(common))
    "functionalTestImplementation"(sourceSets.main.get().output)
}

// `common` is not published.
tasks.jar {
    from(common.sourceSets.main.map { it.output })
}

tasks.processResources {
    from(repositoryRoot.resolve("LICENSE")) {
        into("META-INF")
    }
}

val functionalTest = tasks.register<Test>("functionalTest") {
    description = "Runs the plugin in real builds."
    group = LifecycleBasePlugin.VERIFICATION_GROUP
    testClassesDirs = functionalTestSourceSet.output.classesDirs
    classpath = functionalTestSourceSet.runtimeClasspath
    shouldRunAfter(tasks.test)
    useFakeRobusta()
    useFunctionalTestRepository()
    systemProperty("robusta.functionalTest.pluginVersion", version.toString())
    systemProperty(
        "robusta.real.binary",
        listOf("robustaDebugExecutable", "robustaBinariesDirectory")
            .any { providers.gradleProperty(it).isPresent },
    )
}

val compatibilityTest = tasks.register<Test>("compatibilityTest") {
    description = "Runs focused checks across supported versions of the build tool."
    useFakeRobusta()
    systemProperty("robusta.functionalTest.pluginVersion", version.toString())
    shouldRunAfter(functionalTest)
}

val consumerJvmVersions = listOf(PLUGIN_JAVA_VERSION, 11, BUILD_JAVA_VERSION, 21, 25)

// CI sets this, so a missing JDK fails.
val requireAllConsumerJvms = providers.gradleProperty("requireAllConsumerJvms")

fun consumerJvms(toolchains: JavaToolchainService): String =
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
        installation?.let { "$javaVersion|$it" }
    }.joinToString(",")

val jvmCompatibilityTest = tasks.register<Test>("jvmCompatibilityTest") {
    description = "Runs the plugin on every supported consumer JVM that is installed."
    useFunctionalTests("JvmCompatibilityFunctionalTest")
    useFakeRobusta()
    systemProperty("robusta.functionalTest.pluginVersion", version.toString())
    systemProperty(
        "robusta.test.consumerJvms",
        consumerJvms(project.extensions.getByType<JavaToolchainService>()),
    )
    shouldRunAfter(compatibilityTest)
}

tasks.check {
    dependsOn(functionalTest, compatibilityTest, jvmCompatibilityTest)
}
