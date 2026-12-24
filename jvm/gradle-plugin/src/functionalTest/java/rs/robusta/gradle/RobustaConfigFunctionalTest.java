package rs.robusta.gradle;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;

import org.gradle.testkit.runner.BuildResult;
import org.gradle.testkit.runner.TaskOutcome;
import org.junit.jupiter.api.Test;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertTrue;
import static rs.robusta.gradle.FunctionalTestSupport.PLUGIN_BUILD;
import static rs.robusta.gradle.FunctionalTestSupport.createProject;
import static rs.robusta.gradle.FunctionalTestSupport.occurrences;
import static rs.robusta.gradle.FunctionalTestSupport.realRunner;

class RobustaConfigFunctionalTest {
    private static final String CONFIGURATION_CACHE = "--configuration-cache";

    @TestKitTempDir Path temporaryDirectory;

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

        BuildResult app = realRunner(project, ":app:robustaConfig").build();
        assertNull(app.task(":robustaConfig"));
        assertEquals(TaskOutcome.SUCCESS, app.task(":app:robustaConfig").getOutcome());
        assertTrue(app.getOutput().contains("line-width: 88"));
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

        BuildResult refusal =
            realRunner(project, ":robustaInit", CONFIGURATION_CACHE).buildAndFail();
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
