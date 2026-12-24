import rs.robusta.gradle.RobustaFixedCommandTask

// Loads the publishing plugin once, since its build service is shared by the modules.
plugins {
    id("robusta.publish") apply false
    id("rs.robusta") version "0.2.0"
}

// Select the JVM configuration explicitly so nested fixture configs cannot override it.
tasks.withType<RobustaFixedCommandTask>().configureEach {
    arguments.convention(sourceDirectory.map { listOf("--config", "robusta.yaml") }.orElse(emptyList()))
}

tasks.register("verifyReleaseVersion") {
    description = "Requires a release build before publishing to a public repository."
    group = "publishing"
    val release = isRelease
    val refusal = "Pass -Prelease=true to publish $robustaVersion instead of $pluginVersion"
    doLast {
        require(release) { refusal }
    }
}

// Snapshots have a new timestamp each time, so a repository would keep every earlier one.
LOCAL_REPOSITORIES.forEach { name ->
    tasks.register<Delete>("clean${name.capitalized()}Repository") {
        delete(localRepository(name))
    }
}

val signAllPublications = providers.gradleProperty("signAllPublications")
val signingInMemoryKey = providers.gradleProperty("signingInMemoryKey")
val signingSecretKeyRingFile = providers.gradleProperty("signing.secretKeyRingFile")
val hasSigningCredentials = providers.provider {
    signingInMemoryKey.orNull?.isNotBlank() == true ||
        signingSecretKeyRingFile.orNull?.isNotBlank() == true
}

tasks.register("validateMavenCentralSigning") {
    description = "Requires the PGP credentials used for Maven Central."
    group = "publishing"
    doLast {
        require(signAllPublications.orNull.toBoolean()) {
            "Set signAllPublications=true before publishing to Maven Central"
        }
        require(hasSigningCredentials.get()) {
            "Configure signingInMemoryKey (recommended for CI) or signing.secretKeyRingFile " +
                "before publishing to Maven Central"
        }
    }
}
