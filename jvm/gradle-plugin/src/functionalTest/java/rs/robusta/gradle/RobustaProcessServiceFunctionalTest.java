package rs.robusta.gradle;

import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;

import org.gradle.testkit.runner.BuildResult;
import org.gradle.testkit.runner.TaskOutcome;
import org.junit.jupiter.api.Test;
import org.junit.jupiter.api.Timeout;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertTrue;
import static rs.robusta.gradle.FunctionalTestSupport.PLUGIN_BUILD;
import static rs.robusta.gradle.FunctionalTestSupport.runner;
import static rs.robusta.plugin.common.FakeRobusta.assertSerialActivity;

@Timeout(120)
class RobustaProcessServiceFunctionalTest {
    @TestKitTempDir Path temporaryDirectory;

    @Test
    void serializesNativeProcessesAndReusesTheConfigurationCache() throws Exception {
        Path project = project();
        String[] arguments = {
            ":alpha:robustaFormatFix",
            ":beta:robustaVersion",
            "--parallel",
            "--max-workers=3",
            "--configuration-cache",
        };

        BuildResult stored = runner(project, arguments).build();
        assertTrue(stored.getOutput().contains("Configuration cache entry stored"));
        assertSerialActivity(project.resolve("activity"), 2);
        Files.delete(project.resolve("activity/events"));

        BuildResult reused = runner(project, arguments).build();
        assertTrue(reused.getOutput().contains("Configuration cache entry reused"));
        assertEquals(TaskOutcome.SUCCESS, reused.task(":alpha:robustaFormatFix").getOutcome());
        assertEquals(TaskOutcome.SUCCESS, reused.task(":beta:robustaVersion").getOutcome());
        assertSerialActivity(project.resolve("activity"), 2);
    }

    @Test
    void releasesCapacityAfterNativeFailure() throws Exception {
        Path project = project();
        Files.writeString(
            project.resolve("alpha/build.gradle"),
            """
            tasks.named("robustaFormatFix") { arguments.add("--exit=1") }
            """,
            java.nio.file.StandardOpenOption.APPEND
        );
        Files.writeString(
            project.resolve("beta/build.gradle"),
            """
            tasks.named("robustaVersion") { mustRunAfter(":alpha:robustaFormatFix") }
            """,
            java.nio.file.StandardOpenOption.APPEND
        );
        String[] arguments = {
            ":alpha:robustaFormatFix",
            ":beta:robustaVersion",
            "--parallel",
            "--max-workers=3",
            "--continue",
            "--configuration-cache",
        };

        BuildResult failed = runner(project, arguments).buildAndFail();
        assertEquals(TaskOutcome.FAILED, failed.task(":alpha:robustaFormatFix").getOutcome());
        assertEquals(TaskOutcome.SUCCESS, failed.task(":beta:robustaVersion").getOutcome());
        assertSerialActivity(project.resolve("activity"), 2);
        Files.delete(project.resolve("activity/events"));

        BuildResult reused = runner(project, arguments).buildAndFail();
        assertTrue(reused.getOutput().contains("Configuration cache entry reused"));
        assertEquals(TaskOutcome.SUCCESS, reused.task(":beta:robustaVersion").getOutcome());
        assertSerialActivity(project.resolve("activity"), 2);
    }

    @Test
    void unrelatedGradleWorkCanRunWhileANativeProcessWaits() throws Exception {
        Path project = project();
        Files.writeString(
            project.resolve("alpha/build.gradle"),
            """
            tasks.named("robustaFormatFix") { arguments.add("--await-release") }
            """,
            java.nio.file.StandardOpenOption.APPEND
        );
        Files.writeString(project.resolve("other/build.gradle"), """
            abstract class ReleaseNative extends DefaultTask {
                @Internal abstract DirectoryProperty getActivityDirectory()

                @TaskAction void release() {
                    def directory = activityDirectory.get().asFile.toPath()
                    def deadline = System.nanoTime() + java.util.concurrent.TimeUnit.SECONDS.toNanos(20)
                    while (!java.nio.file.Files.exists(directory.resolve("waiting"))) {
                        if (System.nanoTime() > deadline) {
                            throw new GradleException("Native process did not start")
                        }
                        Thread.sleep(10)
                    }
                    def active = java.nio.file.Files.readString(directory.resolve("active"))
                    java.nio.file.Files.writeString(directory.resolve("release"), active)
                }
            }
            tasks.register("releaseNative", ReleaseNative) {
                activityDirectory.set(rootProject.layout.projectDirectory.dir("activity"))
            }
            """);
        String[] arguments = {
            ":alpha:robustaFormatFix",
            ":beta:robustaConfig",
            ":other:releaseNative",
            "--parallel",
            "--max-workers=3",
            "--configuration-cache",
        };

        runner(project, arguments).build();
        assertEquals("1", Files.readString(project.resolve("activity/release")));
        assertSerialActivity(project.resolve("activity"), 2);
        for (String name : List.of("events", "waiting", "release")) {
            Files.delete(project.resolve("activity/" + name));
        }

        BuildResult reused = runner(project, arguments).build();
        assertTrue(reused.getOutput().contains("Configuration cache entry reused"));
        assertEquals("1", Files.readString(project.resolve("activity/release")));
        assertSerialActivity(project.resolve("activity"), 2);
    }

    private Path project() throws Exception {
        Path project = Files.createDirectories(temporaryDirectory.resolve("project"));
        Files.writeString(project.resolve("settings.gradle.kts"), """
            rootProject.name = "process-service"
            include("alpha", "beta", "other")
            """);
        Files.writeString(project.resolve("build.gradle.kts"), PLUGIN_BUILD);
        Files.createDirectory(project.resolve("activity"));
        for (String name : List.of("alpha", "beta", "other")) {
            Path child = Files.createDirectory(project.resolve(name));
            Files.writeString(child.resolve("build.gradle"), """
                plugins { id 'rs.robusta' }
                tasks.withType(rs.robusta.gradle.AbstractRobustaTask).configureEach {
                    arguments.add("--activity=" + rootProject.file("activity").absolutePath)
                }
                """);
        }
        return project;
    }
}
