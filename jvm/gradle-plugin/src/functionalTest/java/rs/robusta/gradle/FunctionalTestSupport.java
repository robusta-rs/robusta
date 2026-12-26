package rs.robusta.gradle;

import java.io.IOException;
import java.io.UncheckedIOException;
import java.net.URISyntaxException;
import java.net.URL;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.Map;
import java.util.concurrent.TimeUnit;
import java.util.function.Function;
import java.util.stream.Collectors;
import java.util.stream.Stream;

import org.gradle.testkit.runner.GradleRunner;
import org.junit.jupiter.api.Assumptions;
import rs.robusta.plugin.common.FakeRobusta;
import rs.robusta.plugin.common.FakeRobusta.Invocation;
import rs.robusta.plugin.common.RobustaBinary;
import rs.robusta.plugin.common.RobustaPlatform;
import rs.robusta.plugin.common.RobustaPluginException;

import static org.junit.jupiter.api.Assertions.assertEquals;

final class FunctionalTestSupport {
    private static final String FAKE_EXECUTABLE_PROPERTY = "robusta.fake.executable";
    private static final String PLUGIN_VERSION_PROPERTY = "robusta.functionalTest.pluginVersion";
    private static final String BINARY_REPOSITORY_PROPERTY = "robusta.functionalTest.repository";
    private static final String REAL_BINARY_PROPERTY = "robusta.real.binary";
    private static final String TEST_KIT_ROOT_PROPERTY = "robusta.testkit.root";
    static final String PLUGIN_BUILD = "plugins { id(\"rs.robusta\") }\n";

    static {
        Runtime.getRuntime().addShutdownHook(new Thread(FunctionalTestSupport::awaitDaemons));
    }

    private FunctionalTestSupport() {}

    static Path createPluginProject(Path parent, String name) throws IOException {
        return createProject(parent, name, PLUGIN_BUILD);
    }

    static Path createProject(Path parent, String name, String buildScript) throws IOException {
        Path project = Files.createDirectories(parent.resolve(name));
        Files.writeString(
            project.resolve("settings.gradle.kts"),
            "rootProject.name = \"fixture\"\n",
            StandardCharsets.UTF_8
        );
        Files.writeString(project.resolve("build.gradle.kts"), buildScript, StandardCharsets.UTF_8);
        return project;
    }

    static void copyFixture(Class<?> resourceOwner, String fixture, Path project)
            throws IOException {
        URL resource = resourceOwner.getResource("/fixtures/" + fixture);
        if (resource == null) {
            throw new IOException("Missing functional-test fixture " + fixture);
        }

        Path source;
        try {
            source = Path.of(resource.toURI());
        } catch (URISyntaxException error) {
            throw new IOException("Invalid fixture URI for " + fixture, error);
        }

        try (Stream<Path> paths = Files.walk(source)) {
            for (Path path : paths.toList()) {
                Path destination = project.resolve(source.relativize(path));
                if (Files.isDirectory(path)) {
                    Files.createDirectories(destination);
                } else {
                    Files.copy(path, destination);
                }
            }
        }
    }

    /** Runs the plugin with the native fake as its binary. */
    static GradleRunner runner(Path project, String... arguments) {
        return runner(
            project,
            FakeRepository.INIT_SCRIPT,
            SharedTestKitDirectories.FAKE,
            arguments
        );
    }

    /**
     * Runs the plugin with the real CLI the build published. Both binaries extract to the same
     * cache path, so each keeps its own TestKit directory.
     */
    static GradleRunner realRunner(Path project, String... arguments) {
        assumeRealBinary();
        return runner(
            project,
            RealRepository.INIT_SCRIPT,
            SharedTestKitDirectories.REAL,
            arguments
        );
    }

    /**
     * Runs the plugin with the binary jar from the repository that {@code initScript} adds to the
     * project repositories.
     */
    static GradleRunner runner(
        Path project,
        Path initScript,
        Path testKitDirectory,
        String... arguments
    ) {
        List<String> allArguments = mutableArguments(arguments);
        allArguments.add("--init-script");
        allArguments.add(initScript.toString());
        return runner(project, allArguments)
            .withPluginClasspath()
            .withTestKitDir(testKitDirectory.toFile());
    }

    /**
     * Extracts the real CLI the build published, for tests that also run it directly, to where
     * {@link #realRunner} has the plugin extract it.
     */
    private static Path realExecutable() {
        assumeRealBinary();
        RobustaPlatform platform = BinaryRepository.hostPlatform();
        Path module = Path.of(System.getProperty(BINARY_REPOSITORY_PROPERTY))
            .resolve(RobustaBinary.GROUP.replace('.', '/'))
            .resolve(RobustaBinary.ARTIFACT)
            .resolve(pluginVersion());
        try (Stream<Path> files = Files.list(module)) {
            Path jar = files
                .filter(
                    file -> file.getFileName()
                        .toString()
                        .endsWith("-" + platform.triple() + ".jar")
                )
                .findFirst()
                .orElseThrow(
                    () -> new IllegalStateException("No published binary jar in " + module)
                );
            return RobustaBinary.obtain(
                jar,
                platform,
                SharedTestKitDirectories.REAL.resolve("caches/robusta"),
                pluginVersion()
            );
        } catch (IOException error) {
            throw new UncheckedIOException(error);
        } catch (RobustaPluginException failure) {
            throw new IllegalStateException(failure.getMessage(), failure);
        }
    }

    /** Returns the native fake the suite's Gradle task names. */
    static Path fakeExecutable() {
        return Path.of(requiredProperty(FAKE_EXECUTABLE_PROPERTY));
    }

    /** Returns the version of the plugin under test, which its binary jar shares. */
    static String pluginVersion() {
        return requiredProperty(PLUGIN_VERSION_PROPERTY);
    }

    private static String requiredProperty(String name) {
        String value = System.getProperty(name);
        if (value == null) {
            throw new IllegalStateException(
                "Run the suite through its Gradle task, which sets " + name
            );
        }
        return value;
    }

    /** Creates an empty Gradle home, which the build deletes once the test process has exited. */
    static Path newTestKitDirectory(String name) throws IOException {
        String configuredRoot = System.getProperty(TEST_KIT_ROOT_PROPERTY);
        Path root = configuredRoot == null
            ? Path.of(System.getProperty("java.io.tmpdir"))
            : Path.of(configuredRoot);
        Files.createDirectories(root);
        return Files.createTempDirectory(root, "robusta-" + name + "-");
    }

    /**
     * Keeps the test process alive until its daemons, which TestKit's own shutdown hook stops, have
     * exited, since a daemon writes to its Gradle home until then.
     */
    private static void awaitDaemons() {
        ProcessHandle.current()
            .children()
            .filter(FunctionalTestSupport::isJava)
            .map(ProcessHandle::onExit)
            .toList()
            .forEach(exit -> exit.orTimeout(30, TimeUnit.SECONDS).join());
    }

    /** On Windows, the console host is also a child and exits only after the test process. */
    private static boolean isJava(ProcessHandle process) {
        return process
            .info()
            .command()
            .map(command -> Path.of(command).getFileName().toString().startsWith("java"))
            .orElse(false);
    }

    static void assumeRealBinary() {
        Assumptions.assumeTrue(
            Boolean.getBoolean(REAL_BINARY_PROPERTY),
            "Pass -ProbustaDebugExecutable or -ProbustaBinariesDirectory to run the real CLI"
        );
    }

    /** Runs the real CLI itself in {@code project}, which must succeed. */
    static void runCli(Path project, String... arguments) throws IOException, InterruptedException {
        List<String> command = mutableArguments(arguments);
        command.add(0, realExecutable().toString());
        Process process = new ProcessBuilder(command)
            .directory(project.toFile())
            .redirectErrorStream(true)
            .start();
        String output = new String(process.getInputStream().readAllBytes(), StandardCharsets.UTF_8);
        assertEquals(0, process.waitFor(), output);
    }

    /** Makes every fake run in {@code project} succeed and append to the returned record. */
    static Path recordRuns(Path project) throws IOException {
        Path record = project.resolve("invocations.txt");
        FakeRobusta.writeBehavior(project, record, 0);
        return record;
    }

    static List<List<String>> recordedArguments(Path record) throws IOException {
        return FakeRobusta.readInvocations(record).stream().map(Invocation::arguments).toList();
    }

    /** Gradle may run independent tasks in either order, so compare their runs by count. */
    static Map<List<String>, Long> argumentCounts(List<List<String>> arguments) {
        return arguments.stream()
            .collect(Collectors.groupingBy(Function.identity(), Collectors.counting()));
    }

    static int occurrences(String value, String needle) {
        return (value.length() - value.replace(needle, "").length()) / needle.length();
    }

    static String kotlinString(Path value) {
        return value.toString().replace("\\", "\\\\").replace("\"", "\\\"");
    }

    private static GradleRunner runner(Path project, List<String> arguments) {
        return GradleRunner.create().withProjectDir(project.toFile()).withArguments(arguments);
    }

    private static List<String> mutableArguments(String... arguments) {
        return new ArrayList<>(Arrays.asList(arguments));
    }

    private static final class FakeRepository {
        private static final Path INIT_SCRIPT = create();

        private FakeRepository() {}

        private static Path create() {
            Path directory = SharedTestKitDirectories.FAKE.resolve("binary");
            try {
                return BinaryRepository.initScript(
                    directory,
                    BinaryRepository.createFake(directory.resolve("repository"), true)
                );
            } catch (IOException error) {
                throw new UncheckedIOException(
                    "Failed to create the fake binary repository",
                    error
                );
            }
        }
    }

    private static final class RealRepository {
        private static final Path INIT_SCRIPT = create();

        private RealRepository() {}

        private static Path create() {
            try {
                return BinaryRepository.initScript(
                    SharedTestKitDirectories.REAL.resolve("binary"),
                    Path.of(requiredProperty(BINARY_REPOSITORY_PROPERTY))
                );
            } catch (IOException error) {
                throw new UncheckedIOException(
                    "Failed to write the binary repository init script",
                    error
                );
            }
        }
    }

    private static final class SharedTestKitDirectories {
        private static final Path FAKE = create("shared");
        private static final Path REAL = create("real");

        private SharedTestKitDirectories() {}

        private static Path create(String name) {
            try {
                return newTestKitDirectory(name);
            } catch (IOException error) {
                throw new UncheckedIOException(
                    "Failed to create the shared TestKit directory",
                    error
                );
            }
        }
    }
}
