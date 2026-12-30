import java.io.File
import java.util.zip.ZipFile
import org.gradle.api.Project
import org.gradle.api.file.Directory
import org.gradle.api.provider.Provider
import org.gradle.api.tasks.PathSensitivity
import org.gradle.api.tasks.SourceSetContainer
import org.gradle.api.tasks.testing.Test
import org.gradle.kotlin.dsl.get
import org.gradle.kotlin.dsl.getByType
import org.gradle.language.base.plugins.LifecycleBasePlugin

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

// Outside a release, a snapshot, so it never claims a published version or shares its binary cache.
val Project.pluginVersion: String
    get() {
        if (isRelease) return robustaVersion
        val (major, minor) = robustaVersion.split('.')
        return "$major.${minor.toInt() + 1}.0-SNAPSHOT"
    }

val LOCAL_REPOSITORIES = listOf("functionalTest", "releaseRehearsal")

fun Project.localRepository(name: String): Provider<Directory> =
    rootProject.layout.buildDirectory.dir("repositories/$name")

fun ZipFile.verifyLicenses(jarName: String, vararg licenses: File) {
    licenses.forEach { license ->
        val path = "META-INF/${license.name}"
        val entry = requireNotNull(getEntry(path)) {
            "$jarName is missing $path"
        }
        val actual = getInputStream(entry).use { it.readBytes() }
        require(actual.contentEquals(license.readBytes())) {
            "$jarName contains stale $path"
        }
    }
}

fun String.capitalized(): String = replaceFirstChar(Char::uppercase)

fun Test.useFunctionalTests(className: String) {
    val functionalTest = project.extensions.getByType<SourceSetContainer>()["functionalTest"]
    group = LifecycleBasePlugin.VERIFICATION_GROUP
    testClassesDirs = functionalTest.output.classesDirs
    classpath = functionalTest.runtimeClasspath
    filter {
        includeTestsMatching("rs.robusta.*.$className")
    }
}

fun Test.useFunctionalTestRepository() {
    // Without a real binary, the tests that need it are skipped.
    dependsOn(":binary:publishAllPublicationsToFunctionalTestRepository")
    // The published files can change without the classpath.
    val repository = project.localRepository("functionalTest")
    inputs.dir(repository)
        .withPropertyName("repository")
        .withPathSensitivity(PathSensitivity.RELATIVE)
    systemProperty("robusta.functionalTest.repository", repository.get().asFile.absolutePath)
}

// The fake is built from `tasks/plugin_fake`.
fun Test.useFakeRobusta() {
    val fake = project.providers.gradleProperty("robustaFakeExecutable").map(project::file)
    inputs.file(fake)
        .withPropertyName("robustaFakeExecutable")
        .withPathSensitivity(PathSensitivity.NONE)
        .optional()
    fake.orNull?.let { systemProperty("robusta.fake.executable", it.absolutePath) }
}
