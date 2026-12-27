package rs.robusta.gradle;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;

import org.gradle.testkit.runner.BuildResult;
import org.gradle.testkit.runner.TaskOutcome;
import org.gradle.util.GradleVersion;
import org.junit.jupiter.params.ParameterizedTest;
import org.junit.jupiter.params.provider.MethodSource;
import rs.robusta.plugin.common.ConsumerJvm;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertTrue;
import static rs.robusta.gradle.FunctionalTestSupport.PLUGIN_BUILD;
import static rs.robusta.gradle.FunctionalTestSupport.createProject;
import static rs.robusta.gradle.FunctionalTestSupport.recordRuns;
import static rs.robusta.gradle.FunctionalTestSupport.recordedArguments;
import static rs.robusta.gradle.FunctionalTestSupport.runner;

/** Runs the published plugin classes on each supported consumer JVM. */
class JvmCompatibilityFunctionalTest {
    // A daemon that ignored the requested Java home fails the test.
    private static final String REPORTED_JVM = "robusta-consumer-jvm=";
    private static final String BUILD_SCRIPT = PLUGIN_BUILD
        + "println(\""
        + REPORTED_JVM
        + "\" + System.getProperty(\"java.specification.version\"))\n";

    @TestKitTempDir Path temporaryDirectory;

    @ParameterizedTest
    @MethodSource("rs.robusta.plugin.common.ConsumerJvm#all")
    void loadsAndExecutesOnConsumerJvm(ConsumerJvm jvm) throws Exception {
        Path project = createProject(temporaryDirectory, "jvm-" + jvm.version(), BUILD_SCRIPT);
        Path record = recordRuns(project);
        writeDaemonJavaHome(project, jvm.home());

        BuildResult result =
            runner(project, "robustaCheck").withGradleVersion(gradleVersion(jvm)).build();

        assertEquals(TaskOutcome.SUCCESS, result.task(":robustaCheck").getOutcome());
        assertEquals(List.of(List.of("check")), recordedArguments(record));
        assertTrue(
            result.getOutput().contains(REPORTED_JVM + jvm.specificationVersion()),
            result.getOutput()
        );
    }

    // Gradle 9 daemons require Java 17.
    private static String gradleVersion(ConsumerJvm jvm) {
        return jvm.version() >= 17
            ? GradleVersion.current().getVersion()
            : System.getProperty("robusta.test.latestGradle8Version");
    }

    private static void writeDaemonJavaHome(Path project, Path javaHome) throws IOException {
        Files.writeString(
            project.resolve("gradle.properties"),
            "org.gradle.java.home=" + javaHome.toString().replace("\\", "\\\\") + "\n",
            StandardCharsets.UTF_8
        );
    }
}
