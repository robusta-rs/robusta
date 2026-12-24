import com.vanniktech.maven.publish.JavaLibrary
import com.vanniktech.maven.publish.JavadocJar
import com.vanniktech.maven.publish.SourcesJar

plugins {
    id("org.gradlex.maven-plugin-development") version "1.0.3"
    id("robusta.plugin-setup")
}

// See the Gradle adapter: the published name is pinned, not derived from the
// project name this module has inside the multi-project build.
val publishedArtifactId = "robusta-maven-plugin"
val mavenVersion = "3.9.16"

base {
    archivesName = publishedArtifactId
}

dependencies {
    testImplementation(testFixtures(project(":common")))
    // Maven's own launcher classloader supplies these to every plugin realm; bundling them
    // would duplicate classes the runtime already provides, so they never reach the published
    // POM's dependencies (mirrors <scope>provided</scope>).
    compileOnly("org.apache.maven:maven-plugin-api:$mavenVersion")
    compileOnly("org.apache.maven:maven-core:$mavenVersion")
    // The resolver resolves the binary jar, and its session holds the effective local
    // repository, which honours -Dmaven.repo.local. compileOnly is not transitive, so it is
    // named here.
    compileOnly("org.apache.maven.resolver:maven-resolver-api:1.9.27")
    compileOnly("javax.inject:javax.inject:1")
    compileOnly("org.apache.maven.plugin-tools:maven-plugin-annotations:3.16.0")

    testImplementation("org.apache.maven:maven-plugin-api:$mavenVersion")
}

mavenPlugin {
    name = "Robusta Maven Plugin"
    description = project.description
    // Maven derives the goal prefix from the artifactId's `<prefix>-maven-plugin`
    // shape, so the descriptor must carry the published name rather than this
    // module's project name. Without it `<goalPrefix/>` is empty and every
    // documented `robusta:<goal>` invocation stops resolving.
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

tasks.test {
    useFakeRobusta()
}

tasks.named<Test>("functionalTest") {
    dependsOn("publishMavenPublicationToFunctionalTestRepository")
    systemProperty("robusta.functionalTest.cliVersion", robustaVersion)
}

tasks.named("prepareMavenCentralPublishing") {
    dependsOn(":verifyReleaseVersion", ":validateMavenCentralSigning")
}
