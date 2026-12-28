package rs.robusta.maven;

import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;

import org.junit.jupiter.api.BeforeEach;
import org.junit.jupiter.api.Test;
import org.junit.jupiter.api.io.TempDir;
import org.junit.jupiter.params.ParameterizedTest;
import org.junit.jupiter.params.provider.ValueSource;
import rs.robusta.maven.MavenRunner.Result;
import rs.robusta.plugin.common.FakeRobusta.Invocation;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;
import static rs.robusta.maven.FunctionalTestSupport.*;
import static rs.robusta.plugin.common.FakeRobusta.readInvocations;
import static rs.robusta.plugin.common.FakeRobusta.writeBehavior;

class MultiModuleFunctionalTest {
    @TempDir Path temporaryDirectory;
    @TempDir Path localRepository;
    private Path launcher;
    private Path record;

    @BeforeEach
    void recordRuns() throws Exception {
        // The wrapper brings a .mvn directory, which would mark the root of a reactor holding it.
        launcher = createProject(temporaryDirectory.resolve("launcher"));
        record = temporaryDirectory.resolve("calls.txt");
        writeBehavior(temporaryDirectory, record, 0);
    }

    @Test
    void rootGoalsSkipCoveredModules() throws Exception {
        Path root = reactor();
        for (String goal : List.of("format", "config")) {
            Files.deleteIfExists(record);
            maven(root).withArguments(goalCoordinate(goal)).runNoError();
            assertEquals(List.of(root.toRealPath().toString()), workingDirectories(), goal);
        }
    }

    @Test
    void selectedNestedModulesRunConfigAndVersionGoalsInTheOutermostSelectedModule()
            throws Exception {
        Path root = reactor();
        maven(root).withArguments("-pl", "app", goalCoordinate("config")).runNoError();
        assertEquals(
            List.of(new Invocation(root.resolve("app").toRealPath(), List.of("config"))),
            readInvocations(record)
        );
        Files.delete(record);
        maven(root).withArguments("-pl", "app/inner,app", goalCoordinate("init")).runNoError();
        assertEquals(
            List.of(new Invocation(root.resolve("app").toRealPath(), List.of("init"))),
            readInvocations(record)
        );
        Files.delete(record);
        maven(root).withArguments("-pl", "app/inner,app", goalCoordinate("version")).runNoError();
        assertEquals(
            List.of(new Invocation(root.resolve("app").toRealPath(), List.of("--version"))),
            readInvocations(record)
        );
        Files.delete(record);
        maven(root).withArguments("-pl", "app/inner", goalCoordinate("version")).runNoError();
        assertEquals(
            List.of(new Invocation(root.resolve("app/inner").toRealPath(), List.of("--version"))),
            readInvocations(record)
        );
    }

    @Test
    void childStartUsesOnlyModulesMavenBuildsFromTheMarkedRoot() throws Exception {
        Path root = reactor();
        writeProject(root.getParent().resolve("outside"));
        writeProject(root, modules("app", "sibling", "../outside"));
        writeProject(root.resolve("app/inner/leaf"));
        writeProject(root.resolve("app/inner"), modules("leaf"));
        maven(root.resolve("app/inner")).withArguments(goalCoordinate("format")).runNoError();
        assertEquals(
            List.of(
                new Invocation(
                    root.toRealPath(),
                    List.of("format", Path.of(".").resolve("app/inner").toString())
                )
            ),
            readInvocations(record)
        );
    }

    @Test
    void nearestMarkerWinsOverAnOuterAggregator() throws Exception {
        Path root = reactor();
        Files.createDirectories(root.resolve("app/.mvn"));
        maven(root.resolve("app/inner")).withArguments(goalCoordinate("format")).runNoError();
        assertEquals(List.of(root.resolve("app").toRealPath().toString()), workingDirectories());
    }

    @Test
    void noMarkerKeepsTheStartingModuleDespiteIncludingAncestors() throws Exception {
        Path outer = writeProject(temporaryDirectory.resolve("outer"), modules("unrelated"));
        writeProject(outer.resolve("unrelated"));
        Path root = writeProject(outer.resolve("build-root"), modules("group"));
        Path group = writeProject(root.resolve("group"), modules("leaf with spaces"));
        Path leaf = writeProject(group.resolve("leaf with spaces"));
        maven(leaf).withArguments(goalCoordinate("format")).runNoError();
        assertEquals(
            List.of(new Invocation(leaf.toRealPath(), List.of("format"))),
            readInvocations(record)
        );
    }

    @Test
    void selectedAndNonRecursiveReactorsRetainTheirScopeAndLauncherFileWorks() throws Exception {
        Path root = reactor();
        maven(root).withArguments("-pl", "app", goalCoordinate("format")).runNoError();
        assertEquals(
            List.of(
                new Invocation(
                    root.toRealPath(),
                    List.of("format", Path.of(".").resolve("app").toString())
                )
            ),
            readInvocations(record)
        );
        Files.delete(record);
        maven(root.resolve("app")).withArguments("-N", goalCoordinate("format")).runNoError();
        assertEquals(
            List.of(
                new Invocation(
                    root.toRealPath(),
                    List.of("format", Path.of(".").resolve("app").toString())
                )
            ),
            readInvocations(record)
        );
        Files.delete(record);
        maven(launcher)
            .withArguments("-f", root.resolve("app/pom.xml").toString(), goalCoordinate("format"))
            .runNoError();
        assertEquals(List.of(root.toRealPath().toString()), workingDirectories());
    }

    @Test
    void reverseSelectedModulesUsePhysicalCoverageAndResumeKeepsRemainingModules()
            throws Exception {
        Path root = reactor();
        maven(root).withArguments("-pl", "app/inner,app", goalCoordinate("format")).runNoError();
        assertEquals(
            List.of(
                new Invocation(
                    root.toRealPath(),
                    List.of("format", Path.of(".").resolve("app").toString())
                )
            ),
            readInvocations(record)
        );
        Files.delete(record);
        Result resumed = maven(root)
            .withArguments("-pl", "app/inner,app,sibling", "-rf", ":app", goalCoordinate("format"))
            .runNoError();
        List<Invocation> calls = readInvocations(record);
        assertEquals(2, calls.size(), calls + resumed.output());
        assertTrue(
            calls.contains(
                new Invocation(
                    root.toRealPath(),
                    List.of("format", Path.of(".").resolve("app").toString())
                )
            ),
            calls.toString()
        );
        assertTrue(
            calls.contains(
                new Invocation(
                    root.toRealPath(),
                    List.of("format", Path.of(".").resolve("sibling").toString())
                )
            ),
            calls.toString()
        );
    }

    @Test
    void aLifecycleBindingInOnlyOneModuleIsNotCoveredByAnUnboundAncestor() throws Exception {
        Path root = reactor();
        String withoutPhase = validateExecution("format").replace("<phase>validate</phase>", "");
        writeProject(root.resolve("app"), modules("inner"), robustaBuild(withoutPhase));
        writeProject(root.resolve("app/inner"), robustaBuild(validateExecution("format")));
        maven(root).withArguments("validate").runNoError();
        assertEquals(
            List.of(
                new Invocation(
                    root.toRealPath(),
                    List.of("format", Path.of(".").resolve("app/inner").toString())
                )
            ),
            readInvocations(record)
        );
    }

    @Test
    void modulesInheritingALifecycleBindingSkip() throws Exception {
        Path root = reactorWithNestedRepository();
        writeProject(root.resolve("app"), parent("../pom.xml"), modules("inner"));
        for (String module : List.of("app/inner", "ext/common", "ext/core")) {
            writeProject(root.resolve(module), parent("../../pom.xml"));
        }
        String common = Path.of(".").resolve("ext/common").toString();
        String core = Path.of(".").resolve("ext/core").toString();
        Map<String, List<String>> commands =
            Map.of("format", List.of("format", ".", common, core), "config", List.of("config"));
        for (Map.Entry<String, List<String>> command : commands.entrySet()) {
            writeProject(
                root,
                modules("app", "sibling", "ext/common", "ext/core"),
                robustaBuild(validateExecution(command.getKey()))
            );
            Files.deleteIfExists(record);
            maven(root).withArguments("validate").runNoError();
            assertEquals(
                List.of(new Invocation(root.toRealPath(), command.getValue())),
                readInvocations(record)
            );
        }
    }

    @Test
    void lifecycleBindingsOfOneCommandSkipOnlyInTheSamePhaseWithTheSameArguments()
            throws Exception {
        Path root = reactor();
        writeProject(root, modules("app", "sibling"), binding("outer", "validate", "--threads=1"));
        writeProject(
            root.resolve("app"),
            modules("inner"),
            binding("outer", "initialize", "--threads=1")
        );
        writeProject(root.resolve("app/inner"), binding("inner", "validate", "--threads=1"));
        writeProject(root.resolve("sibling"), binding("outer", "validate", "--threads=2"));
        maven(root).withArguments("initialize").runNoError();
        String app = Path.of(".").resolve("app").toString();
        String sibling = Path.of(".").resolve("sibling").toString();
        assertEquals(
            List.of(
                new Invocation(root.toRealPath(), List.of("format", app, "--threads=1")),
                new Invocation(root.resolve("app").toRealPath(), List.of("config", "--threads=1")),
                new Invocation(root.toRealPath(), List.of("format", sibling, "--threads=2")),
                new Invocation(root.toRealPath(), List.of("format", "--threads=1")),
                new Invocation(root.toRealPath(), List.of("config", "--threads=1"))
            ),
            readInvocations(record)
        );
    }

    @Test
    void coveredModuleWithItsOwnPluginRealmStillSkips() throws Exception {
        Path root = reactor();
        writeProject(
            root.resolve("app"),
            modules("inner"),
            robustaBuild(separateRealmDependencies(localRepository))
        );
        for (String goal : List.of("format", "config")) {
            Files.deleteIfExists(record);
            maven(root).withArguments(goalCoordinate(goal)).runNoError();
            assertEquals(List.of(root.toRealPath().toString()), workingDirectories(), goal);
        }
    }

    @Test
    void aModuleTheEnclosingArgumentsMayExcludeRunsItsGoalEvenWhenScheduledFirst()
            throws Exception {
        Path root = reactor();
        // The root depends on the app, so Maven builds the app first.
        String dependsOnApp = """
            <dependencies><dependency><groupId>rs.robusta.functionaltest</groupId>
            <artifactId>app</artifactId><version>1.0.0</version><type>pom</type>
            </dependency></dependencies>
            """;
        writeProject(root, modules("app", "sibling"), dependsOnApp);
        maven(root).withArguments(goalCoordinate("format")).runNoError();
        assertEquals(
            List.of(new Invocation(root.toRealPath(), List.of("format"))),
            readInvocations(record)
        );

        writeProject(
            root,
            modules("app", "sibling"),
            dependsOnApp,
            robustaBuild(argsConfiguration("--ignore-pattern=app/"))
        );
        Files.delete(record);
        maven(root).withArguments(goalCoordinate("format")).runNoError();
        Path app = Path.of(".").resolve("app");
        Path sibling = Path.of(".").resolve("sibling");
        assertEquals(
            List.of(
                new Invocation(root.toRealPath(), List.of("format", app.toString())),
                new Invocation(root.toRealPath(), List.of("format", sibling.toString())),
                new Invocation(root.toRealPath(), List.of("format", "--ignore-pattern=app/"))
            ),
            readInvocations(record)
        );
    }

    @Test
    void argumentsOfTheCommandLineExecutionDecideWhichModulesSkip() throws Exception {
        Path root = reactor();
        writeProject(
            root,
            modules("app", "sibling"),
            robustaBuild(
                "<executions><execution><id>default-cli</id>",
                argsConfiguration("--ignore-pattern=app/"),
                "</execution></executions>"
            )
        );
        maven(root).withArguments(goalCoordinate("format")).runNoError();
        Path app = Path.of(".").resolve("app");
        Path sibling = Path.of(".").resolve("sibling");
        assertEquals(
            List.of(
                new Invocation(root.toRealPath(), List.of("format", app.toString())),
                new Invocation(root.toRealPath(), List.of("format", sibling.toString())),
                new Invocation(root.toRealPath(), List.of("format", "--ignore-pattern=app/"))
            ),
            readInvocations(record)
        );
    }

    @Test
    void modulesInheritingTheEnclosingArgumentsSkipUnlessTheirValuesDiffer() throws Exception {
        Path root = reactor();
        writeProject(
            root,
            modules("app", "sibling"),
            extraProperty("--threads 1"),
            robustaBuild(argsConfiguration("${extra}"))
        );
        writeProject(
            root.resolve("app"),
            parent("../pom.xml"),
            modules("inner"),
            extraProperty("--threads 2")
        );
        writeProject(root.resolve("app/inner"), parent("../../pom.xml"));
        writeProject(root.resolve("sibling"), parent("../pom.xml"));
        maven(root).withArguments(goalCoordinate("format")).runNoError();
        Path app = Path.of(".").resolve("app");
        assertEquals(
            List.of(
                new Invocation(root.toRealPath(), List.of("format", "--threads", "1")),
                new Invocation(
                    root.toRealPath(),
                    List.of("format", app.toString(), "--threads", "2")
                )
            ),
            readInvocations(record)
        );
    }

    @Test
    void disjointModuleDirectoriesAreNotSkipped() throws Exception {
        Path root = reactor();
        Path outside = writeProject(root.getParent().resolve("outside"));
        writeProject(root, modules("app", "sibling", "../outside"));
        maven(root).withArguments(goalCoordinate("format")).runNoError();
        assertEquals(
            List.of(
                new Invocation(
                    root.toRealPath(),
                    List.of("format", outside.toRealPath().toString())
                ),
                new Invocation(root.toRealPath(), List.of("format"))
            ),
            readInvocations(record)
        );
    }

    @Test
    void innerModulesInADifferentRepositoryJoinTheOuterRun() throws Exception {
        Path root = reactorWithNestedRepository();
        writeProject(root.resolve(".svn/generated"));
        writeProject(root, modules("app", "sibling", "ext/common", "ext/core", ".svn/generated"));
        String common = Path.of(".").resolve("ext/common").toString();
        String core = Path.of(".").resolve("ext/core").toString();
        String generated = Path.of(".").resolve(".svn/generated").toString();
        maven(root).withArguments(goalCoordinate("format")).runNoError();
        assertEquals(
            List.of(
                new Invocation(root.toRealPath(), List.of("format", ".", common, core, generated))
            ),
            readInvocations(record)
        );

        Files.delete(record);
        maven(root).withArguments(goalCoordinate("config")).runNoError();
        assertEquals(
            List.of(new Invocation(root.toRealPath(), List.of("config"))),
            readInvocations(record)
        );

        Files.delete(record);
        writeProject(root.resolve("ext/common"), robustaBuild(argsConfiguration("--threads=1")));
        maven(root)
            .withArguments("-pl", ".,ext/common,ext/core", goalCoordinate("format"))
            .runNoError();
        assertEquals(
            List.of(
                new Invocation(root.toRealPath(), List.of("format", common, "--threads=1")),
                new Invocation(root.toRealPath(), List.of("format", ".", core))
            ),
            readInvocations(record)
        );
    }

    @ParameterizedTest
    @ValueSource(strings = {"", "ext/\n"})
    void realNativeRunReportsEachFileOnceAcrossRepositories(String ignored) throws Exception {
        Path root = reactorWithNestedRepository();
        Files.writeString(root.resolve(".gitignore"), ignored);
        List<String> files =
            List.of("Dirty.java", "app/Dirty.java", "ext/common/Dirty.java", "ext/core/Dirty.java");
        for (String file : files) {
            writeJavaSource(root, file, "class Dirty{}\n");
        }
        Result checked =
            realMaven(root).withArguments("--fail-at-end", goalCoordinate("format")).runHasError();
        assertEquals(
            files.size(),
            checked
                .output()
                .lines()
                .filter(line -> line.contains("file is not formatted"))
                .count(),
            checked.output()
        );

        realMaven(root)
            .withArguments("-Drobusta.args=ext/core/Dirty.java", goalCoordinate("format-fix"))
            .runNoError();
        for (String file : files) {
            assertEquals(
                file.equals("ext/core/Dirty.java") ? "class Dirty {}\n" : "class Dirty{}\n",
                Files.readString(root.resolve(file)),
                file
            );
        }
    }

    @Test
    void realNativeRunVisitsEachSourceOnceAndUsesTheRootBaselineForSelectedModules()
            throws Exception {
        Path root = reactor();
        for (String path : List.of("Root.java", "app/App.java", "app/inner/Inner.java")) {
            writeJavaSource(
                root,
                path,
                "class " + Path.of(path).getFileName().toString().replace(".java", "") + "{}\n"
            );
        }
        Result format = realMaven(root)
            .withArguments("-Drobusta.args=--reporter default", goalCoordinate("format-fix"))
            .runNoError();
        assertEquals(
            1,
            format
                .output()
                .lines()
                .filter(line -> line.contains("on 3 files using"))
                .count(),
            format.output()
        );
        assertFalse(format.output().contains("on 1 file"), format.output());
        Files.writeString(
            root.resolve("robusta.yaml"),
            "lint:\n  rules:\n    uppercase-long-suffix: deny\n"
        );
        writeJavaSource(root, "app/App.java", "class App { long n = 1l; }\n");
        realMaven(root).withArguments("-pl", "app", goalCoordinate("lint")).runHasError();
        realMaven(root)
            .withArguments("-N", "-Drobusta.args=--suppress-all", goalCoordinate("lint"))
            .runNoError();
        assertTrue(
            Files.readString(root.resolve("robusta-suppressions.json")).contains("app/App.java")
        );
        writeJavaSource(root, "sibling/Sibling.java", "class Sibling { long n = 1l; }\n");
        Result selected = realMaven(root)
            .withArguments(
                "-pl",
                "app",
                "-Drobusta.args=--reporter default",
                goalCoordinate("lint")
            )
            .runNoError();
        assertTrue(selected.output().contains("on 2 files with"), selected.output());
        assertFalse(Files.exists(root.resolve("app/robusta-suppressions.json")));
    }

    @Test
    void realNativeRunFormatsOnlyTheNamedPathsInsideTheModule() throws Exception {
        Path root = reactor();
        Files.createDirectories(root.resolve("shared config"));
        Files.writeString(root.resolve("shared config/robusta.yaml"), "lint:\n  rules: {}\n");
        String dirty = "class Dirty{}\n";
        String formatted = "class Dirty {}\n";
        Path app = root.resolve("app/Dirty.java");
        Path other = root.resolve("app/Other.java");
        Path nested = root.resolve("app/Nested Dir/Dirty.java");
        Path sibling = root.resolve("sibling/Dirty.java");
        Path outside = temporaryDirectory.resolve("outside/Dirty.java");
        for (Path file : List.of(app, other, nested, sibling, outside)) {
            writeJavaSource(file.getParent(), file.getFileName().toString(), dirty);
        }

        String appScope =
            "robusta.args can only select paths inside " + root.resolve("app").toRealPath();
        Map<String, String> rejections = Map.of(
            "--threads 1 sibling",
            appScope + ", not sibling.",
            "--threads 1 -- sibling/Dirty.java",
            appScope + ", not sibling/Dirty.java.",
            "'" + sibling + "'",
            appScope + ", not " + sibling + "."
        );
        for (Map.Entry<String, String> rejection : rejections.entrySet()) {
            Result rejected = realMaven(root)
                .withArguments(
                    "-pl",
                    "app",
                    "-Drobusta.args=" + rejection.getKey(),
                    goalCoordinate("format-fix")
                )
                .runHasError();
            assertTrue(rejected.output().contains(rejection.getValue()), rejected.output());
        }
        Result rootRejected = realMaven(root)
            .withArguments("-N", "-Drobusta.args='" + outside + "'", goalCoordinate("format-fix"))
            .runHasError();
        assertTrue(rootRejected.output().contains(", not " + outside + "."), rootRejected.output());
        for (Path file : List.of(app, other, nested, sibling, outside)) {
            assertEquals(dirty, Files.readString(file));
        }

        realMaven(root)
            .withArguments(
                "-pl",
                "app",
                "-Drobusta.args=--threads 1 --reporter json"
                    + " --config 'shared config/robusta.yaml' app/Dirty.java",
                goalCoordinate("format-fix")
            )
            .runNoError();
        assertEquals(formatted, Files.readString(app));
        for (Path file : List.of(other, nested, sibling)) {
            assertEquals(dirty, Files.readString(file));
        }

        realMaven(root)
            .withArguments(
                "-pl",
                "app",
                "-Drobusta.args='app/Nested Dir'",
                goalCoordinate("format-fix")
            )
            .runNoError();
        assertEquals(formatted, Files.readString(nested));
        assertEquals(dirty, Files.readString(other));
    }

    @Test
    void realNativeRunFormatsStandardInputUnderAVirtualPathInsideTheModule() throws Exception {
        Path root = reactor();
        String goal = goalCoordinate("format-fix");
        Map<String, List<String>> selections = Map.of(
            "Example.java",
            List.of("-q", "-N", "-Drobusta.args=--stdin-filepath Example.java", goal),
            "app/Example.java",
            List.of("-q", "-pl", "app", "-Drobusta.args=--stdin-filepath=app/Example.java", goal)
        );
        for (Map.Entry<String, List<String>> selection : selections.entrySet()) {
            Result result = realMaven(root)
                .withInput("class Example{}\n")
                .withArguments(selection.getValue().toArray(String[]::new))
                .runNoError();
            assertEquals("class Example {}\n", result.output());
            assertFalse(Files.exists(root.resolve(selection.getKey())));
        }
    }

    @Test
    void realNativeRunRejectsStandardInputOutsideTheModuleOrBesideFileSelection() throws Exception {
        Path root = reactor();
        Result outside = realMaven(root)
            .withInput("class Example{}\n")
            .withArguments(
                "-pl",
                "app",
                "-Drobusta.args=--stdin-filepath sibling/Example.java",
                goalCoordinate("format-fix")
            )
            .runHasError();
        String appScope =
            "robusta.args can only select paths inside " + root.resolve("app").toRealPath();
        assertTrue(
            outside.output().contains(appScope + ", not sibling/Example.java."),
            outside.output()
        );
        Map<String, String> conflicts = Map.of(
            "format-fix",
            "--stdin-filepath Example.java Other.java",
            "format-diff",
            "--stdin-filepath Example.java"
        );
        for (Map.Entry<String, String> conflict : conflicts.entrySet()) {
            Result rejected = realMaven(root)
                .withInput("class Example{}\n")
                .withArguments(
                    "-N",
                    "-Drobusta.args=" + conflict.getValue(),
                    goalCoordinate(conflict.getKey())
                )
                .runHasError();
            assertTrue(
                rejected.errors().contains("`--stdin-filepath` cannot be combined with"),
                rejected.errors()
            );
        }
    }

    @Test
    void realNativeRunFormatsAModuleTheEnclosingModuleIgnores() throws Exception {
        Path root = reactor();
        writeProject(
            root,
            modules("app", "sibling"),
            robustaBuild(argsConfiguration("--ignore-pattern=app/"))
        );
        writeJavaSource(root, "Root.java", "class Root{}\n");
        writeJavaSource(root, "app/App.java", "class App{}\n");
        writeJavaSource(root, "sibling/Sibling.java", "class Sibling {}\n");
        realMaven(root).withArguments(goalCoordinate("format-fix")).runNoError();
        assertEquals("class Root {}\n", Files.readString(root.resolve("Root.java")));
        assertEquals("class App {}\n", Files.readString(root.resolve("app/App.java")));
    }

    private Path reactor() throws Exception {
        Path root = temporaryDirectory.resolve("root");
        writeProject(root, modules("app", "sibling"));
        writeProject(root.resolve("app"), modules("inner"));
        writeProject(root.resolve("app/inner"));
        writeProject(root.resolve("sibling"));
        Files.createDirectory(root.resolve(".mvn"));
        return root;
    }

    /** A reactor whose {@code ext} directory is a repository holding two of its modules. */
    private Path reactorWithNestedRepository() throws Exception {
        Path root = reactor();
        writeProject(root, modules("app", "sibling", "ext/common", "ext/core"));
        writeProject(root.resolve("ext/common"));
        writeProject(root.resolve("ext/core"));
        Files.createDirectory(root.resolve(".git"));
        Files.createDirectory(root.resolve("ext/.git"));
        return root;
    }

    private static String parent(String relativePath) {
        return """
            <parent><groupId>rs.robusta.functionaltest</groupId><artifactId>root</artifactId>
            <version>1.0.0</version><relativePath>%s</relativePath></parent>
            """
            .formatted(relativePath);
    }

    /** The {@code <build>} that binds the format and config goals to {@code phase}. */
    private static String binding(String id, String phase, String args) {
        return robustaBuild(
            """
            <executions><execution><id>%s</id><phase>%s</phase>
            <goals><goal>format</goal><goal>config</goal></goals>%s</execution></executions>
            """
                .formatted(id, phase, argsConfiguration(args))
        );
    }

    private static String extraProperty(String value) {
        return "<properties><extra>" + value + "</extra></properties>";
    }

    private MavenRunner maven(Path project) throws Exception {
        return runner(project, localRepository).withWrapperProject(launcher);
    }

    private MavenRunner realMaven(Path project) {
        return realRunner(project, localRepository).withWrapperProject(launcher);
    }

    private List<String> workingDirectories() throws Exception {
        List<String> directories = new ArrayList<>();
        for (Invocation invocation : readInvocations(record)) {
            directories.add(invocation.cwd().toRealPath().toString());
        }
        return directories;
    }
}
