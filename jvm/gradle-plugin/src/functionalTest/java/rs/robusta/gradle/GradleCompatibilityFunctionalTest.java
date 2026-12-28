package rs.robusta.gradle;

import java.io.File;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardOpenOption;
import java.util.Arrays;
import java.util.List;
import java.util.Map;
import java.util.stream.Stream;

import org.gradle.testkit.runner.BuildResult;
import org.gradle.testkit.runner.GradleRunner;
import org.gradle.util.GradleVersion;
import org.junit.jupiter.params.ParameterizedTest;
import org.junit.jupiter.params.provider.MethodSource;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertTrue;
import static rs.robusta.gradle.FunctionalTestSupport.argumentCounts;
import static rs.robusta.gradle.FunctionalTestSupport.createPluginProject;
import static rs.robusta.gradle.FunctionalTestSupport.createProject;
import static rs.robusta.gradle.FunctionalTestSupport.kotlinString;
import static rs.robusta.gradle.FunctionalTestSupport.recordRuns;
import static rs.robusta.gradle.FunctionalTestSupport.recordedArguments;
import static rs.robusta.plugin.common.FakeRobusta.assertSerialActivity;

class GradleCompatibilityFunctionalTest {
    private static final String VERSIONS_PROPERTY = "robusta.test.gradleVersions";

    @TestKitTempDir Path temporaryDirectory;

    @ParameterizedTest(name = "Gradle {0}")
    @MethodSource("gradleVersions")
    void runsATaskThatReadsSourcesAndOneThatDoesNot(String gradleVersion) throws Exception {
        Path project = createPluginProject(temporaryDirectory, "gradle-" + gradleVersion);
        Path record = recordRuns(project);

        String[] arguments = {"robustaFormatFix", "robustaVersion", "--configuration-cache"};
        BuildResult stored = runner(project, gradleVersion, arguments).build();
        BuildResult reused = runner(project, gradleVersion, arguments).build();

        assertTrue(stored.getOutput().contains("Configuration cache entry stored"));
        assertTrue(reused.getOutput().contains("Configuration cache entry reused"));
        assertEquals(
            Map.of(List.of("format", "--fix"), 2L, List.of("--version"), 2L),
            argumentCounts(recordedArguments(record))
        );
    }

    /** Gradle loads a copy of the plugin for each project whose plugin class path differs. */
    @ParameterizedTest(name = "Gradle {0}")
    @MethodSource("gradleVersions")
    void copiesOfThePluginRunOneTaskAtATime(String gradleVersion) throws Exception {
        Path project = createProject(temporaryDirectory, "copies-" + gradleVersion, "");
        Files.writeString(
            project.resolve("settings.gradle.kts"),
            "include(\"app\", \"lib\")\n",
            StandardOpenOption.APPEND
        );
        File pluginJar = GradleRunner.create().withPluginClasspath().getPluginClasspath().get(0);
        for (String name : List.of("app", "lib")) {
            Path child = Files.createDirectories(project.resolve(name));
            Files.createDirectory(child.resolve("other-plugin"));
            Files.writeString(child.resolve("other-plugin/name.txt"), name);
            Files.writeString(
                child.resolve("build.gradle.kts"),
                """
                buildscript { dependencies { classpath(files("%s", "other-plugin")) } }
                apply(plugin = "rs.robusta")
                """
                    .formatted(kotlinString(pluginJar.toPath()))
            );
        }
        Path activity = Files.createDirectory(project.resolve("activity"));

        String[] arguments = {
            "robustaFormatFix",
            "--args='--activity=" + activity + "'",
            "--parallel",
            "--max-workers=3",
            "--configuration-cache",
        };
        for (String cache : List.of("stored", "reused")) {
            BuildResult result =
                runner(project, gradleVersion, arguments).withPluginClasspath(List.of()).build();

            assertTrue(result.getOutput().contains("Configuration cache entry " + cache));
            assertSerialActivity(activity, 2);
            Files.delete(activity.resolve("events"));
        }
    }

    private static GradleRunner runner(Path project, String gradleVersion, String... arguments) {
        return FunctionalTestSupport.runner(project, arguments).withGradleVersion(gradleVersion);
    }

    private static Stream<String> gradleVersions() {
        String current = GradleVersion.current().getVersion();
        return Arrays.stream(System.getProperty(VERSIONS_PROPERTY, current).split(","))
            .map(String::trim)
            .filter(version -> !version.isEmpty())
            .distinct();
    }
}
