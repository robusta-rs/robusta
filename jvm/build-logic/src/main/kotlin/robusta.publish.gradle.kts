plugins {
    id("com.vanniktech.maven.publish.base")
}

group = "rs.robusta"
version = pluginVersion
description = "A fast, Rust-native Java formatter and linter."

// The release tests a jar in one job and uploads one built in another, so both must be the same.
tasks.withType<AbstractArchiveTask>().configureEach {
    isPreserveFileTimestamps = false
    isReproducibleFileOrder = true
}

mavenPublishing {
    publishToMavenCentral()

    pom {
        url = "https://github.com/robusta-rs/robusta"
        licenses {
            license {
                name = "MIT License"
                url = "https://opensource.org/licenses/MIT"
                distribution = "repo"
            }
        }
        developers {
            developer {
                id = "ThomasRopke"
                name = "Thomas Ropke"
                url = "https://github.com/ThomasRopke"
            }
        }
        scm {
            connection = "scm:git:https://github.com/robusta-rs/robusta.git"
            developerConnection = "scm:git:ssh://git@github.com/robusta-rs/robusta.git"
            url = "https://github.com/robusta-rs/robusta"
        }
        issueManagement {
            system = "GitHub"
            url = "https://github.com/robusta-rs/robusta/issues"
        }
    }
}

LOCAL_REPOSITORIES.forEach { repositoryName ->
    publishing.repositories.maven {
        name = repositoryName
        url = uri(localRepository(repositoryName))
    }
    tasks.withType<PublishToMavenRepository>()
        .matching { it.name.endsWith("To${repositoryName.capitalized()}Repository") }
        .configureEach {
            dependsOn(":clean${repositoryName.capitalized()}Repository")
            if (repositoryName == "releaseRehearsal") {
                dependsOn(":verifyReleaseVersion")
            }
        }
}
