import com.vanniktech.maven.publish.JavaLibrary
import com.vanniktech.maven.publish.JavadocJar
import com.vanniktech.maven.publish.SourcesJar

plugins {
    id("org.gradlex.maven-plugin-development") version "1.0.3"
    id("robusta.plugin-setup")
}

// Differs from the project name.
val publishedArtifactId = "robusta-maven-plugin"
val mavenVersion = "3.9.16"
val minimumMavenVersion = "3.1.0"
val latestMaven3Version = "3.10.3"

base {
    archivesName = publishedArtifactId
}

dependencies {
    testImplementation(testFixtures(project(":common")))
    // Maven supplies these at run time.
    compileOnly("org.apache.maven:maven-plugin-api:$mavenVersion")
    compileOnly("org.apache.maven:maven-core:$mavenVersion")
    // Resolves the binary jar.
    compileOnly("org.apache.maven.resolver:maven-resolver-api:1.9.27")
    compileOnly("javax.inject:javax.inject:1")
    compileOnly("org.apache.maven.plugin-tools:maven-plugin-annotations:3.16.0")

    testImplementation("org.apache.maven:maven-plugin-api:$mavenVersion")
}

mavenPlugin {
    name = "Robusta Maven Plugin"
    description = project.description
    // Maven rejects a descriptor with another artifact ID.
    artifactId = publishedArtifactId
    goalPrefix = "robusta"
}

mavenPublishing {
    configure(JavaLibrary(javadocJar = JavadocJar.Javadoc(), sourcesJar = SourcesJar.Sources()))
    coordinates(group.toString(), publishedArtifactId, version.toString())

    pom {
        name.set("Robusta Maven Plugin")
        description.set(project.description)
    }
}

tasks.named<Test>("functionalTest") {
    dependsOn("publishMavenPublicationToFunctionalTestRepository")
    systemProperty("robusta.functionalTest.cliVersion", robustaVersion)
    systemProperty("robusta.test.mavenVersions", latestMaven3Version)
}

listOf("compatibilityTest", "jvmCompatibilityTest").forEach { taskName ->
    tasks.named<Test>(taskName) {
        dependsOn("publishMavenPublicationToFunctionalTestRepository")
        useFunctionalTestRepository()
    }
}

tasks.named<Test>("compatibilityTest") {
    useFunctionalTests("MavenCompatibilityFunctionalTest")
    systemProperty(
        "robusta.test.mavenVersions",
        listOf(minimumMavenVersion, latestMaven3Version).joinToString(","),
    )
}

tasks.named("prepareMavenCentralPublishing") {
    dependsOn(":verifyReleaseVersion", ":validateMavenCentralSigning")
}
