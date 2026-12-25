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

tasks.register<Test>("functionalTest") {
    description = "Runs the plugin in real builds."
    group = LifecycleBasePlugin.VERIFICATION_GROUP
    testClassesDirs = functionalTestSourceSet.output.classesDirs
    classpath = functionalTestSourceSet.runtimeClasspath
    shouldRunAfter(tasks.test)
    useFakeRobusta()

    // Without a real binary, the tests that need it are skipped.
    dependsOn(":binary:publishAllPublicationsToFunctionalTestRepository")
    // The published files can change without the classpath.
    val repository = localRepository("functionalTest")
    inputs.dir(repository)
        .withPropertyName("repository")
        .withPathSensitivity(PathSensitivity.RELATIVE)
    systemProperty("robusta.functionalTest.repository", repository.get().asFile.absolutePath)
    systemProperty("robusta.functionalTest.pluginVersion", version.toString())
    systemProperty(
        "robusta.real.binary",
        listOf("robustaDebugExecutable", "robustaBinariesDirectory")
            .any { providers.gradleProperty(it).isPresent },
    )
}

tasks.check {
    dependsOn("functionalTest")
}
