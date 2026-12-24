package rs.robusta.gradle;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;

import org.gradle.testkit.runner.BuildResult;
import org.junit.jupiter.api.Test;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertTrue;
import static rs.robusta.gradle.FunctionalTestSupport.createPluginProject;
import static rs.robusta.gradle.FunctionalTestSupport.createProject;
import static rs.robusta.gradle.FunctionalTestSupport.realRunner;
import static rs.robusta.gradle.FunctionalTestSupport.recordRuns;
import static rs.robusta.gradle.FunctionalTestSupport.recordedArguments;
import static rs.robusta.gradle.FunctionalTestSupport.runner;

class RobustaPluginFunctionalTest {
    @TestKitTempDir Path temporaryDirectory;

    @Test
    void theArgsOptionReplacesTheArgumentsOfTheBuildScript() throws Exception {
        Path project = createPluginProject(temporaryDirectory, "configured-arguments");
        Path record = recordRuns(project);
        Files.writeString(
            project.resolve("build.gradle.kts"),
            """
            plugins { id("rs.robusta") }

            tasks.named<rs.robusta.gradle.RobustaFixedCommandTask>("robustaVersion") {
                arguments.set(listOf("configured value"))
            }
            """,
            StandardCharsets.UTF_8
        );

        runner(project, "robustaVersion").build();
        runner(project, "robustaVersion", "--args=named").build();

        assertEquals(
            List.of(List.of("--version", "configured value"), List.of("--version", "named")),
            recordedArguments(record)
        );
    }

    @Test
    void mapsVerificationAndOperationalExitCodes() throws Exception {
        Path project = createPluginProject(temporaryDirectory, "exit-codes");

        BuildResult verificationFailure =
            runner(project, "robustaVersion", "--args=--exit=1").buildAndFail();
        assertTrue(
            verificationFailure
                .getOutput()
                .contains("Robusta reported problems in the analyzed source (exit code 1).")
        );

        BuildResult operationalFailure =
            runner(project, "robustaVersion", "--args=--exit=2").buildAndFail();
        assertTrue(
            operationalFailure.getOutput().contains("Robusta failed with operational exit code 2.")
        );
    }

    @Test
    void failsWhenAppliedInSettings() throws Exception {
        Path project = createProject(temporaryDirectory, "settings", "");
        Files.writeString(
            project.resolve("settings.gradle.kts"),
            "plugins { id(\"rs.robusta\") }\nrootProject.name = \"settings\"\n",
            StandardCharsets.UTF_8
        );

        BuildResult result = runner(project, "help").buildAndFail();

        assertTrue(
            result.getOutput().contains("but was applied in a settings script"),
            result.getOutput()
        );
    }

    @Test
    void runsTheRealBundledRobustaCliWhenSupplied() throws IOException {
        Path project = createPluginProject(temporaryDirectory, "real-bundled-robusta");

        BuildResult version = realRunner(project, "robustaVersion").build();

        assertTrue(version.getOutput().contains("Version: "));
    }
}
