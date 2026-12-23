package rs.robusta.gradle;

import java.io.ByteArrayInputStream;
import java.io.IOException;
import java.io.StringWriter;
import java.io.UncheckedIOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardOpenOption;
import java.util.ArrayList;
import java.util.Comparator;
import java.util.List;
import java.util.Map;

import org.gradle.testkit.runner.BuildResult;
import org.gradle.testkit.runner.GradleRunner;
import org.gradle.testkit.runner.TaskOutcome;
import org.gradle.testkit.runner.internal.DefaultGradleRunner;
import org.junit.jupiter.api.Test;
import org.junit.jupiter.params.ParameterizedTest;
import org.junit.jupiter.params.provider.ValueSource;
import rs.robusta.plugin.common.FakeRobusta;
import rs.robusta.plugin.common.FakeRobusta.Invocation;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertTrue;
import static rs.robusta.gradle.FunctionalTestSupport.PLUGIN_BUILD;
import static rs.robusta.gradle.FunctionalTestSupport.occurrences;
import static rs.robusta.gradle.FunctionalTestSupport.realExecutable;
import static rs.robusta.gradle.FunctionalTestSupport.realRunner;
import static rs.robusta.gradle.FunctionalTestSupport.runner;
import static rs.robusta.plugin.common.FakeRobusta.readInvocations;

class RobustaMultiProjectFunctionalTest {
    private static final String CONFIGURATION_CACHE = "--configuration-cache";

    @TestKitTempDir Path temporaryDirectory;

    @Test
    void everyProjectRegistersEverySourceTaskAndUnqualifiedRequestsRunOnce() throws Exception {
        Path project = project("every-project", "");
        Path record = project.resolve("invocations.txt");
        FakeRobusta.writeBehavior(project, record, 0);
        List<String> names = List.of(
            "robustaCheck",
            "robustaCheckDiff",
            "robustaCheckFix",
            "robustaFormat",
            "robustaFormatDiff",
            "robustaFormatFix",
            "robustaLint",
            "robustaLintDiff",
            "robustaLintFix"
        );

        BuildResult result = runner(project, names.toArray(String[]::new)).build();

        assertEquals(9, readInvocations(record).size());
        for (String name : names) {
            assertEquals(TaskOutcome.SUCCESS, result.task(":" + name).getOutcome());
            for (String child : List.of("app", "app:nested", "lib")) {
                assertEquals(
                    TaskOutcome.SKIPPED,
                    result.task(":" + child + ":" + name).getOutcome()
                );
            }
        }
        assertTrue(
            readInvocations(record).stream()
                .allMatch(run -> run.cwd().equals(real(project)))
        );
    }

    @Test
    void startingInAChildScopesTheRootProcessAndReusesTheConfigurationCache() throws Exception {
        Path project = project("child", "");
        Path record = project.resolve("invocations.txt");
        FakeRobusta.writeBehavior(project, record, 0);
        String[] arguments = {"-p", "app", "robustaCheck", "--configuration-cache"};

        BuildResult first = runner(project, arguments).build();
        BuildResult second = runner(project, arguments).build();

        assertTrue(first.getOutput().contains("Configuration cache entry stored"));
        assertTrue(second.getOutput().contains("Configuration cache entry reused"));
        assertEquals(TaskOutcome.SKIPPED, second.task(":app:nested:robustaCheck").getOutcome());
        assertEquals(
            List.of(
                new Invocation(real(project), List.of("check", relative("app"))),
                new Invocation(real(project), List.of("check", relative("app")))
            ),
            readInvocations(record)
        );
    }

    @Test
    void reverseExplicitRequestsRunTheEnclosingTaskFirst() throws Exception {
        Path project = project("reverse", "");
        Path record = project.resolve("invocations.txt");
        FakeRobusta.writeBehavior(project, record, 0);
        String[] arguments = {
            ":app:nested:robustaLint",
            ":app:robustaLint",
            ":robustaLint",
            "--configuration-cache",
            "--parallel",
        };

        runner(project, arguments).build();
        BuildResult reused = runner(project, arguments).build();

        assertTrue(reused.getOutput().contains("Configuration cache entry reused"));
        assertEquals(TaskOutcome.SKIPPED, reused.task(":app:robustaLint").getOutcome());
        assertEquals(TaskOutcome.SKIPPED, reused.task(":app:nested:robustaLint").getOutcome());
        assertTrue(
            reused.getOutput().indexOf("> Task :robustaLint")
                < reused.getOutput().indexOf("> Task :app:robustaLint")
        );
        assertEquals(
            List.of(
                new Invocation(real(project), List.of("lint")),
                new Invocation(real(project), List.of("lint"))
            ),
            readInvocations(record)
        );
    }

    @Test
    void siblingRequestsEachKeepTheirOwnScope() throws Exception {
        Path project = project("siblings", "");
        Path record = project.resolve("invocations.txt");
        FakeRobusta.writeBehavior(project, record, 0);

        runner(project, ":lib:robustaFormat", ":app:robustaFormat").build();

        assertEquals(
            List.of(
                new Invocation(real(project), List.of("format", relative("lib"))),
                new Invocation(real(project), List.of("format", relative("app")))
            ),
            readInvocations(record)
        );
    }

    @Test
    void remappedDirectoriesUsePhysicalContainmentInsteadOfProjectPaths() throws Exception {
        Path project = project("remapped", """
            include("external", "logical")
            project(":external").projectDir = file("../outside")
            project(":logical").projectDir = file("app/physical")
            """);
        applyPlugin(temporaryDirectory.resolve("outside"));
        applyPlugin(project.resolve("app/physical"));
        Path record = project.resolve("invocations.txt");
        FakeRobusta.writeBehavior(project, record, 0);

        BuildResult result =
            runner(project, ":logical:robustaLint", ":robustaLint", ":external:robustaLint")
                .build();

        assertEquals(TaskOutcome.SKIPPED, result.task(":logical:robustaLint").getOutcome());
        assertEquals(
            List.of(
                new Invocation(real(project), List.of("lint")),
                new Invocation(
                    real(project),
                    List.of("lint", real(temporaryDirectory.resolve("outside")).toString())
                )
            ),
            readInvocations(record)
        );

        Files.delete(record);
        String[] nestedSiblings =
            {":logical:robustaLint", ":app:robustaLint", "--parallel", "--configuration-cache"};
        runner(project, nestedSiblings).build();
        BuildResult reused = runner(project, nestedSiblings).build();

        assertTrue(reused.getOutput().contains("Configuration cache entry reused"));
        assertEquals(TaskOutcome.SKIPPED, reused.task(":logical:robustaLint").getOutcome());
        assertEquals(
            List.of(
                new Invocation(real(project), List.of("lint", relative("app"))),
                new Invocation(real(project), List.of("lint", relative("app")))
            ),
            readInvocations(record)
        );
    }

    @Test
    void configurationAndVersionTasksRunOnlyInTheOutermostRequestedProject() throws Exception {
        Path project = project("config", "");
        Path record = project.resolve("invocations.txt");
        FakeRobusta.writeBehavior(project, record, 0);

        runner(project, ":app:robustaConfig", ":app:robustaInit", ":app:robustaVersion").build();

        List<Invocation> inApp = List.of(
            new Invocation(real(project.resolve("app")), List.of("--version")),
            new Invocation(real(project.resolve("app")), List.of("config")),
            new Invocation(real(project.resolve("app")), List.of("init"))
        );
        assertEquals(inApp, invocationsByArguments(record));

        Files.delete(record);
        String[] arguments = {
            ":app:nested:robustaInit",
            ":app:nested:robustaVersion",
            "robustaConfig",
            "robustaInit",
            "robustaVersion",
            CONFIGURATION_CACHE,
        };
        List<Invocation> inRoot = List.of(
            new Invocation(real(project), List.of("--version")),
            new Invocation(real(project), List.of("config")),
            new Invocation(real(project), List.of("init"))
        );
        runner(project, arguments).build();
        assertEquals(inRoot, invocationsByArguments(record));

        Files.delete(record);
        BuildResult reused = runner(project, arguments).build();

        assertTrue(reused.getOutput().contains("Configuration cache entry reused"));
        for (String child : List.of("app", "app:nested", "lib")) {
            assertEquals(
                TaskOutcome.SKIPPED,
                reused.task(":" + child + ":robustaConfig").getOutcome()
            );
            assertEquals(
                TaskOutcome.SKIPPED,
                reused.task(":" + child + ":robustaInit").getOutcome()
            );
            assertEquals(
                TaskOutcome.SKIPPED,
                reused.task(":" + child + ":robustaVersion").getOutcome()
            );
        }
        assertEquals(inRoot, invocationsByArguments(record));
    }

    @Test
    void failedOuterTasksCoverInnerTasksButDisabledOnesDoNot() throws Exception {
        Path disabled = project("disabled", "");
        Files.writeString(
            disabled.resolve("build.gradle.kts"),
            PLUGIN_BUILD + "tasks.named(\"robustaLint\") { onlyIf { false } }\n"
        );
        Path record = disabled.resolve("invocations.txt");
        FakeRobusta.writeBehavior(disabled, record, 0);

        BuildResult result =
            runner(disabled, ":app:robustaLint", ":robustaLint", "--configuration-cache").build();
        assertEquals(TaskOutcome.SKIPPED, result.task(":robustaLint").getOutcome());
        assertEquals(TaskOutcome.SUCCESS, result.task(":app:robustaLint").getOutcome());
        assertEquals(1, readInvocations(record).size());

        Path failed = project("failed", "");
        Path failures = failed.resolve("invocations.txt");
        FakeRobusta.writeBehavior(failed, failures, 1);
        BuildResult failure =
            runner(failed, ":app:robustaLint", ":robustaLint", "--continue").buildAndFail();
        assertEquals(TaskOutcome.FAILED, failure.task(":robustaLint").getOutcome());
        assertEquals(TaskOutcome.SKIPPED, failure.task(":app:robustaLint").getOutcome());
        assertEquals(1, readInvocations(failures).size());
    }

    @Test
    void differingOptionsAreNotCoveredByAnEnclosingRun() throws Exception {
        Path project = project("different-args", "");
        Path record = project.resolve("invocations.txt");
        FakeRobusta.writeBehavior(project, record, 0);

        runner(project, ":app:robustaLint", "--args=--deny-warnings", ":robustaLint").build();

        assertEquals(2, readInvocations(record).size());
        assertEquals(
            List.of("lint", relative("app"), "--deny-warnings"),
            readInvocations(record).get(1).arguments()
        );
    }

    @Test
    void namedPathsReplaceTheScopeAndIdenticalArgumentsSkipNestedRuns() throws Exception {
        Path project = project("same-args", "");
        Files.writeString(project.resolve("extra.java"), "class Extra {}\n");
        Path record = project.resolve("invocations.txt");
        FakeRobusta.writeBehavior(project, record, 0);

        BuildResult result = runner(
            project,
            "robustaLint",
            "--args=extra.java --deny-warnings",
            "--configuration-cache"
        ).build();

        assertEquals(TaskOutcome.SKIPPED, result.task(":app:robustaLint").getOutcome());
        assertEquals(TaskOutcome.SKIPPED, result.task(":lib:robustaLint").getOutcome());
        assertEquals(
            List.of(
                new Invocation(real(project), List.of("lint", "extra.java", "--deny-warnings"))
            ),
            readInvocations(record)
        );
    }

    @Test
    void realEngineUsesTheRootBaselineAndFormatsOnlyTheSelectedDirectory() throws Exception {
        Path project = project("native", "");
        Files.writeString(
            project.resolve("robusta.yaml"),
            "lint:\n  rules:\n    unused-import: deny\n"
        );
        String lintSource = "import java.util.List;\nclass Example {}\n";
        Files.writeString(project.resolve("Example.java"), lintSource);
        Files.writeString(project.resolve("app/Example.java"), lintSource);
        Path executable = realExecutable();
        List<String> command = List.of(executable.toString(), "lint", "app", "--suppress-all");
        Process process = new ProcessBuilder(command)
            .directory(project.toFile())
            .redirectErrorStream(true)
            .start();
        String output = new String(
            process.getInputStream().readAllBytes(),
            java.nio.charset.StandardCharsets.UTF_8
        );
        assertEquals(0, process.waitFor(), output);
        assertTrue(
            Files.readString(project.resolve("robusta-suppressions.json"))
                .contains("app/Example.java")
        );

        realRunner(project, ":app:robustaLint").build();
        realRunner(project, ":robustaLint").buildAndFail();

        String dirty = "class Dirty{}\n";
        for (String file : List.of(
            "Dirty.java",
            "app/Dirty.java",
            "app/nested/Dirty.java",
            "lib/Dirty.java"
        )) {
            Files.writeString(project.resolve(file), dirty);
        }
        BuildResult formatted = realRunner(project, ":app:robustaFormatFix").build();
        assertEquals(TaskOutcome.SUCCESS, formatted.task(":app:robustaFormatFix").getOutcome());
        assertEquals(dirty, Files.readString(project.resolve("Dirty.java")));
        assertEquals(dirty, Files.readString(project.resolve("lib/Dirty.java")));
        assertEquals("class Dirty {}\n", Files.readString(project.resolve("app/Dirty.java")));
        assertEquals(
            "class Dirty {}\n",
            Files.readString(project.resolve("app/nested/Dirty.java"))
        );
        assertFalse(Files.exists(project.resolve("app/robusta-suppressions.json")));
    }

    @Test
    void realEngineFormatsOnlyTheNamedPathsInsideTheProject() throws Exception {
        Path project = project("extra-paths", """
            include("external")
            project(":external").projectDir = file("../outside")
            """);
        applyPlugin(temporaryDirectory.resolve("outside"));
        Files.createDirectories(project.resolve("shared config"));
        Files.writeString(project.resolve("shared config/robusta.yaml"), "lint:\n  rules: {}\n");
        String dirty = "class Dirty{}\n";
        String formatted = "class Dirty {}\n";
        Path app = project.resolve("app/Dirty.java");
        Path other = project.resolve("app/Other.java");
        Path nested = project.resolve("app/Nested Dir/Dirty.java");
        Path lib = project.resolve("lib/Dirty.java");
        Path outside = temporaryDirectory.resolve("outside/Dirty.java");
        Files.createDirectories(nested.getParent());
        for (Path file : List.of(app, other, nested, lib, outside)) {
            Files.writeString(file, dirty);
        }

        String appScope =
            ":app:robustaFormatFix can only select paths inside " + real(project.resolve("app"));
        Map<String, String> rejections = Map.of(
            "--args=--threads 1 lib",
            appScope + ", not lib.",
            "--args=--threads 1 -- lib/Dirty.java",
            appScope + ", not lib/Dirty.java.",
            "--args='" + lib + "'",
            appScope + ", not " + lib + "."
        );
        for (Map.Entry<String, String> rejection : rejections.entrySet()) {
            BuildResult rejected =
                realRunner(project, ":app:robustaFormatFix", rejection.getKey()).buildAndFail();
            assertTrue(rejected.getOutput().contains(rejection.getValue()), rejected.getOutput());
        }
        BuildResult rootRejected =
            realRunner(project, ":robustaFormatFix", "--args='" + outside + "'").buildAndFail();
        assertTrue(
            rootRejected.getOutput().contains(", not " + outside + "."),
            rootRejected.getOutput()
        );
        for (Path file : List.of(app, other, nested, lib, outside)) {
            assertEquals(dirty, Files.readString(file));
        }

        realRunner(
            project,
            ":app:robustaFormatFix",
            "--args=--threads 1 --reporter json"
                + " --config 'shared config/robusta.yaml' app/Dirty.java"
        ).build();
        assertEquals(formatted, Files.readString(app));
        for (Path file : List.of(other, nested, lib)) {
            assertEquals(dirty, Files.readString(file));
        }

        realRunner(project, ":app:robustaFormatFix", "--args='app/Nested Dir'").build();
        assertEquals(formatted, Files.readString(nested));
        assertEquals(dirty, Files.readString(other));

        realRunner(project, ":external:robustaFormatFix").build();
        assertEquals(formatted, Files.readString(outside));
        assertEquals(dirty, Files.readString(lib));
    }

    @Test
    void realEngineFormatsStandardInputUnderAVirtualPathInsideTheProject() throws Exception {
        Path project = project("standard-input", "");
        // Logged lines would end in the platform's line separator instead.
        Files.writeString(project.resolve("robusta.yaml"), "format:\n  line-ending: crlf\n");
        Map<String, List<String>> selections = Map.of(
            "Example.java",
            List.of(
                "robustaFormatFix",
                "--args=--stdin-filepath Example.java",
                CONFIGURATION_CACHE
            ),
            "app/Example.java",
            List.of(":app:robustaFormatFix", "--args=--stdin-filepath=app/Example.java")
        );
        for (Map.Entry<String, List<String>> selection : selections.entrySet()) {
            Piped result = pipe(project, true, selection.getValue().toArray(String[]::new));
            assertEquals("class Example {}\r\n", result.output(), result.errors());
            assertFalse(Files.exists(project.resolve(selection.getKey())));
        }
    }

    @Test
    void realEngineRejectsStandardInputOutsideTheProjectOrBesideFileSelection() throws Exception {
        Path project = project("standard-input-rejected", "");
        Piped outside = pipe(
            project,
            false,
            ":app:robustaFormatFix",
            "--args=--stdin-filepath lib/Example.java"
        );
        String appScope =
            ":app:robustaFormatFix can only select paths inside " + real(project.resolve("app"));
        assertTrue(
            outside.errors().contains(appScope + ", not lib/Example.java."),
            outside.errors()
        );
        Map<String, String> conflicts = Map.of(
            ":robustaFormatFix",
            "--stdin-filepath Example.java Other.java",
            ":robustaFormatDiff",
            "--stdin-filepath Example.java"
        );
        for (Map.Entry<String, String> conflict : conflicts.entrySet()) {
            Piped rejected =
                pipe(project, false, conflict.getKey(), "--args=" + conflict.getValue());
            assertTrue(
                rejected.errors().contains("`--stdin-filepath` cannot be combined with"),
                rejected.errors()
            );
        }
    }

    @Test
    void realEngineProcessesExplicitProjectInsideAPrunedDirectory() throws Exception {
        Path project = project("pruned", """
            include("generated")
            project(":generated").projectDir = file(".svn/generated")
            """);
        Files.writeString(project.resolve("Example.java"), "class Example {}\n");
        Path generated = Files.createDirectories(project.resolve(".svn/generated"));
        applyPlugin(generated);
        Path source = generated.resolve("Generated.java");
        Files.writeString(source, "class Generated{}\n");

        BuildResult result = realRunner(
            project,
            ":generated:robustaFormatFix",
            ":robustaFormatFix",
            "--configuration-cache"
        ).build();

        assertEquals(TaskOutcome.SUCCESS, result.task(":robustaFormatFix").getOutcome());
        assertEquals(TaskOutcome.SKIPPED, result.task(":generated:robustaFormatFix").getOutcome());
        assertEquals("class Generated {}\n", Files.readString(source));
    }

    @Test
    void innerProjectsInADifferentRepositoryJoinTheOuterRun() throws Exception {
        Path project = projectWithNestedRepository("nested-repository");
        Files.writeString(
            project.resolve("settings.gradle.kts"),
            """
            include("logical")
            project(":logical").projectDir = file("ext/common")
            """,
            StandardOpenOption.APPEND
        );
        Path record = project.resolve("invocations.txt");
        FakeRobusta.writeBehavior(project, record, 0);
        Invocation all = new Invocation(
            real(project),
            List.of("lint", ".", relative("ext/common"), relative("ext/core"))
        );

        runner(project, "robustaLint", CONFIGURATION_CACHE).build();
        BuildResult reused = runner(project, "robustaLint", CONFIGURATION_CACHE).build();

        assertTrue(reused.getOutput().contains("Configuration cache entry reused"));
        for (String inner : List.of("app", "ext:common", "ext:core", "logical")) {
            assertEquals(
                TaskOutcome.SKIPPED,
                reused.task(":" + inner + ":robustaLint").getOutcome()
            );
        }
        assertEquals(List.of(all, all), readInvocations(record));

        Files.delete(record);
        runner(project, "robustaConfig").build();
        assertEquals(
            List.of(new Invocation(real(project), List.of("config"))),
            readInvocations(record)
        );
    }

    @Test
    void argumentsAnotherTaskProducesDoNotStopInnerProjectsFromSkipping() throws Exception {
        Path project = projectWithNestedRepository("generated-arguments");
        Files.writeString(
            project.resolve("build.gradle.kts"),
            PLUGIN_BUILD
                + """
                    val generated = tasks.register<WriteProperties>("generated") {
                        destinationFile = layout.buildDirectory.file("generated.properties")
                    }
                    allprojects {
                        tasks.withType<rs.robusta.gradle.RobustaFixedCommandTask>().configureEach {
                            arguments.add(generated.flatMap { it.destinationFile }.map { "--threads=1" })
                        }
                    }
                    """
        );
        Path record = project.resolve("invocations.txt");
        FakeRobusta.writeBehavior(project, record, 0);

        runner(project, "robustaLint", CONFIGURATION_CACHE).build();

        assertEquals(
            List.of(
                new Invocation(
                    real(project),
                    List.of(
                        "lint",
                        ".",
                        relative("ext/common"),
                        relative("ext/core"),
                        "--threads=1"
                    )
                )
            ),
            readInvocations(record)
        );
    }

    @Test
    void innerProjectsThatDoNotRunTheSameCommandStayOutOfTheOuterRun() throws Exception {
        Path project = projectWithNestedRepository("nested-repository-selection");
        Path record = project.resolve("invocations.txt");
        FakeRobusta.writeBehavior(project, record, 0);

        runner(
            project,
            ":robustaLint",
            ":ext:core:robustaLint",
            ":ext:common:robustaLint",
            "--args=--deny-warnings"
        ).build();
        assertEquals(
            List.of(
                new Invocation(real(project), List.of("lint", ".", relative("ext/core"))),
                new Invocation(
                    real(project),
                    List.of("lint", relative("ext/common"), "--deny-warnings")
                )
            ),
            readInvocations(record)
        );

        Files.delete(record);
        Files.writeString(
            project.resolve("ext/core/build.gradle.kts"),
            PLUGIN_BUILD + "tasks.named(\"robustaLint\") { enabled = false }\n"
        );
        runner(project, "robustaLint", "-x", ":ext:common:robustaLint").build();
        assertEquals(
            List.of(new Invocation(real(project), List.of("lint"))),
            readInvocations(record)
        );
    }

    @ParameterizedTest
    @ValueSource(strings = {"", "ext/\n"})
    void realEngineReportsEachFileOnceAcrossRepositories(String ignored) throws Exception {
        Path project = projectWithNestedRepository("nested-repository-native");
        Files.writeString(project.resolve(".gitignore"), ignored);
        List<String> files =
            List.of("Dirty.java", "app/Dirty.java", "ext/common/Dirty.java", "ext/core/Dirty.java");
        for (String file : files) {
            Files.writeString(project.resolve(file), "class Dirty{}\n");
        }

        BuildResult result = realRunner(project, "robustaFormat", "--continue").buildAndFail();
        assertEquals(
            files.size(),
            occurrences(result.getOutput(), "file is not formatted"),
            result.getOutput()
        );

        realRunner(project, "robustaFormatFix", "--args=ext/core/Dirty.java").build();
        for (String file : files) {
            assertEquals(
                file.equals("ext/core/Dirty.java") ? "class Dirty {}\n" : "class Dirty{}\n",
                Files.readString(project.resolve(file)),
                file
            );
        }
    }

    @Test
    void realEnginePreservesQualifiedAndUnqualifiedGradleSelection() throws Exception {
        Path rootSelection = copyFixture("root-selection");
        SourceSnapshot rootSources = snapshotSources(rootSelection);
        BuildResult rootFailure =
            realRunner(rootSelection, ":robustaCheck", CONFIGURATION_CACHE).buildAndFail();
        assertEquals(TaskOutcome.FAILED, rootFailure.task(":robustaCheck").getOutcome());
        assertNull(rootFailure.task(":alpha:robustaCheck"));
        assertNull(rootFailure.task(":beta:robustaCheck"));
        assertEquals(1, occurrences(rootFailure.getOutput(), "uppercase-long-suffix"));
        assertEquals(1, occurrences(rootFailure.getOutput(), "modifier-order"));
        assertTrue(rootFailure.getOutput().contains("Configuration cache entry stored"));
        rootSources.assertUnchanged();

        BuildResult reusedRootFailure =
            realRunner(rootSelection, ":robustaCheck", CONFIGURATION_CACHE).buildAndFail();
        assertEquals(TaskOutcome.FAILED, reusedRootFailure.task(":robustaCheck").getOutcome());
        assertTrue(reusedRootFailure.getOutput().contains("Reusing configuration cache"));
        assertTrue(reusedRootFailure.getOutput().contains("Configuration cache entry reused"));
        rootSources.assertUnchanged();

        Path projectSelection = copyFixture("project-selection");
        SourceSnapshot projectSources = snapshotSources(projectSelection);
        BuildResult alphaFailure =
            realRunner(projectSelection, ":alpha:robustaCheck").buildAndFail();
        assertNull(alphaFailure.task(":robustaCheck"));
        assertEquals(TaskOutcome.FAILED, alphaFailure.task(":alpha:robustaCheck").getOutcome());
        assertNull(alphaFailure.task(":beta:robustaCheck"));
        assertEquals(1, occurrences(alphaFailure.getOutput(), "uppercase-long-suffix"));
        assertFalse(alphaFailure.getOutput().contains("modifier-order"));
        assertFalse(alphaFailure.getOutput().contains("Beta.java"));
        projectSources.assertUnchanged();

        Path fanOut = copyFixture("fan-out");
        SourceSnapshot fanOutSources = snapshotSources(fanOut);
        BuildResult fanOutFailure = realRunner(fanOut, "robustaCheck", "--continue").buildAndFail();
        assertEquals(TaskOutcome.FAILED, fanOutFailure.task(":robustaCheck").getOutcome());
        assertEquals(TaskOutcome.SKIPPED, fanOutFailure.task(":alpha:robustaCheck").getOutcome());
        assertEquals(TaskOutcome.SKIPPED, fanOutFailure.task(":beta:robustaCheck").getOutcome());
        assertEquals(1, occurrences(fanOutFailure.getOutput(), "uppercase-long-suffix"));
        assertEquals(1, occurrences(fanOutFailure.getOutput(), "modifier-order"));
        fanOutSources.assertUnchanged();
    }

    private Path copyFixture(String destinationName) throws IOException {
        Path project = Files.createDirectories(temporaryDirectory.resolve(destinationName));
        FunctionalTestSupport.copyFixture(
            RobustaMultiProjectFunctionalTest.class,
            "multi-project",
            project
        );
        return project;
    }

    private static SourceSnapshot snapshotSources(Path project) throws IOException {
        Path alpha = project.resolve("alpha/src/main/java/alpha/Alpha.java");
        Path beta = project.resolve("beta/java/main/beta/Beta.java");
        return new SourceSnapshot(
            alpha,
            Files.readString(alpha, StandardCharsets.UTF_8),
            beta,
            Files.readString(beta, StandardCharsets.UTF_8)
        );
    }

    private record SourceSnapshot(Path alpha, String alphaBytes, Path beta, String betaBytes) {
        void assertUnchanged() throws IOException {
            assertEquals(alphaBytes, Files.readString(alpha, StandardCharsets.UTF_8));
            assertEquals(betaBytes, Files.readString(beta, StandardCharsets.UTF_8));
        }
    }

    private Path project(String name, String extraSettings) throws Exception {
        Path project = Files.createDirectories(temporaryDirectory.resolve(name));
        for (String directory : List.of("app/nested", "app/physical", "lib")) {
            Files.createDirectories(project.resolve(directory));
        }
        Files.createDirectories(temporaryDirectory.resolve("outside"));
        Files.writeString(
            project.resolve("settings.gradle.kts"),
            """
            rootProject.name = "fixture"
            include("app", "app:nested", "lib")
            """ + extraSettings
        );
        for (String directory : List.of("", "app", "app/nested", "lib")) {
            applyPlugin(project.resolve(directory));
        }
        return project;
    }

    /** A project whose {@code ext} directory is a repository holding two of its projects. */
    private Path projectWithNestedRepository(String name) throws Exception {
        Path project = project(name, "include(\"ext:common\", \"ext:core\")\n");
        Files.createDirectory(project.resolve(".git"));
        for (String directory : List.of("ext/common", "ext/core")) {
            applyPlugin(Files.createDirectories(project.resolve(directory)));
        }
        Files.createDirectory(project.resolve("ext/.git"));
        return project;
    }

    private static void applyPlugin(Path directory) throws IOException {
        Files.writeString(directory.resolve("build.gradle.kts"), PLUGIN_BUILD);
    }

    /** Runs the real engine quietly with one Java document on standard input. */
    private static Piped pipe(Path project, boolean succeeds, String... arguments) {
        List<String> quiet = new ArrayList<>(List.of("-q"));
        quiet.addAll(List.of(arguments));
        StringWriter output = new StringWriter();
        StringWriter errors = new StringWriter();
        GradleRunner runner = realRunner(project, quiet.toArray(String[]::new))
            .forwardStdOutput(output)
            .forwardStdError(errors);
        // GradleRunner's interface has no standard input; its implementation forwards one.
        ((DefaultGradleRunner) runner).withStandardInput(
            new ByteArrayInputStream("class Example{}\n".getBytes(StandardCharsets.UTF_8))
        );
        if (succeeds) {
            runner.build();
        } else {
            runner.buildAndFail();
        }
        return new Piped(output.toString(), errors.toString());
    }

    private record Piped(String output, String errors) {}

    /** Gradle may run independent tasks in either order, so compare their runs sorted by arguments. */
    private static List<Invocation> invocationsByArguments(Path record) throws IOException {
        return readInvocations(record).stream()
            .sorted(Comparator.comparing(run -> String.join(" ", run.arguments())))
            .toList();
    }

    private static String relative(String directory) {
        return Path.of(".").resolve(directory).toString();
    }

    private static Path real(Path path) {
        try {
            return path.toRealPath();
        } catch (IOException failure) {
            throw new UncheckedIOException(failure);
        }
    }
}
