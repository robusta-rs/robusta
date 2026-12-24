package rs.robusta.maven;

import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.jar.JarFile;
import java.util.stream.Stream;

import org.junit.jupiter.api.Test;
import org.junit.jupiter.api.io.TempDir;
import rs.robusta.maven.MavenRunner.Result;
import rs.robusta.plugin.common.FakeRobusta;
import rs.robusta.plugin.common.FakeRobusta.Invocation;
import rs.robusta.plugin.common.RobustaFixedCommand;
import rs.robusta.plugin.common.RobustaPlatform;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;
import static rs.robusta.maven.FunctionalTestSupport.*;
import static rs.robusta.plugin.common.FakeRobusta.readInvocations;

/**
 * Drives real {@code ./mvnw} builds against the plugin published by the {@code functionalTest}
 * Gradle task, proving the binary is actually resolved and invoked from a Maven build, not just
 * from unit-tested Java classes.
 */
class RobustaMavenPluginFunctionalTest {
    @TempDir Path temporaryDirectory;
    @TempDir Path localRepository;

    @Test
    void binaryFormatsACleanFile() throws Exception {
        Path project = createProject(temporaryDirectory.resolve("clean"));
        writeJavaSource(project, "src/main/java/example/Clean.java", """
            package example;

            final class Clean {
              long value() {
                return 1L;
              }
            }
            """);

        realRunner(project, localRepository).withArguments(goalCoordinate("format")).runNoError();
    }

    @Test
    void binaryFailsOnMisformattedSource() throws Exception {
        Path project = createProject(temporaryDirectory.resolve("dirty"));
        writeJavaSource(
            project,
            "src/main/java/example/Dirty.java",
            "package example;\nfinal class Dirty{long value(){return 1L;}}\n"
        );

        Result result = realRunner(project, localRepository)
            .withArguments(goalCoordinate("format"))
            .runHasError();
        assertTrue(result.output().contains("BUILD FAILURE"), result.output());
    }

    @Test
    void failsWhenThePluginRepositoriesLackTheRunningPlatformsJar() throws Exception {
        Path repository = temporaryDirectory.resolve("plugin-only");
        Path plugin = Path.of(System.getProperty("robusta.functionalTest.repository"))
            .resolve("rs/robusta/robusta-maven-plugin");
        try (Stream<Path> files = Files.walk(plugin)) {
            for (Path file : files.filter(Files::isRegularFile).toList()) {
                Path copy = repository
                    .resolve("rs/robusta/robusta-maven-plugin")
                    .resolve(plugin.relativize(file));
                Files.createDirectories(copy.getParent());
                Files.copy(file, copy);
            }
        }
        // Under the id `central`, the repository replaces Maven Central, which may serve the jar.
        Path project = createProject(temporaryDirectory.resolve("missing"));
        Path pom = project.resolve("pom.xml");
        Files.writeString(
            pom,
            Files.readString(pom)
                .replace("<id>robusta-functional-test</id>", "<id>central</id>")
                .replace(pluginRepositoryUrl(), repository.toUri().toString())
        );

        Result result = new MavenRunner(project, localRepository)
            .withArguments(goalCoordinate("version"))
            .runHasError();
        assertTrue(result.output().contains("rs.robusta:robusta-binary:jar:"), result.output());
    }

    @Test
    void thePublishedPluginJarHoldsNoBinary() throws Exception {
        try (JarFile jar = new JarFile(publishedPlugin("jar").toFile())) {
            assertFalse(
                jar.stream()
                    .map(entry -> entry.getName().substring(entry.getName().lastIndexOf('/') + 1))
                    .anyMatch(name -> name.startsWith("robusta-"))
            );
        }
    }

    @Test
    void extractsTheBinaryIntoTheEffectiveLocalRepository() throws Exception {
        Path project = createProject(temporaryDirectory.resolve("cache"));

        realRunner(project, localRepository).withArguments(goalCoordinate("config")).runNoError();
        RobustaPlatform platform =
            RobustaPlatform.detect(System.getProperty("os.name"), System.getProperty("os.arch"));
        Path extracted = localRepository
            .resolve(".cache/robusta")
            .resolve(System.getProperty("robusta.functionalTest.pluginVersion"))
            .resolve(platform.triple())
            .resolve(platform.extractedBinaryName());
        assertTrue(
            Files.isRegularFile(extracted),
            "a redirected -Dmaven.repo.local should carry the extracted binary with it; "
                + "expected "
                + extracted
        );
    }

    /** The goals read only sources, so a dependency that cannot be resolved does not stop them. */
    @Test
    void theLintAndCheckGoalsResolveNoProjectDependencies() throws Exception {
        Path project = createProject(temporaryDirectory.resolve("unresolvable"), """
            <dependencies>
              <dependency>
                <groupId>org.example</groupId>
                <artifactId>absent</artifactId>
                <version>1.0</version>
              </dependency>
            </dependencies>
            """);
        writeJavaSource(project, "src/main/java/example/Clean.java", """
            package example;

            final class Clean {}
            """);

        for (String goal : new String[] {"lint", "check"}) {
            realRunner(project, localRepository).withArguments(goalCoordinate(goal)).runNoError();
        }
    }

    @Test
    void theVersionGoalPrintsTheCliVersion() throws Exception {
        Path project = createProject(temporaryDirectory.resolve("version"));

        Result result = realRunner(project, localRepository)
            .withArguments(goalCoordinate("version"))
            .runNoError();
        assertTrue(result.output().contains("Version: " + cliVersion()), result.output());
    }

    @Test
    void theLintGoalListsTheRulesWithItsArguments() throws Exception {
        Path project = createProject(temporaryDirectory.resolve("rules"));

        Result result = realRunner(project, localRepository)
            .withArguments("-Drobusta.args=--rules --reporter default", goalCoordinate("lint"))
            .runNoError();
        assertTrue(result.output().contains("modifier-order"), result.output());
    }

    @Test
    void everyFixedGoalAppendsQuotedArgumentsInOrder() throws Exception {
        Path project = createProject(temporaryDirectory.resolve("fixed-args"));
        Path record = temporaryDirectory.resolve("arguments.txt");
        FakeRobusta.writeBehavior(temporaryDirectory, record, 0);
        List<String> extras =
            List.of("two words", "single quoted", "--option=value with spaces", "");
        for (RobustaFixedCommand command : RobustaFixedCommand.values()) {
            Files.deleteIfExists(record);
            runner(project, localRepository)
                .withArguments(
                    "-Drobusta.args=\"two words\" 'single quoted' --option=\"value with spaces\" \"\"",
                    goalCoordinate(command.mavenGoalName())
                )
                .runNoError();
            List<String> expected = new ArrayList<>(command.arguments());
            expected.addAll(extras);
            assertEquals(
                List.of(new Invocation(project.toRealPath(), expected)),
                readInvocations(record),
                command.mavenGoalName()
            );
        }
    }

    @Test
    void unmatchedQuoteInArgsFailsBeforeLaunchingRobusta() throws Exception {
        Path project = createProject(temporaryDirectory.resolve("invalid-args"));
        Path record = temporaryDirectory.resolve("arguments.txt");
        FakeRobusta.writeBehavior(temporaryDirectory, record, 0);

        Result result = runner(project, localRepository)
            .withArguments("-Drobusta.args=--config 'unterminated", goalCoordinate("lint-fix"))
            .runHasError();
        assertTrue(
            result.output().contains("Cannot parse robusta.args: unmatched ' quote"),
            result.output()
        );
        assertFalse(Files.exists(record));
    }

    @Test
    void theLintGoalRejectsTheFixOption() throws Exception {
        Path project = createProject(temporaryDirectory.resolve("fix-option"));
        Files.writeString(
            project.resolve("robusta.yaml"),
            "lint:\n  rules:\n    uppercase-long-suffix: deny\n",
            StandardCharsets.UTF_8
        );
        // A directory the operand after `--` names, where the option would write.
        writeJavaSource(project, "--fix/Example.java", "class Example{long value=1l;}\n");
        Path source = project.resolve("--fix/Example.java");
        String original = Files.readString(source, StandardCharsets.UTF_8);
        String message = "--fix cannot be used with robusta:lint. Run robusta:lint-fix";

        Result operand = realRunner(project, localRepository)
            .withArguments("-Drobusta.args=-- --fix", goalCoordinate("lint"))
            .runHasError();
        assertTrue(operand.output().contains("Robusta reported problems"), operand.output());
        assertEquals(original, Files.readString(source, StandardCharsets.UTF_8));

        Result property = realRunner(project, localRepository)
            .withArguments("-Drobusta.args=--fix", goalCoordinate("lint"))
            .runHasError();
        assertTrue(property.output().contains(message), property.output());
        assertEquals(original, Files.readString(source, StandardCharsets.UTF_8));

        writeProject(project, robustaBuild(argsConfiguration("--fix")));
        Result configuration = realRunner(project, localRepository)
            .withArguments(goalCoordinate("lint"))
            .runHasError();
        assertTrue(configuration.output().contains(message), configuration.output());
        assertEquals(original, Files.readString(source, StandardCharsets.UTF_8));
    }

    @Test
    void lintFixAppliesUnsafeFixesAndPrunesTheBaseline() throws Exception {
        Path project = createProject(temporaryDirectory.resolve("unsafe-fixes"));
        Files.writeString(
            project.resolve("robusta.yaml"),
            "lint:\n  rules:\n    unused-local-variable: deny\n    uppercase-long-suffix: deny\n"
        );
        Path source = project.resolve("Example.java");
        Files.writeString(
            source,
            "class Example { void f() { int unused = send(); } int send() { return 1; } }\n"
        );
        Path baseline = project.resolve("robusta-suppressions.json");
        Files.writeString(
            baseline,
            "{\"Example.java\":{\"uppercase-long-suffix\":{\"count\":1}}}\n"
        );

        realRunner(project, localRepository)
            .withArguments(
                "-Drobusta.args=--unsafe-fixes --prune-suppressions",
                goalCoordinate("lint-fix")
            )
            .runNoError();
        assertEquals(
            "class Example { void f() { send(); } int send() { return 1; } }\n",
            Files.readString(source)
        );
        assertEquals("{}", Files.readString(baseline).trim());
    }

    @Test
    void configGoalsForwardTheirOptionsToTheNativeCli() throws Exception {
        Path project = createProject(temporaryDirectory.resolve("config-args"));
        writeJavaSource(project, "source dir/Example.java", "class Example {}\n");

        Result config = realRunner(project, localRepository)
            .withArguments("-Drobusta.args=--files 'source dir'", goalCoordinate("config"))
            .runNoError();
        assertTrue(
            config.output().replace('\\', '/').contains("source dir/Example.java"),
            config.output()
        );

        Result init = realRunner(project, localRepository)
            .withArguments("-Drobusta.args=--help", goalCoordinate("init"))
            .runNoError();
        // Usage names the program by its file name, which is robusta.exe on Windows.
        String program =
            RobustaPlatform.detect(System.getProperty("os.name"), System.getProperty("os.arch"))
                .extractedBinaryName();
        assertTrue(init.output().contains("Usage: " + program + " init"), init.output());
        assertFalse(Files.exists(project.resolve("robusta.yaml")));
    }

    @Test
    void theLintGoalEnforcesTheBaselineItRecords() throws Exception {
        Path project = createProject(temporaryDirectory.resolve("baseline"));
        Files.writeString(
            project.resolve("robusta.yaml"),
            "lint:\n  rules:\n    uppercase-long-suffix: deny\n",
            StandardCharsets.UTF_8
        );
        writeJavaSource(project, "src/main/java/example/Legacy.java", """
            package example;

            final class Legacy {
                long value() {
                    return 1l;
                }
            }
            """);

        realRunner(project, localRepository).withArguments(goalCoordinate("lint")).runHasError();

        realRunner(project, localRepository)
            .withArguments("-Drobusta.args=--suppress-all", goalCoordinate("lint"))
            .runNoError();
        assertEquals(
            """
            {
              "src/main/java/example/Legacy.java": {
                "uppercase-long-suffix": {
                  "count": 1
                }
              }
            }
            """,
            Files.readString(project.resolve("robusta-suppressions.json"), StandardCharsets.UTF_8)
        );

        realRunner(project, localRepository).withArguments(goalCoordinate("lint")).runNoError();
    }
}
