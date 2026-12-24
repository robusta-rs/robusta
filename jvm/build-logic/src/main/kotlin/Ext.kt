import java.io.File
import org.gradle.api.Project
import org.gradle.api.file.Directory
import org.gradle.api.provider.Provider
import org.gradle.api.tasks.PathSensitivity
import org.gradle.api.tasks.testing.Test

const val BUILD_JAVA_VERSION = 17

// The plugins load on a Java 8 daemon.
const val PLUGIN_JAVA_VERSION = 8

val Project.repositoryRoot: File
    get() = rootDir.resolve("..").canonicalFile

// The plugins have the CLI's version.
val Project.robustaVersion: String
    get() {
        val manifest = repositoryRoot.resolve("apps/robusta/Cargo.toml")
        val version = manifest.useLines { lines ->
            lines.map { it.substringBefore('#').trim() }
                .dropWhile { it != "[package]" }
                .drop(1)
                .takeWhile { !it.startsWith('[') }
                .firstNotNullOfOrNull { Regex("""version\s*=\s*"([^"]+)"""").matchEntire(it) }
        }
        return requireNotNull(version) { "Missing [package] version in $manifest" }.groupValues[1]
    }

val Project.isRelease: Boolean
    get() = providers.gradleProperty("release").orNull.toBoolean()

// A build that is not a release is a snapshot of the next minor version, so it never claims a
// published version or shares its binary cache.
val Project.pluginVersion: String
    get() {
        if (isRelease) return robustaVersion
        val (major, minor) = robustaVersion.split('.')
        return "$major.${minor.toInt() + 1}.0-SNAPSHOT"
    }

// The repositories the functional tests and the release rehearsal resolve from.
val LOCAL_REPOSITORIES = listOf("functionalTest", "releaseRehearsal")

fun Project.localRepository(name: String): Provider<Directory> =
    rootProject.layout.buildDirectory.dir("repositories/$name")

fun String.capitalized(): String = replaceFirstChar(Char::uppercase)

// Names the native fake from `tasks/plugin_fake`, which -ProbustaFakeExecutable selects.
fun Test.useFakeRobusta() {
    val fake = project.providers.gradleProperty("robustaFakeExecutable").map(project::file)
    inputs.file(fake)
        .withPropertyName("robustaFakeExecutable")
        .withPathSensitivity(PathSensitivity.NONE)
        .optional()
    fake.orNull?.let { systemProperty("robusta.fake.executable", it.absolutePath) }
}
