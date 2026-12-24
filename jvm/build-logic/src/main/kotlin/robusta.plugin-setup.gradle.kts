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

// `common` is not published, so the jar holds its classes.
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

    // `:binary` publishes the real binary from -ProbustaDebugExecutable or
    // -ProbustaBinariesDirectory. Without one, the tests that need it are skipped.
    dependsOn(":binary:publishAllPublicationsToFunctionalTestRepository")
    // The published files change without the classpath, as Maven's plugin descriptor does.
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
