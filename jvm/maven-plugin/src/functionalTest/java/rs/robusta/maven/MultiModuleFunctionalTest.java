package rs.robusta.maven;

import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;

import org.junit.jupiter.api.Test;
import org.junit.jupiter.api.io.TempDir;
import rs.robusta.plugin.common.FakeRobusta.Invocation;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;
import static rs.robusta.maven.FunctionalTestSupport.*;
import static rs.robusta.plugin.common.FakeRobusta.readInvocations;
import static rs.robusta.plugin.common.FakeRobusta.writeBehavior;

class MultiModuleFunctionalTest {
    @TempDir Path temporaryDirectory;

    @Test
    void rootGoalsSkipCoveredModules() throws Exception {
        Path root = reactor();
        Path wrapper = wrapper();
        Path record = temporaryDirectory.resolve("calls.txt");
        writeBehavior(temporaryDirectory, record, 0);
        for (String goal :
                List.of(
                    "check",
                    "check-diff",
                    "check-fix",
                    "format",
                    "format-diff",
                    "format-fix",
                    "lint",
                    "lint-diff",
                    "lint-fix",
                    "config-show",
                    "config-init",
                    "version"
                )) {
            Files.deleteIfExists(record);
            run(root, wrapper, goalCoordinate(goal));
            assertEquals(List.of(root.toRealPath().toString()), workingDirectories(record), goal);
        }
    }

    @Test
    void selectedNestedModulesRunConfigAndVersionGoalsInTheOutermostSelectedModule()
            throws Exception {
        Path root = reactor();
        Path wrapper = wrapper();
        Path record = temporaryDirectory.resolve("calls.txt");
        writeBehavior(temporaryDirectory, record, 0);
        run(root, wrapper, "-pl", "app", goalCoordinate("config-show"));
        assertEquals(
            List.of(new Invocation(root.resolve("app").toRealPath(), List.of("config"))),
            readInvocations(record)
        );
        Files.delete(record);
        run(root, wrapper, "-pl", "app/inner,app", goalCoordinate("config-init"));
        assertEquals(
            List.of(new Invocation(root.resolve("app").toRealPath(), List.of("init"))),
            readInvocations(record)
        );
        Files.delete(record);
        run(root, wrapper, "-pl", "app/inner,app", goalCoordinate("version"));
        assertEquals(
            List.of(new Invocation(root.resolve("app").toRealPath(), List.of("--version"))),
            readInvocations(record)
        );
        Files.delete(record);
        run(root, wrapper, "-pl", "app/inner", goalCoordinate("version"));
        assertEquals(
            List.of(new Invocation(root.resolve("app/inner").toRealPath(), List.of("--version"))),
            readInvocations(record)
        );
    }

    @Test
    void childStartUsesOnlyModulesMavenBuildsFromTheMarkedRoot() throws Exception {
        Path root = reactor();
        project(root.getParent().resolve("outside"));
        pom(root, "app", "sibling", "../outside");
        project(root.resolve("app/inner/leaf"));
        pom(root.resolve("app/inner"), "leaf");
        Path record = temporaryDirectory.resolve("calls.txt");
        writeBehavior(temporaryDirectory, record, 0);
        run(root.resolve("app/inner"), wrapper(), goalCoordinate("format"));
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
        Path record = temporaryDirectory.resolve("calls.txt");
        writeBehavior(temporaryDirectory, record, 0);
        run(root.resolve("app/inner"), wrapper(), goalCoordinate("format"));
        assertEquals(
            List.of(root.resolve("app").toRealPath().toString()),
            workingDirectories(record)
        );
    }

    @Test
    void noMarkerKeepsTheStartingModuleDespiteIncludingAncestors() throws Exception {
        Path outer = project(temporaryDirectory.resolve("outer"));
        project(outer.resolve("unrelated"));
        pom(outer, "unrelated");
        Path root = project(outer.resolve("build-root"));
        Path group = project(root.resolve("group"));
        Path leaf = project(group.resolve("leaf"));
        pom(group, "leaf");
        pom(root, "group");
        Path record = temporaryDirectory.resolve("calls.txt");
        writeBehavior(temporaryDirectory, record, 0);
        run(leaf, wrapper(), goalCoordinate("format"));
        assertEquals(
            List.of(new Invocation(leaf.toRealPath(), List.of("format"))),
            readInvocations(record)
        );
    }

    @Test
    void unrelatedAncestorPomDoesNotChangeAStandaloneScope() throws Exception {
        Path outer = project(temporaryDirectory.resolve("unrelated"));
        Path start = project(outer.resolve("standalone"));
        Path record = temporaryDirectory.resolve("calls.txt");
        Path wrapper = wrapper();
        writeBehavior(temporaryDirectory, record, 0);
        run(start, wrapper, goalCoordinate("format"));
        assertEquals(List.of(start.toRealPath().toString()), workingDirectories(record));
        Files.delete(record);
        pom(outer, "missing");
        run(start, wrapper, goalCoordinate("format"));
        assertEquals(List.of(start.toRealPath().toString()), workingDirectories(record));
    }

    @Test
    void anIncludingAncestorWithABrokenModuleDoesNotAffectTheChildStart() throws Exception {
        Path root = project(temporaryDirectory.resolve("root"));
        Path group = project(root.resolve("group"));
        Path leaf = project(group.resolve("leaf"));
        pom(group, "leaf");
        pom(root, "group", "missing");
        Path record = temporaryDirectory.resolve("calls.txt");
        Path wrapper = wrapper();
        writeBehavior(temporaryDirectory, record, 0);
        run(leaf, wrapper, goalCoordinate("format"));
        assertEquals(
            List.of(new Invocation(leaf.toRealPath(), List.of("format"))),
            readInvocations(record)
        );
        Files.delete(record);
        run(leaf, wrapper, "-N", goalCoordinate("format"));
        assertEquals(
            List.of(new Invocation(leaf.toRealPath(), List.of("format"))),
            readInvocations(record)
        );
    }

    @Test
    void selectedAndNonRecursiveReactorsRetainTheirScopeAndLauncherFileWorks() throws Exception {
        Path root = reactor();
        Path wrapper = wrapper();
        Path record = temporaryDirectory.resolve("calls.txt");
        writeBehavior(temporaryDirectory, record, 0);
        run(root, wrapper, "-pl", "app", goalCoordinate("format"));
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
        run(root.resolve("app"), wrapper, "-N", goalCoordinate("format"));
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
        run(
            wrapper,
            wrapper,
            "-f",
            root.resolve("app/pom.xml").toString(),
            goalCoordinate("format")
        );
        assertEquals(List.of(root.toRealPath().toString()), workingDirectories(record));
    }

    @Test
    void reverseSelectedModulesUsePhysicalCoverageAndResumeKeepsRemainingModules()
            throws Exception {
        Path root = reactor();
        Path wrapper = wrapper();
        Path record = temporaryDirectory.resolve("calls.txt");
        writeBehavior(temporaryDirectory, record, 0);
        run(root, wrapper, "-pl", "app/inner,app", goalCoordinate("format"));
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
        Result resumed = run(
            root,
            wrapper,
            "-pl",
            "app/inner,app,sibling",
            "-rf",
            ":app",
            goalCoordinate("format")
        );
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
    void noMarkerKeepsTheStartingDirectoryDespiteAnActiveAncestorProfile() throws Exception {
        Path root = project(temporaryDirectory.resolve("profile-root"));
        Path leaf = project(root.resolve("leaf with spaces"));
        String text = Files.readString(root.resolve("pom.xml"))
            .replace("<packaging>jar</packaging>", "<packaging>pom</packaging>")
            .replace(
                "</project>",
                """
                    <profiles><profile><id>include-leaf</id>
                    <activation><activeByDefault>true</activeByDefault></activation>
                    <modules><module>unused/../leaf with spaces</module></modules>
                    </profile></profiles></project>
                    """
            );
        Files.createDirectory(root.resolve("unused"));
        Files.writeString(root.resolve("pom.xml"), text);
        Path record = temporaryDirectory.resolve("calls.txt");
        writeBehavior(temporaryDirectory, record, 0);
        run(leaf, wrapper(), goalCoordinate("format"));
        assertEquals(
            List.of(new Invocation(leaf.toRealPath(), List.of("format"))),
            readInvocations(record)
        );
    }

    @Test
    void aLifecycleBindingInOnlyOneModuleIsNotCoveredByAnUnboundAncestor() throws Exception {
        Path root = reactor();
        declarePlugin(
            root.resolve("app/inner"),
            "<executions><execution><phase>validate</phase><goals><goal>format</goal></goals>"
                + "</execution></executions>"
        );
        Path record = temporaryDirectory.resolve("calls.txt");
        writeBehavior(temporaryDirectory, record, 0);
        run(root, wrapper(), "validate");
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
    void coveredModuleWithItsOwnPluginRealmStillSkips() throws Exception {
        Path root = reactor();
        declarePlugin(
            root.resolve("app"),
            separateRealmDependencies(temporaryDirectory.resolve("local-repo"))
        );
        Path wrapper = wrapper();
        Path record = temporaryDirectory.resolve("calls.txt");
        writeBehavior(temporaryDirectory, record, 0);
        for (String goal : List.of("format", "config-show")) {
            Files.deleteIfExists(record);
            run(root, wrapper, goalCoordinate(goal));
            assertEquals(List.of(root.toRealPath().toString()), workingDirectories(record), goal);
        }
    }

    @Test
    void aModuleTheEnclosingArgumentsMayExcludeRunsItsGoalEvenWhenScheduledFirst()
            throws Exception {
        Path root = reactor();
        // The root depends on the app, so Maven builds the app first.
        Path pom = root.resolve("pom.xml");
        Files.writeString(
            pom,
            Files.readString(pom).replace(
                "</project>",
                """
                    <dependencies><dependency><groupId>rs.robusta.functionaltest</groupId>
                    <artifactId>app</artifactId><version>1.0.0</version><type>pom</type>
                    </dependency></dependencies></project>
                    """
            )
        );
        Path wrapper = wrapper();
        Path record = temporaryDirectory.resolve("calls.txt");
        writeBehavior(temporaryDirectory, record, 0);
        run(root, wrapper, goalCoordinate("format"));
        assertEquals(
            List.of(new Invocation(root.toRealPath(), List.of("format"))),
            readInvocations(record)
        );

        declarePlugin(root, "<configuration><args>--ignore-pattern=app/</args></configuration>");
        Files.delete(record);
        run(root, wrapper, goalCoordinate("format"));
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
        inherit(root.resolve("app"), "../pom.xml", "--threads 2");
        inherit(root.resolve("app/inner"), "../../pom.xml", null);
        inherit(root.resolve("sibling"), "../pom.xml", null);
        Path pom = root.resolve("pom.xml");
        Files.writeString(
            pom,
            Files.readString(pom).replace("<properties>", "<properties><extra>--threads 1</extra>")
        );
        declarePlugin(root, "<configuration><args>${extra}</args></configuration>");
        Path wrapper = wrapper();
        Path record = temporaryDirectory.resolve("calls.txt");
        writeBehavior(temporaryDirectory, record, 0);
        run(root, wrapper, goalCoordinate("format"));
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
    void disjointAndPrunedModuleDirectoriesAreNotSkipped() throws Exception {
        Path root = reactor();
        project(root.resolve(".svn/generated"));
        project(root.resolve("nested-repo"));
        Files.createDirectory(root.resolve("nested-repo/.git"));
        Path outside = project(root.getParent().resolve("outside"));
        pom(root, "app", "sibling", ".svn/generated", "nested-repo", "../outside");
        Path record = temporaryDirectory.resolve("calls.txt");
        writeBehavior(temporaryDirectory, record, 0);
        run(root, wrapper(), goalCoordinate("format"));
        List<Invocation> calls = readInvocations(record);
        assertEquals(4, calls.size());
        for (Path path :
                List.of(root.resolve(".svn/generated"), root.resolve("nested-repo"), outside)) {
            Path scope = path.startsWith(root)
                ? Path.of(".").resolve(root.relativize(path))
                : path.toRealPath();
            assertTrue(
                calls.contains(
                    new Invocation(root.toRealPath(), List.of("format", scope.toString()))
                ),
                calls.toString()
            );
        }
    }

    @Test
    void realNativeRunVisitsEachSourceOnceAndUsesTheRootBaselineForSelectedModules()
            throws Exception {
        Path root = reactor();
        Path wrapper = wrapper();
        for (String path : List.of("Root.java", "app/App.java", "app/inner/Inner.java")) {
            writeJavaSource(
                root,
                path,
                "class " + Path.of(path).getFileName().toString().replace(".java", "") + "{}\n"
            );
        }
        Result format = runReal(
            root,
            wrapper,
            "-Drobusta.args=--reporter default",
            goalCoordinate("format-fix")
        );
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
        Result unbaselined = runMaven(
            root,
            temporaryDirectory.resolve("local-repo"),
            wrapper,
            "-pl",
            "app",
            goalCoordinate("lint")
        );
        assertEquals(1, unbaselined.exitCode(), unbaselined.output());
        runReal(root, wrapper, "-N", "-Drobusta.args=--suppress-all", goalCoordinate("lint"));
        assertTrue(
            Files.readString(root.resolve("robusta-suppressions.json")).contains("app/App.java")
        );
        writeJavaSource(root, "sibling/Sibling.java", "class Sibling { long n = 1l; }\n");
        Result selected = runReal(
            root,
            wrapper,
            "-pl",
            "app",
            "-Drobusta.args=--reporter default",
            goalCoordinate("lint")
        );
        assertTrue(selected.output().contains("on 2 files with"), selected.output());
        assertFalse(Files.exists(root.resolve("app/robusta-suppressions.json")));
    }

    @Test
    void realNativeRunFormatsOnlyTheNamedPathsInsideTheModule() throws Exception {
        Path root = reactor();
        Path wrapper = wrapper();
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
            Result rejected = runMaven(
                root,
                temporaryDirectory.resolve("local-repo"),
                wrapper,
                "-pl",
                "app",
                "-Drobusta.args=" + rejection.getKey(),
                goalCoordinate("format-fix")
            );
            assertEquals(1, rejected.exitCode(), rejected.output());
            assertTrue(rejected.output().contains(rejection.getValue()), rejected.output());
        }
        Result rootRejected = runMaven(
            root,
            temporaryDirectory.resolve("local-repo"),
            wrapper,
            "-N",
            "-Drobusta.args='" + outside + "'",
            goalCoordinate("format-fix")
        );
        assertEquals(1, rootRejected.exitCode(), rootRejected.output());
        assertTrue(rootRejected.output().contains(", not " + outside + "."), rootRejected.output());
        for (Path file : List.of(app, other, nested, sibling, outside)) {
            assertEquals(dirty, Files.readString(file));
        }

        runReal(
            root,
            wrapper,
            "-pl",
            "app",
            "-Drobusta.args=--threads 1 --reporter json"
                + " --config 'shared config/robusta.yaml' app/Dirty.java",
            goalCoordinate("format-fix")
        );
        assertEquals(formatted, Files.readString(app));
        for (Path file : List.of(other, nested, sibling)) {
            assertEquals(dirty, Files.readString(file));
        }

        runReal(
            root,
            wrapper,
            "-pl",
            "app",
            "-Drobusta.args='app/Nested Dir'",
            goalCoordinate("format-fix")
        );
        assertEquals(formatted, Files.readString(nested));
        assertEquals(dirty, Files.readString(other));
    }

    @Test
    void realNativeRunFormatsStandardInputUnderAVirtualPathInsideTheModule() throws Exception {
        Path root = reactor();
        Path wrapper = wrapper();
        String goal = goalCoordinate("format-fix");
        Map<String, List<String>> selections = Map.of(
            "Example.java",
            List.of("-q", "-N", "-Drobusta.args=--stdin-filepath Example.java", goal),
            "app/Example.java",
            List.of("-q", "-pl", "app", "-Drobusta.args=--stdin-filepath=app/Example.java", goal)
        );
        for (Map.Entry<String, List<String>> selection : selections.entrySet()) {
            Result result = pipe(root, wrapper, selection.getValue().toArray(String[]::new));
            assertEquals(0, result.exitCode(), result.output() + result.errors());
            assertEquals("class Example {}\n", result.output());
            assertFalse(Files.exists(root.resolve(selection.getKey())));
        }
    }

    @Test
    void realNativeRunRejectsStandardInputOutsideTheModuleOrBesideFileSelection() throws Exception {
        Path root = reactor();
        Path wrapper = wrapper();
        Result outside = pipe(
            root,
            wrapper,
            "-pl",
            "app",
            "-Drobusta.args=--stdin-filepath sibling/Example.java",
            goalCoordinate("format-fix")
        );
        assertEquals(1, outside.exitCode(), outside.output());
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
            Result rejected = pipe(
                root,
                wrapper,
                "-N",
                "-Drobusta.args=" + conflict.getValue(),
                goalCoordinate(conflict.getKey())
            );
            assertEquals(1, rejected.exitCode(), rejected.output());
            assertTrue(
                rejected.errors().contains("`--stdin-filepath` cannot be combined with"),
                rejected.errors()
            );
        }
    }

    @Test
    void realNativeRunFormatsAModuleTheEnclosingModuleIgnores() throws Exception {
        Path root = reactor();
        declarePlugin(root, "<configuration><args>--ignore-pattern=app/</args></configuration>");
        writeJavaSource(root, "Root.java", "class Root{}\n");
        writeJavaSource(root, "app/App.java", "class App{}\n");
        writeJavaSource(root, "sibling/Sibling.java", "class Sibling {}\n");
        runReal(root, wrapper(), goalCoordinate("format-fix"));
        assertEquals("class Root {}\n", Files.readString(root.resolve("Root.java")));
        assertEquals("class App {}\n", Files.readString(root.resolve("app/App.java")));
    }

    private Path reactor() throws Exception {
        Path root = project(temporaryDirectory.resolve("root"));
        project(root.resolve("app/inner"));
        project(root.resolve("app"));
        project(root.resolve("sibling"));
        pom(root.resolve("app"), "inner");
        pom(root, "app", "sibling");
        Files.createDirectory(root.resolve(".mvn"));
        return root;
    }

    private Path project(Path directory) throws Exception {
        Files.createDirectories(directory);
        pom(directory);
        return directory;
    }

    private void pom(Path directory, String... modules) throws Exception {
        String id = directory.getFileName().toString().replace(' ', '-');
        String text = minimalPom(id);
        if (modules.length != 0) {
            StringBuilder entries = new StringBuilder("<modules>");
            for (String module : modules) {
                entries.append("<module>").append(module).append("</module>");
            }
            entries.append("</modules>");
            text = text
                .replace("<packaging>jar</packaging>", "<packaging>pom</packaging>")
                .replace("</project>", entries + "</project>");
        }
        Files.writeString(directory.resolve("pom.xml"), text);
    }

    private void declarePlugin(Path directory, String declaration) throws Exception {
        String plugin = """
                <build><plugins><plugin><groupId>rs.robusta</groupId><artifactId>robusta-maven-plugin</artifactId>
                <version>%s</version>%s</plugin></plugins></build></project>
                """
            .formatted(pluginVersion(), declaration);
        Path pom = directory.resolve("pom.xml");
        Files.writeString(pom, Files.readString(pom).replace("</project>", plugin));
    }

    private void inherit(Path directory, String rootPom, String extra) throws Exception {
        String parent =
            "<parent><groupId>rs.robusta.functionaltest</groupId>"
            + "<artifactId>root</artifactId><version>1.0.0</version>"
            + "<relativePath>"
            + rootPom
            + "</relativePath></parent>";
        Path pom = directory.resolve("pom.xml");
        String text = Files.readString(pom).replace("</modelVersion>", "</modelVersion>" + parent);
        if (extra != null) {
            text = text.replace("<properties>", "<properties><extra>" + extra + "</extra>");
        }
        Files.writeString(pom, text);
    }

    private Path wrapper() throws Exception {
        return createProject(temporaryDirectory, "launcher", minimalPom("launcher"));
    }

    private Result run(Path project, Path wrapper, String... arguments) throws Exception {
        Result result = runFakeMaven(
            project,
            temporaryDirectory.resolve("local-repo"),
            wrapper,
            arguments
        );
        assertEquals(0, result.exitCode(), result.output());
        return result;
    }

    private Result pipe(Path project, Path wrapper, String... arguments) throws Exception {
        return pipeMaven(
            project,
            temporaryDirectory.resolve("local-repo"),
            wrapper,
            "class Example{}\n",
            arguments
        );
    }

    private Result runReal(Path project, Path wrapper, String... arguments) throws Exception {
        Result result = runMaven(
            project,
            temporaryDirectory.resolve("local-repo"),
            wrapper,
            arguments
        );
        assertEquals(0, result.exitCode(), result.output());
        return result;
    }

    private List<String> workingDirectories(Path record) throws Exception {
        List<String> directories = new ArrayList<>();
        for (Invocation invocation : readInvocations(record)) {
            directories.add(invocation.cwd().toRealPath().toString());
        }
        return directories;
    }
}
