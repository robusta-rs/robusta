package rs.robusta.gradle;

import java.nio.file.Path;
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
import static rs.robusta.gradle.FunctionalTestSupport.recordRuns;
import static rs.robusta.gradle.FunctionalTestSupport.recordedArguments;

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
