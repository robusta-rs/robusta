package rs.robusta.gradle;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.stream.Stream;

import org.gradle.testkit.runner.BuildResult;
import org.gradle.testkit.runner.TaskOutcome;
import org.junit.jupiter.api.Test;
import rs.robusta.plugin.common.FakeRobusta.Invocation;
import rs.robusta.plugin.common.RobustaFixedCommand;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNotEquals;
import static org.junit.jupiter.api.Assertions.assertTrue;
import static rs.robusta.gradle.FunctionalTestSupport.PLUGIN_BUILD;
import static rs.robusta.gradle.FunctionalTestSupport.argumentCounts;
import static rs.robusta.gradle.FunctionalTestSupport.copyFixture;
import static rs.robusta.gradle.FunctionalTestSupport.occurrences;
import static rs.robusta.gradle.FunctionalTestSupport.realRunner;
import static rs.robusta.gradle.FunctionalTestSupport.recordRuns;
import static rs.robusta.gradle.FunctionalTestSupport.recordedArguments;
import static rs.robusta.gradle.FunctionalTestSupport.runCli;
import static rs.robusta.gradle.FunctionalTestSupport.runner;
import static rs.robusta.plugin.common.FakeRobusta.readInvocations;

class RobustaWorkflowFunctionalTest {
    private static final String JAVA_PLUGIN_BUILD = """
        plugins {
            java
            id("rs.robusta")
        }
        """;
    // Without a repository, resolving the compile classpath fails.
    private static final String JAVA_PLUGIN_WITH_UNRESOLVABLE_DEPENDENCY_BUILD = """
        plugins {
            java
            id("rs.robusta")
        }
        dependencies {
            implementation("org.example:absent:1.0")
        }
        """;
    private static final List<RobustaFixedCommand> COMMANDS = List.of(RobustaFixedCommand.values());

    @TestKitTempDir Path temporaryDirectory;

    @Test
    void fixedTasksPassExactArgumentsFromTheOwningProjectAndForwardOutput() throws Exception {
        Path project = createProject("fixed-matrix", null, JAVA_PLUGIN_BUILD);
        Path record = recordRuns(project);
        String[] taskNames =
            COMMANDS.stream().map(RobustaFixedCommand::gradleTaskName).toArray(String[]::new);

        BuildResult result = runner(project, taskNames).build();

        for (RobustaFixedCommand command : COMMANDS) {
            assertEquals(
                TaskOutcome.SUCCESS,
                result.task(":" + command.gradleTaskName()).getOutcome()
            );
        }
        assertEquals(COMMANDS.size(), occurrences(result.getOutput(), "fake robusta stdout"));
        assertEquals(COMMANDS.size(), occurrences(result.getOutput(), "fake robusta stderr"));

        List<Invocation> invocations = readInvocations(record);
        assertEquals(COMMANDS.size(), invocations.size());
        Path projectCwd = project.toRealPath();
        assertTrue(
            invocations.stream().allMatch(invocation -> invocation.cwd().equals(projectCwd))
        );
        assertEquals(
            argumentCounts(COMMANDS.stream().map(RobustaFixedCommand::arguments).toList()),
            argumentCounts(recordedArguments(record))
        );
    }

    @Test
    void fixedTasksAppendTheirArgsAfterTheFixedArguments() throws Exception {
        Path project = createProject("fixed-args", null, PLUGIN_BUILD);
        Path record = recordRuns(project);
        List<String> gradleArguments = new ArrayList<>();
        for (RobustaFixedCommand command : COMMANDS) {
            gradleArguments.add(command.gradleTaskName());
            gradleArguments.add(
                "--args="
                    + command.gradleTaskName()
                    + " \"two words\" 'single quoted' --option=\"value with spaces\""
            );
        }

        BuildResult result = runner(project, gradleArguments.toArray(String[]::new)).build();

        for (RobustaFixedCommand command : COMMANDS) {
            assertEquals(
                TaskOutcome.SUCCESS,
                result.task(":" + command.gradleTaskName()).getOutcome()
            );
        }
        List<List<String>> expected = COMMANDS.stream()
            .map(
                command -> Stream.concat(
                    command.arguments().stream(),
                    Stream.of(
                        command.gradleTaskName(),
                        "two words",
                        "single quoted",
                        "--option=value with spaces"
                    )
                ).toList()
            )
            .toList();
        assertEquals(argumentCounts(expected), argumentCounts(recordedArguments(record)));
    }

    @Test
    void unmatchedQuoteInArgsFailsBeforeLaunchingRobusta() throws Exception {
        Path project = createProject("invalid-args", null, PLUGIN_BUILD);
        Path record = recordRuns(project);

        BuildResult result =
            runner(project, "robustaLintFix", "--args=--unsafe-fixes 'unterminated").buildAndFail();

        assertTrue(
            result.getOutput().contains("Cannot parse --args: unmatched ' quote"),
            result.getOutput()
        );
        assertFalse(Files.exists(record));
    }

    @Test
    void checkAndLintTasksResolveNoDependencies() throws Exception {
        Path project = createProject(
            "unresolvable-dependency",
            null,
            JAVA_PLUGIN_WITH_UNRESOLVABLE_DEPENDENCY_BUILD
        );
        Path record = recordRuns(project);

        BuildResult result = runner(project, "robustaCheck", "robustaLint").build();

        assertEquals(TaskOutcome.SUCCESS, result.task(":robustaCheck").getOutcome());
        assertEquals(TaskOutcome.SUCCESS, result.task(":robustaLint").getOutcome());
        assertEquals(
            argumentCounts(List.of(List.of("check"), List.of("lint"))),
            argumentCounts(recordedArguments(record))
        );
    }

    @Test
    void fixedTaskArgsReuseTheConfigurationCacheOnlyWhenUnchanged() throws Exception {
        Path project = createProject("args-configuration-cache", null, PLUGIN_BUILD);
        Path record = recordRuns(project);

        BuildResult first =
            runner(project, "robustaLint", "--args=--deny-warnings", "--configuration-cache")
                .build();
        BuildResult second =
            runner(project, "robustaLint", "--args=--deny-warnings", "--configuration-cache")
                .build();
        BuildResult changed =
            runner(project, "robustaLint", "--args=--max-warnings=3", "--configuration-cache")
                .build();

        assertTrue(first.getOutput().contains("Configuration cache entry stored"));
        assertTrue(second.getOutput().contains("Configuration cache entry reused"));
        assertTrue(changed.getOutput().contains("Configuration cache entry stored"));
        assertEquals(
            List.of(
                List.of("lint", "--deny-warnings"),
                List.of("lint", "--deny-warnings"),
                List.of("lint", "--max-warnings=3")
            ),
            recordedArguments(record)
        );
    }

    @Test
    void taskListingAndHelpDescribeTheTasks() throws Exception {
        Path project = createProject("task-ux", null, PLUGIN_BUILD);

        BuildResult tasks = runner(project, "tasks", "--group", "robusta").build();
        for (RobustaFixedCommand command : COMMANDS) {
            String task = command.gradleTaskName() + " - " + command.description();
            assertTrue(tasks.getOutput().contains(task), tasks.getOutput());
        }

        BuildResult help = runner(project, "help", "--task", "robustaCheck").build();
        assertTrue(help.getOutput().contains("--args"), help.getOutput());
    }

    @Test
    void theBuildTaskRunsNoRobustaTask() throws Exception {
        Path project = createProject("lifecycle-isolation", null, JAVA_PLUGIN_BUILD);

        BuildResult build = runner(project, "build", "--dry-run").build();

        assertTrue(build.getOutput().contains(":check SKIPPED"), build.getOutput());
        assertFalse(build.getOutput().contains("robusta"));
    }

    @Test
    void realEngineRendersSourceControlsVisibly() throws Exception {
        Path project = createProject("visible-controls", null, PLUGIN_BUILD);
        Files.writeString(
            project.resolve("robusta.yaml"),
            "lint:\n  rules:\n    unused-import: deny\n",
            StandardCharsets.UTF_8
        );
        // A legacy daemon charset, as on Windows before Java 18, must not garble the output.
        Files.writeString(
            project.resolve("gradle.properties"),
            "org.gradle.jvmargs=-Dfile.encoding=windows-1252\n",
            StandardCharsets.UTF_8
        );
        String source = "// \033[2J\033]0;title\007\b\000\177\u0085\n"
            + "import java.util.Li\033cst;\nclass Example {}\n";
        Path sourcePath = project.resolve("Example.java");
        Files.writeString(sourcePath, source, StandardCharsets.UTF_8);

        // `CI` and `FORCE_COLOR` would draw the report with box-drawing lines.
        Map<String, String> environment = new HashMap<>(System.getenv());
        environment.remove("CI");
        environment.remove("FORCE_COLOR");
        BuildResult result = realRunner(project, "robustaLint", "--args=--reporter default")
            .withEnvironment(environment)
            .buildAndFail();
        String output = result.getOutput();
        assertEquals(TaskOutcome.FAILED, result.task(":robustaLint").getOutcome());
        assertTrue(
            output.contains("<U+001B>[2J<U+001B>]0;title<U+0007><U+0008><U+0000><U+007F><U+0085>"),
            output
        );
        assertTrue(output.contains("imported name `Licst`"), output);
        assertTrue(output.contains("import java.util.Li<U+001B>cst;"), output);
        assertTrue(output.contains("^^^^^^^^^^^^^"), output);
        assertTrue(output.contains(" 3 | class Example {}"), output);
        assertFalse(output.contains("\033[2J"));
        assertFalse(output.contains("\033]"));
        assertEquals(source, Files.readString(sourcePath, StandardCharsets.UTF_8));
    }

    @Test
    void realEngineVerifiesPrintsDiffsAndFixes() throws Exception {
        Path project = createProject("real-check", "fixable", PLUGIN_BUILD);
        Path source = onlyJavaSource(project);
        String original = Files.readString(source, StandardCharsets.UTF_8);

        realRunner(project, "robustaCheck").buildAndFail();
        BuildResult diff = realRunner(project, "robustaCheckDiff").buildAndFail();
        assertTrue(diff.getOutput().contains("@@"), diff.getOutput());
        assertEquals(original, Files.readString(source, StandardCharsets.UTF_8));

        realRunner(project, "robustaCheckFix").build();
        assertNotEquals(original, Files.readString(source, StandardCharsets.UTF_8));
        realRunner(project, "robustaCheck").build();
    }

    @Test
    void verificationTasksRejectTheFixOption() throws Exception {
        Path project = createProject("rejected-fix", null, PLUGIN_BUILD);
        Path record = recordRuns(project);
        String message =
            "--fix cannot be used with robustaLint. Run robustaLintFix to write fixes.";

        BuildResult fromCommandLine = runner(project, "robustaLint", "--args=--fix").buildAndFail();
        assertTrue(fromCommandLine.getOutput().contains(message), fromCommandLine.getOutput());

        Files.writeString(
            project.resolve("build.gradle.kts"),
            PLUGIN_BUILD
                + """
                    tasks.named<rs.robusta.gradle.RobustaFixedCommandTask>("robustaLint") {
                        arguments.add("--fix")
                    }
                    """,
            StandardCharsets.UTF_8
        );
        BuildResult fromScript = runner(project, "robustaLint").buildAndFail();
        assertTrue(fromScript.getOutput().contains(message), fromScript.getOutput());
        assertFalse(Files.exists(record));
    }

    @Test
    void realEngineLintFixAppliesUnsafeFixesAndPrunesTheBaselineThroughArgs() throws Exception {
        Path project = createProject("unsafe-fixes-and-pruning", null, PLUGIN_BUILD);
        Files.writeString(
            project.resolve("robusta.yaml"),
            "lint:\n  rules:\n    unused-import: deny\n    unused-local-variable: deny\n",
            StandardCharsets.UTF_8
        );
        Path source = project.resolve("Example.java");
        Files.writeString(
            source,
            "import java.util.List;\nclass Example {\n"
                + "    @SuppressWarnings(\"robusta:unused-local-variable\")\n"
                + "    int compute() {\n        return 1;\n"
                + "    }\n\n    void run() {\n        int value = compute();\n"
                + "        int stale = compute() + 1;\n    }\n}\n",
            StandardCharsets.UTF_8
        );
        runCli(project, "lint", "--suppress-all");
        Path baseline = project.resolve("robusta-suppressions.json");
        assertTrue(Files.readString(baseline, StandardCharsets.UTF_8).contains("unused-import"));

        BuildResult result = realRunner(
            project,
            "robustaLintFix",
            "--args=--unsafe-fixes --prune-suppressions --report-unused-suppressions"
        ).build();

        assertEquals(TaskOutcome.SUCCESS, result.task(":robustaLintFix").getOutcome());
        assertEquals(
            "class Example {\n    int compute() {\n        return 1;\n    }\n\n"
                + "    void run() {\n        compute();\n    }\n}\n",
            Files.readString(source, StandardCharsets.UTF_8)
        );
        assertFalse(Files.readString(baseline, StandardCharsets.UTF_8).contains("unused-"));
    }

    private Path createProject(String name, String fixture, String buildScript) throws IOException {
        Path project = FunctionalTestSupport.createProject(temporaryDirectory, name, buildScript);
        if (fixture != null) {
            copyFixture(RobustaWorkflowFunctionalTest.class, fixture, project);
        }
        return project;
    }

    private static Path onlyJavaSource(Path project) throws IOException {
        try (Stream<Path> paths = Files.walk(project)) {
            return paths
                .filter(path -> path.toString().endsWith(".java"))
                .findFirst()
                .orElseThrow(() -> new IOException("Fixture has no Java source"));
        }
    }
}
