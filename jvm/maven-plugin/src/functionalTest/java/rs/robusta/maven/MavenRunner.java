package rs.robusta.maven;

import java.io.IOException;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.StringJoiner;

import static org.junit.jupiter.api.Assertions.assertEquals;

/** One run of a project's Maven Wrapper, set up like a {@code GradleRunner} of Gradle's TestKit. */
final class MavenRunner {
    private final Path project;
    private final Path localRepository;
    private final Map<String, String> environment = new HashMap<>();
    private Path wrapperProject;
    private String input;
    private List<String> arguments = List.of();

    MavenRunner(Path project, Path localRepository) {
        this.project = project;
        this.localRepository = localRepository;
        this.wrapperProject = project;
    }

    /** Uses the wrapper of {@code wrapperProject}, for a project that has none. */
    MavenRunner withWrapperProject(Path wrapperProject) {
        this.wrapperProject = wrapperProject;
        return this;
    }

    /** Sends {@code input} to standard input, and keeps standard error apart from the output. */
    MavenRunner withInput(String input) {
        this.input = input;
        return this;
    }

    MavenRunner withArguments(String... arguments) {
        this.arguments = List.of(arguments);
        return this;
    }

    MavenRunner withEnvironment(String name, String value) {
        environment.put(name, value);
        return this;
    }

    /** Runs Maven, which must succeed. */
    Result runNoError() throws IOException, InterruptedException {
        return run(0);
    }

    /** Runs Maven, which must report a failed build. */
    Result runHasError() throws IOException, InterruptedException {
        return run(1);
    }

    /** A finished run; {@code output} also holds standard error unless the run had an input. */
    record Result(String output, String errors) {}

    private Result run(int expectedExitCode) throws IOException, InterruptedException {
        ProcessBuilder builder = new ProcessBuilder(command())
            .directory(project.toRealPath().toFile())
            .redirectErrorStream(input == null);
        builder.environment().put("MAVEN_BASEDIR", wrapperProject.toAbsolutePath().toString());
        builder.environment().putAll(environment);
        Path errors = input == null ? null : Files.createTempFile("maven", ".err");
        try {
            if (errors != null) {
                builder.redirectError(errors.toFile());
            }
            Process process = builder.start();
            try (OutputStream stdin = process.getOutputStream()) {
                if (input != null) {
                    stdin.write(input.getBytes(StandardCharsets.UTF_8));
                }
            }
            String output =
                new String(process.getInputStream().readAllBytes(), StandardCharsets.UTF_8);
            int exitCode = process.waitFor();
            Result result = new Result(output, errors == null ? "" : Files.readString(errors));
            assertEquals(
                expectedExitCode,
                exitCode,
                () -> "mvnw " + arguments + "\n" + result.output() + result.errors()
            );
            return result;
        } finally {
            if (errors != null) {
                Files.delete(errors);
            }
        }
    }

    private List<String> command() {
        List<String> command = new ArrayList<>();
        command.add(
            wrapperProject
                .resolve(isWindows() ? "mvnw.cmd" : "mvnw")
                .toAbsolutePath()
                .toString()
        );
        command.add("-e");
        command.add("-B");
        command.add("-Dmaven.repo.local=" + localRepository.toAbsolutePath());
        command.addAll(arguments);
        return isWindows() ? windowsShellCommand(command) : command;
    }

    /**
     * Quotes each argument as {@code java.exe} splits it, since {@link ProcessBuilder} does not
     * escape quotes for {@code cmd}. {@code /s} strips only the outer ones.
     */
    private static List<String> windowsShellCommand(List<String> command) {
        StringJoiner line = new StringJoiner(" ", "\"", "\"");
        for (String argument : command) {
            line.add(windowsArgument(argument));
        }
        return List.of("cmd", "/s", "/c", line.toString());
    }

    private static String windowsArgument(String argument) {
        StringBuilder quoted = new StringBuilder("\"");
        int backslashes = 0;
        for (int index = 0; index < argument.length(); index++) {
            char character = argument.charAt(index);
            if (character == '\\') {
                backslashes++;
                continue;
            }
            // Backslashes are literal unless a quote follows them.
            quoted
                .append("\\".repeat(character == '"' ? 2 * backslashes + 1 : backslashes))
                .append(character);
            backslashes = 0;
        }
        return quoted
            .append("\\".repeat(2 * backslashes))
            .append('"')
            .toString();
    }

    private static boolean isWindows() {
        return FunctionalTestSupport.hostPlatform().isWindows();
    }
}
