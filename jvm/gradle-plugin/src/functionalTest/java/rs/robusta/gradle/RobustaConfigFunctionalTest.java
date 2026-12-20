package rs.robusta.gradle;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;

import org.gradle.testkit.runner.BuildResult;
import org.gradle.testkit.runner.TaskOutcome;
import org.junit.jupiter.api.Test;
import rs.robusta.plugin.common.FakeRobusta;
import rs.robusta.plugin.common.FakeRobusta.Invocation;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertTrue;
import static rs.robusta.gradle.FunctionalTestSupport.assertTaskHelp;
import static rs.robusta.gradle.FunctionalTestSupport.createProject;
import static rs.robusta.gradle.FunctionalTestSupport.occurrences;
import static rs.robusta.gradle.FunctionalTestSupport.realRunner;
import static rs.robusta.gradle.FunctionalTestSupport.runner;
import static rs.robusta.plugin.common.FakeRobusta.readInvocations;

class RobustaConfigFunctionalTest {
    private static final String CONFIGURATION_CACHE = "--configuration-cache";
    private static final String PLUGIN_BUILD = "plugins { id(\"rs.robusta\") }\n";
    private static final String CONFIG_DESCRIPTION =
        "Prints the Robusta configuration resolved from this project directory.";
    private static final String INIT_DESCRIPTION =
        "Creates a starter robusta.yaml in this project directory.";

    @TestKitTempDir Path temporaryDirectory;

    @Test
    void fixedConfigTasksPassExactArgumentsFromTheOwningProjectAndForwardOutput() throws Exception {
        Path project = createSingleProject("fake-arguments");
        Path record = project.resolve("invocations.txt");
        FakeRobusta.writeBehavior(project, record, 0);

        BuildResult result = runner(project, "robustaConfig", "robustaInit").build();

        assertEquals(TaskOutcome.SUCCESS, result.task(":robustaConfig").getOutcome());
        assertEquals(TaskOutcome.SUCCESS, result.task(":robustaInit").getOutcome());
        assertEquals(2, occurrences(result.getOutput(), "fake robusta stdout"));
        assertEquals(2, occurrences(result.getOutput(), "fake robusta stderr"));
        Path cwd = project.toRealPath();
        assertEquals(
            List.of(new Invocation(cwd, List.of("config")), new Invocation(cwd, List.of("init"))),
            readInvocations(record)
        );
    }

    @Test
    void fixedConfigTasksAppendTheirArgsAfterTheFixedArguments() throws Exception {
        Path project = createSingleProject("fixed-args");
        Path record = project.resolve("invocations.txt");
        FakeRobusta.writeBehavior(project, record, 0);

        runner(
            project,
            "robustaConfig",
            "--args=--config \"alternate config.yaml\" --no-nested-config",
            "robustaInit",
            "--args=--color=never"
        ).build();

        Path cwd = project.toRealPath();
        assertEquals(
            List.of(
                new Invocation(
                    cwd,
                    List.of("config", "--config", "alternate config.yaml", "--no-nested-config")
                ),
                new Invocation(cwd, List.of("init", "--color=never"))
            ),
            readInvocations(record)
        );
    }

    @Test
    void fixedConfigTasksPreserveSharedExitCodeMapping() throws Exception {
        Path verificationProject = createSingleProject("verification-exit");
        FakeRobusta.writeBehavior(verificationProject, null, 1);
        BuildResult verificationFailure = runner(
            verificationProject,
            "robustaConfig"
        ).buildAndFail();
        assertTrue(
            verificationFailure
                .getOutput()
                .contains("Robusta reported problems in the analyzed source (exit code 1).")
        );

        Path operationalProject = createSingleProject("operational-exit");
        FakeRobusta.writeBehavior(operationalProject, null, 2);
        BuildResult operationalFailure = runner(operationalProject, "robustaInit").buildAndFail();
        assertTrue(
            operationalFailure.getOutput().contains("Robusta failed with operational exit code 2.")
        );
    }

    @Test
    void fixedConfigTasksExecuteEveryTimeAndReuseTheConfigurationCache() throws Exception {
        Path project = createSingleProject("untracked");
        Path record = project.resolve("invocations.txt");
        FakeRobusta.writeBehavior(project, record, 0);

        assertAlwaysRunsWithConfigurationCache(project, "robustaConfig");
        assertAlwaysRunsWithConfigurationCache(project, "robustaInit");

        assertEquals(
            List.of(List.of("config"), List.of("config"), List.of("init"), List.of("init")),
            readInvocations(record).stream().map(Invocation::arguments).toList()
        );
    }

    @Test
    void taskListingAndHelpExposeConfigConveniencesWithoutAConfigDsl() throws Exception {
        Path project = createSingleProject("task-ux");

        BuildResult tasks = runner(project, "tasks", "--group", "robusta").build();
        assertTrue(tasks.getOutput().contains("robustaConfig - " + CONFIG_DESCRIPTION));
        assertTrue(tasks.getOutput().contains("robustaInit - " + INIT_DESCRIPTION));

        BuildResult configHelp = assertTaskHelp(project, "robustaConfig", CONFIG_DESCRIPTION);
        BuildResult initHelp = assertTaskHelp(project, "robustaInit", INIT_DESCRIPTION);
        for (BuildResult help : List.of(configHelp, initHelp)) {
            assertTrue(help.getOutput().contains("--args"));
            assertFalse(help.getOutput().contains("--config"));
            assertFalse(help.getOutput().contains("--no-nested-config"));
            assertFalse(help.getOutput().contains("--force"));
            assertFalse(help.getOutput().contains("sourceRoots"));
        }

        BuildResult allTasks = runner(project, "tasks", "--all").build();
        assertEquals(1, occurrences(allTasks.getOutput(), "robustaConfig -"));
        assertEquals(1, occurrences(allTasks.getOutput(), "robustaInit -"));
    }

    @Test
    void realEngineShowsTheNearestConfigForEachProjectCwdWithoutAnalyzingSources()
            throws Exception {
        Path project = createMultiProject("real-show");
        Files.writeString(
            project.resolve("robusta.yaml"),
            "format:\n  line-width: 120\n",
            StandardCharsets.UTF_8
        );
        Files.writeString(
            project.resolve("app/robusta.yaml"),
            "format:\n  line-width: 88\n",
            StandardCharsets.UTF_8
        );
        Files.writeString(project.resolve("Broken.java"), "not java\n", StandardCharsets.UTF_8);
        Files.writeString(project.resolve("app/Broken.java"), "not java\n", StandardCharsets.UTF_8);

        BuildResult root = realRunner(project, ":robustaConfig").build();
        assertEquals(TaskOutcome.SUCCESS, root.task(":robustaConfig").getOutcome());
        assertNull(root.task(":app:robustaConfig"));
        assertTrue(root.getOutput().contains("line-width: 120"));
        assertFalse(root.getOutput().contains("line-width: 88"));

        BuildResult app = realRunner(project, ":app:robustaConfig", CONFIGURATION_CACHE).build();
        assertNull(app.task(":robustaConfig"));
        assertEquals(TaskOutcome.SUCCESS, app.task(":app:robustaConfig").getOutcome());
        assertTrue(app.getOutput().contains("line-width: 88"));
        assertTrue(app.getOutput().contains("Configuration cache entry stored"));

        BuildResult reusedApp = realRunner(
            project,
            ":app:robustaConfig",
            CONFIGURATION_CACHE
        ).build();
        assertEquals(TaskOutcome.SUCCESS, reusedApp.task(":app:robustaConfig").getOutcome());
        assertTrue(reusedApp.getOutput().contains("Reusing configuration cache"));
        assertTrue(reusedApp.getOutput().contains("Configuration cache entry reused"));
        assertFalse(reusedApp.getOutput().contains(":app:robustaConfig UP-TO-DATE"));
    }

    @Test
    void realEngineInitCreatesOnlyTheQualifiedProjectConfigAndRefusesOverwrite() throws Exception {
        Path project = createMultiProject("qualified-init");

        BuildResult root = realRunner(project, ":robustaInit", CONFIGURATION_CACHE).build();
        Path rootConfig = project.resolve("robusta.yaml");
        Path appConfig = project.resolve("app/robusta.yaml");
        Path plainConfig = project.resolve("plain/robusta.yaml");
        assertEquals(TaskOutcome.SUCCESS, root.task(":robustaInit").getOutcome());
        assertNull(root.task(":app:robustaInit"));
        assertTrue(root.getOutput().contains("Created robusta.yaml"));
        assertTrue(Files.isRegularFile(rootConfig));
        assertFalse(Files.exists(appConfig));
        assertFalse(Files.exists(plainConfig));
        String rootBytes = Files.readString(rootConfig, StandardCharsets.UTF_8);

        BuildResult refusal = realRunner(
            project,
            ":robustaInit",
            CONFIGURATION_CACHE
        ).buildAndFail();
        assertEquals(TaskOutcome.FAILED, refusal.task(":robustaInit").getOutcome());
        assertTrue(refusal.getOutput().contains("robusta.yaml already exists"));
        assertFalse(refusal.getOutput().contains("--force"));
        assertTrue(refusal.getOutput().contains("Robusta failed with operational exit code 2."));
        assertTrue(refusal.getOutput().contains("Reusing configuration cache"));
        assertTrue(refusal.getOutput().contains("Configuration cache entry reused"));
        assertFalse(refusal.getOutput().contains(":robustaInit UP-TO-DATE"));
        assertEquals(rootBytes, Files.readString(rootConfig, StandardCharsets.UTF_8));
        assertFalse(Files.exists(appConfig));
        assertFalse(Files.exists(plainConfig));

        BuildResult app = realRunner(project, ":app:robustaInit").build();
        assertNull(app.task(":robustaInit"));
        assertEquals(TaskOutcome.SUCCESS, app.task(":app:robustaInit").getOutcome());
        assertEquals(rootBytes, Files.readString(rootConfig, StandardCharsets.UTF_8));
        assertTrue(Files.isRegularFile(appConfig));
        assertFalse(Files.exists(plainConfig));
    }

    @Test
    void realEngineUnqualifiedInitCreatesOneConfigurationInTheOutermostProject() throws Exception {
        Path project = createMultiProject("fan-out-init");

        BuildResult result = realRunner(project, "robustaInit").build();

        assertEquals(TaskOutcome.SUCCESS, result.task(":robustaInit").getOutcome());
        assertEquals(TaskOutcome.SKIPPED, result.task(":app:robustaInit").getOutcome());
        assertNull(result.task(":plain:robustaInit"));
        assertEquals(1, occurrences(result.getOutput(), "Created robusta.yaml"));
        assertTrue(Files.isRegularFile(project.resolve("robusta.yaml")));
        assertFalse(Files.exists(project.resolve("app/robusta.yaml")));
        assertFalse(Files.exists(project.resolve("plain/robusta.yaml")));
    }

    private void assertAlwaysRunsWithConfigurationCache(Path project, String taskName) {
        BuildResult first = runner(project, taskName, CONFIGURATION_CACHE).build();
        BuildResult second = runner(project, taskName, CONFIGURATION_CACHE).build();

        assertEquals(TaskOutcome.SUCCESS, first.task(":" + taskName).getOutcome());
        assertEquals(TaskOutcome.SUCCESS, second.task(":" + taskName).getOutcome());
        assertTrue(first.getOutput().contains("Configuration cache entry stored"));
        assertTrue(second.getOutput().contains("Reusing configuration cache"));
        assertTrue(second.getOutput().contains("Configuration cache entry reused"));
        assertFalse(second.getOutput().contains(":" + taskName + " UP-TO-DATE"));
    }

    private Path createSingleProject(String name) throws IOException {
        return createProject(temporaryDirectory, name, PLUGIN_BUILD);
    }

    private Path createMultiProject(String name) throws IOException {
        Path project = createProject(temporaryDirectory, name, PLUGIN_BUILD);
        Files.createDirectories(project.resolve("app"));
        Files.createDirectories(project.resolve("plain"));
        Files.writeString(
            project.resolve("settings.gradle.kts"),
            "rootProject.name = \"fixture\"\ninclude(\"app\", \"plain\")\n",
            StandardCharsets.UTF_8
        );
        Files.writeString(
            project.resolve("app/build.gradle.kts"),
            PLUGIN_BUILD,
            StandardCharsets.UTF_8
        );
        Files.writeString(project.resolve("plain/build.gradle.kts"), "", StandardCharsets.UTF_8);
        return project;
    }
}
