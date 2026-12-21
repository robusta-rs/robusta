package rs.robusta.gradle;

import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.attribute.FileTime;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.Properties;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.Future;
import java.util.concurrent.TimeUnit;
import java.util.stream.Collectors;

import org.gradle.testkit.runner.BuildResult;
import org.gradle.testkit.runner.GradleRunner;
import org.junit.jupiter.api.Test;
import rs.robusta.plugin.common.RobustaPlatform;

import static org.junit.jupiter.api.Assertions.assertArrayEquals;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertTrue;
import static rs.robusta.gradle.FunctionalTestSupport.createPluginProject;
import static rs.robusta.gradle.FunctionalTestSupport.createProject;
import static rs.robusta.gradle.FunctionalTestSupport.kotlinString;
import static rs.robusta.gradle.FunctionalTestSupport.newTestKitDirectory;
import static rs.robusta.gradle.FunctionalTestSupport.pluginVersion;

// Each repository here holds only the running platform's jar, so a task needs no other.
class RobustaBinaryFunctionalTest {
    @TestKitTempDir Path temporaryDirectory;

    @Test
    void executesTheResolvedBinaryAndReusesOnlyAVerifiedExtraction() throws Exception {
        Path project = createPluginProject(temporaryDirectory, "binary");
        Path testKitDirectory = newTestKitDirectory("binary");
        Path initScript = fakeRepository(testKitDirectory, true);

        BuildResult first = runner(project, initScript, testKitDirectory, arguments(true)).build();
        assertTrue(first.getOutput().contains("fake robusta stdout"));
        assertTrue(first.getOutput().contains("Configuration cache entry stored"));

        Path extracted = extracted(testKitDirectory);
        assertTrue(Files.isRegularFile(extracted));
        FileTime sentinel = FileTime.fromMillis(1_700_000_000_000L);
        Files.setLastModifiedTime(extracted, sentinel);

        BuildResult second = runner(project, initScript, testKitDirectory, arguments(true)).build();
        assertTrue(second.getOutput().contains("fake robusta stdout"));
        assertTrue(second.getOutput().contains("Configuration cache entry reused"));
        assertEquals(sentinel, Files.getLastModifiedTime(extracted));

        byte[] verified = Files.readAllBytes(extracted);
        Files.writeString(extracted, "corrupted cache", StandardCharsets.UTF_8);
        BuildResult corruptedCache =
            runner(project, initScript, testKitDirectory, arguments(true)).build();
        assertTrue(corruptedCache.getOutput().contains("fake robusta stdout"));
        assertTrue(corruptedCache.getOutput().contains("Configuration cache entry reused"));
        assertArrayEquals(verified, Files.readAllBytes(extracted));
    }

    @Test
    void refusesABinaryThatFailsItsChecksumBeforeExecution() throws Exception {
        Path project = createPluginProject(temporaryDirectory, "corrupt");
        Path testKitDirectory = newTestKitDirectory("corrupt");
        Path initScript = fakeRepository(testKitDirectory, false);

        BuildResult failure =
            runner(project, initScript, testKitDirectory, arguments(false)).buildAndFail();

        assertTrue(failure.getOutput().contains("Robusta checksum mismatch"), failure.getOutput());
        assertTrue(failure.getOutput().contains("expected " + "0".repeat(64)));
        assertTrue(Files.notExists(extracted(testKitDirectory)));
    }

    @Test
    void failsNamingTheBinaryWhenOnlyThePluginRepositoriesHoldIt() throws Exception {
        Path testKitDirectory = newTestKitDirectory("missing");
        Path repository = BinaryRepository.createFake(testKitDirectory.resolve("repository"), true);
        Path project = createPluginProject(temporaryDirectory, "missing");
        Files.writeString(
            project.resolve("settings.gradle.kts"),
            """
            pluginManagement {
                repositories {
                    maven { url = uri("%s") }
                }
            }

            rootProject.name = "missing"
            """
                .formatted(kotlinString(repository)),
            StandardCharsets.UTF_8
        );

        BuildResult failure =
            pluginRunner(project, testKitDirectory, arguments(false)).buildAndFail();

        assertTrue(
            failure.getOutput().contains("rs.robusta:robusta-binary:" + pluginVersion()),
            failure.getOutput()
        );
        assertTrue(Files.notExists(extracted(testKitDirectory)));
    }

    @Test
    void resolvesFromTheSettingsRepositoriesWhenProjectRepositoriesAreRefused() throws Exception {
        Path testKitDirectory = newTestKitDirectory("settings");
        Path repository = BinaryRepository.createFake(testKitDirectory.resolve("repository"), true);
        Path project = createProject(temporaryDirectory, "settings", "");
        Files.createDirectories(project.resolve("app"));
        Files.writeString(
            project.resolve("settings.gradle.kts"),
            """
            plugins {
                id("rs.robusta")
            }

            dependencyResolutionManagement {
                repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
                repositories {
                    maven { url = uri("%s") }
                }
            }

            rootProject.name = "settings"
            include("app")
            """
                .formatted(kotlinString(repository)),
            StandardCharsets.UTF_8
        );

        BuildResult stored = pluginRunner(project, testKitDirectory, settingsArguments()).build();
        assertTrue(stored.getOutput().contains("fake robusta stdout"), stored.getOutput());
        assertTrue(stored.getOutput().contains("Configuration cache entry stored"));

        BuildResult reused = pluginRunner(project, testKitDirectory, settingsArguments()).build();
        assertTrue(reused.getOutput().contains("fake robusta stdout"), reused.getOutput());
        assertTrue(reused.getOutput().contains("Configuration cache entry reused"));
    }

    // TestKit's injected classpath would supply the plugin itself, so this build runs without it.
    @Test
    void resolvesFromTheProjectRepositoriesWhenBuildSrcSuppliesThePlugin() throws Exception {
        Path testKitDirectory = newTestKitDirectory("build-src");
        Path initScript = fakeRepository(testKitDirectory, true);
        Path project = createPluginProject(temporaryDirectory, "build-src");
        Files.createDirectories(project.resolve("buildSrc"));
        Files.writeString(
            project.resolve("buildSrc/build.gradle.kts"),
            """
            plugins {
                java
            }

            dependencies {
                implementation(files(%s))
            }
            """
                .formatted(pluginClasspath()),
            StandardCharsets.UTF_8
        );

        BuildResult result = GradleRunner.create()
            .withProjectDir(project.toFile())
            .withTestKitDir(testKitDirectory.toFile())
            .withArguments("--init-script", initScript.toString(), "robustaVersion")
            .build();

        assertTrue(result.getOutput().contains("fake robusta stdout"), result.getOutput());
    }

    @Test
    void concurrentBuildsShareOneAtomicExtraction() throws Exception {
        Path firstProject = createPluginProject(temporaryDirectory, "concurrent-a");
        Path secondProject = createPluginProject(temporaryDirectory, "concurrent-b");
        Path testKitDirectory = newTestKitDirectory("concurrent");
        Path initScript = fakeRepository(testKitDirectory, true);
        ExecutorService executor = Executors.newFixedThreadPool(2);
        try {
            Future<BuildResult> first = executor.submit(
                () -> runner(firstProject, initScript, testKitDirectory, arguments(false)).build()
            );
            Future<BuildResult> second = executor.submit(
                () -> runner(secondProject, initScript, testKitDirectory, arguments(false)).build()
            );

            assertTrue(first.get(2, TimeUnit.MINUTES).getOutput().contains("fake robusta stdout"));
            assertTrue(second.get(2, TimeUnit.MINUTES).getOutput().contains("fake robusta stdout"));
        } finally {
            executor.shutdownNow();
        }

        Path extracted = extracted(testKitDirectory);
        assertTrue(Files.isRegularFile(extracted));
        assertTrue(Files.size(extracted) > 0);
    }

    private static Path fakeRepository(Path testKitDirectory, boolean validChecksum)
            throws Exception {
        return BinaryRepository.initScript(
            testKitDirectory.resolve("binary"),
            BinaryRepository.createFake(
                testKitDirectory.resolve("binary/repository"),
                validChecksum
            )
        );
    }

    private static Path extracted(Path testKitDirectory) {
        RobustaPlatform platform = BinaryRepository.hostPlatform();
        return testKitDirectory
            .resolve("caches/robusta")
            .resolve(pluginVersion())
            .resolve(platform.triple())
            .resolve(platform.extractedBinaryName());
    }

    private static GradleRunner runner(
        Path project,
        Path initScript,
        Path testKitDirectory,
        String... arguments
    ) {
        return FunctionalTestSupport.runner(project, initScript, testKitDirectory, arguments);
    }

    /** Runs the plugin TestKit injects, with only the repositories the build declares. */
    private static GradleRunner pluginRunner(
        Path project,
        Path testKitDirectory,
        String... arguments
    ) {
        return GradleRunner.create()
            .withProjectDir(project.toFile())
            .withPluginClasspath()
            .withTestKitDir(testKitDirectory.toFile())
            .withArguments(arguments);
    }

    /** The plugin's classpath as TestKit injects it, as Kotlin string arguments. */
    private static String pluginClasspath() throws IOException {
        Properties metadata = new Properties();
        try (
            InputStream input = RobustaBinaryFunctionalTest.class.getResourceAsStream(
                "/plugin-under-test-metadata.properties"
            )
        ) {
            metadata.load(input);
        }
        return Arrays.stream(
                metadata.getProperty("implementation-classpath").split(File.pathSeparator)
            )
            .map(path -> "\"" + kotlinString(Path.of(path)) + "\"")
            .collect(Collectors.joining(", "));
    }

    private static String[] settingsArguments() {
        return new String[] {":app:robustaVersion", "--configuration-cache"};
    }

    private static String[] arguments(boolean configurationCache) {
        List<String> arguments = new ArrayList<>();
        arguments.add("robustaVersion");
        if (configurationCache) {
            arguments.add("--configuration-cache");
        }
        return arguments.toArray(String[]::new);
    }
}
