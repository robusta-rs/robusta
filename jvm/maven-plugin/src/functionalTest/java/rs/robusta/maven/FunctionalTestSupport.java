package rs.robusta.maven;

import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.URL;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.StringJoiner;
import java.util.jar.JarEntry;
import java.util.jar.JarOutputStream;
import java.util.jar.Manifest;
import javax.xml.parsers.DocumentBuilderFactory;
import javax.xml.parsers.ParserConfigurationException;
import javax.xml.xpath.XPathExpressionException;
import javax.xml.xpath.XPathFactory;

import org.junit.jupiter.api.Assumptions;
import org.w3c.dom.Document;
import org.xml.sax.SAXException;
import rs.robusta.plugin.common.FakeRobusta;
import rs.robusta.plugin.common.RobustaPlatform;
import rs.robusta.plugin.common.RobustaPluginException;

final class FunctionalTestSupport {
    private static final String REAL_BUNDLED_PROPERTY = "robusta.real.bundled";

    private FunctionalTestSupport() {}

    static String pluginVersion() {
        return System.getProperty("robusta.functionalTest.pluginVersion");
    }

    static String cliVersion() {
        return System.getProperty("robusta.functionalTest.cliVersion");
    }

    static String pluginRepositoryUrl() {
        Path repository = Path.of(System.getProperty("robusta.functionalTest.repository"));
        return repository.toUri().toString();
    }

    /**
     * The plugin's file with this extension in the functional-test repository.
     */
    static Path publishedPlugin(String extension) throws IOException {
        return published("robusta-maven-plugin", "." + extension);
    }

    /**
     * An artifact's file with this suffix in the functional-test repository. A snapshot is
     * published under its timestamp and build number, which the version's metadata records.
     */
    private static Path published(String artifactId, String suffix) throws IOException {
        String version = pluginVersion();
        Path directory = Path.of(System.getProperty("robusta.functionalTest.repository"))
            .resolve("rs/robusta")
            .resolve(artifactId)
            .resolve(version);
        String fileVersion = version;
        if (version.endsWith("-SNAPSHOT")) {
            Document metadata = readXml(directory.resolve("maven-metadata.xml"));
            String timestamp = xpath(metadata, "/metadata/versioning/snapshot/timestamp");
            String buildNumber = xpath(metadata, "/metadata/versioning/snapshot/buildNumber");
            fileVersion = version.replace("SNAPSHOT", timestamp + "-" + buildNumber);
        }
        return directory.resolve(artifactId + "-" + fileVersion + suffix);
    }

    private static Document readXml(Path path) throws IOException {
        try {
            DocumentBuilderFactory factory = DocumentBuilderFactory.newInstance();
            factory.setFeature("http://apache.org/xml/features/disallow-doctype-decl", true);
            return factory.newDocumentBuilder().parse(path.toFile());
        } catch (ParserConfigurationException | SAXException error) {
            throw new IOException("Cannot read " + path, error);
        }
    }

    private static String xpath(Document document, String expression) throws IOException {
        try {
            return XPathFactory.newInstance().newXPath().evaluate(expression, document);
        } catch (XPathExpressionException error) {
            throw new IOException("Cannot evaluate " + expression, error);
        }
    }

    /** Creates a consumer Maven project with a copy of this module's Maven Wrapper. */
    static Path createProject(Path parent, String name, String pomXml) throws IOException {
        Path project = Files.createDirectories(parent.resolve(name));
        Files.writeString(project.resolve("pom.xml"), pomXml, StandardCharsets.UTF_8);
        copyWrapper(project);
        return project;
    }

    static String minimalPom(String artifactId) {
        return """
                <?xml version="1.0" encoding="UTF-8"?>
                <project xmlns="http://maven.apache.org/POM/4.0.0">
                  <modelVersion>4.0.0</modelVersion>
                  <groupId>rs.robusta.functionaltest</groupId>
                  <artifactId>%s</artifactId>
                  <version>1.0.0</version>
                  <packaging>jar</packaging>
                  <properties>
                    <maven.compiler.source>17</maven.compiler.source>
                    <maven.compiler.target>17</maven.compiler.target>
                    <project.build.sourceEncoding>UTF-8</project.build.sourceEncoding>
                  </properties>
                  <pluginRepositories>
                    <pluginRepository>
                      <id>robusta-functional-test</id>
                      <url>%s</url>
                    </pluginRepository>
                  </pluginRepositories>
                </project>
                """
            .formatted(artifactId, pluginRepositoryUrl());
    }

    static void writeJavaSource(Path project, String relativePath, String content)
            throws IOException {
        Path file = project.resolve(relativePath);
        Files.createDirectories(file.getParent());
        Files.writeString(file, content, StandardCharsets.UTF_8);
    }

    /** A finished run; {@code output} also holds standard error unless {@code errors} does. */
    record Result(int exitCode, String output, String errors) {}

    static String goalCoordinate(String goal) {
        return "rs.robusta:robusta-maven-plugin:" + pluginVersion() + ":" + goal;
    }

    /**
     * Runs the project's Maven Wrapper with the given arguments, e.g. {@code goalCoordinate("format")},
     * against the published plugin and the real CLI published beside it.
     */
    static Result runMaven(Path project, Path localRepository, String... arguments)
            throws IOException, InterruptedException {
        return runMaven(project, localRepository, project, arguments);
    }

    static Result runMaven(
        Path project,
        Path localRepository,
        Path wrapperProject,
        String... arguments
    ) throws IOException, InterruptedException {
        assumeRealBinary();
        return run(project, localRepository, wrapperProject, null, arguments);
    }

    /**
     * Runs the project's Maven Wrapper like {@link #runMaven(Path, Path, Path, String...)}, with
     * {@code input} as standard input and standard error kept apart from the output.
     */
    static Result pipeMaven(
        Path project,
        Path localRepository,
        Path wrapperProject,
        String input,
        String... arguments
    ) throws IOException, InterruptedException {
        assumeRealBinary();
        return run(project, localRepository, wrapperProject, input, arguments);
    }

    private static void assumeRealBinary() {
        Assumptions.assumeTrue(
            Boolean.getBoolean(REAL_BUNDLED_PROPERTY),
            "Pass -Drobusta.real.bundled=true with a published binary to run acceptance checks"
        );
    }

    /**
     * Runs the project's Maven Wrapper with the native fake as the plugin's binary. The fake
     * replaces the published binary jar in {@code localRepository}, so real runs need another.
     */
    static Result runFakeMaven(Path project, Path localRepository, String... arguments)
            throws IOException, InterruptedException {
        return runFakeMaven(project, localRepository, project, arguments);
    }

    static Result runFakeMaven(
        Path project,
        Path localRepository,
        Path wrapperProject,
        String... arguments
    ) throws IOException, InterruptedException {
        installFakeBinary(localRepository);
        return run(project, localRepository, wrapperProject, null, arguments);
    }

    /** Runs the project's Maven Wrapper with no binary installed in {@code localRepository}. */
    static Result runWithoutBinary(Path project, Path localRepository, String... arguments)
            throws IOException, InterruptedException {
        return run(project, localRepository, project, null, arguments);
    }

    // Maven resolves a local artifact with no recorded origin as installed, ahead of the published jar.
    // A snapshot resolves to its published timestamp, so the fake takes the published file name.
    private static void installFakeBinary(Path localRepository) throws IOException {
        RobustaPlatform platform;
        try {
            platform = RobustaPlatform.detect(
                System.getProperty("os.name"),
                System.getProperty("os.arch")
            );
        } catch (RobustaPluginException failure) {
            throw new IllegalStateException("Unsupported test host", failure);
        }
        Path directory = Files.createDirectories(
            localRepository.resolve("rs/robusta/robusta-binary").resolve(pluginVersion())
        );
        Path jar = directory.resolve(
            published("robusta-binary", "-" + platform.triple() + ".jar").getFileName()
        );
        byte[] binary = Files.readAllBytes(Path.of(System.getProperty("robusta.fake.executable")));
        FakeRobusta.writeBinaryJar(jar, platform, binary, FakeRobusta.sha256(binary));
    }

    /**
     * Installs an empty artifact and returns the plugin {@code <dependencies>} that declare it.
     * Maven loads a plugin in a separate class realm for each distinct set of plugin dependencies.
     */
    static String separateRealmDependencies(Path localRepository) throws IOException {
        installArtifact(localRepository, "realm-marker", "jar", Map.of());
        return """
                <dependencies><dependency><groupId>rs.robusta.functionaltest</groupId>
                <artifactId>realm-marker</artifactId><version>1.0.0</version></dependency></dependencies>
                """;
    }

    /**
     * Installs a plugin whose goal runs {@link NativeReleaseMojo} on {@code activity}, and returns
     * the {@code <plugin>} that binds it to {@code validate}. It stands in for a third-party plugin
     * without reaching a remote repository.
     */
    static String nativeReleasePlugin(Path localRepository, Path activity) throws IOException {
        String mojo = NativeReleaseMojo.class.getName().replace('.', '/') + ".class";
        byte[] mojoClass;
        try (InputStream input = resourceStream(mojo)) {
            mojoClass = input.readAllBytes();
        }
        String descriptor = """
                <plugin><groupId>rs.robusta.functionaltest</groupId>
                <artifactId>native-release-maven-plugin</artifactId><version>1.0.0</version>
                <goalPrefix>native-release</goalPrefix><mojos><mojo><goal>release</goal>
                <description>Releases a waiting native fake.</description><implementation>%s</implementation>
                <instantiationStrategy>per-lookup</instantiationStrategy><threadSafe>true</threadSafe>
                <parameters><parameter><name>activity</name><type>java.io.File</type><required>true</required>
                <description>The directory the fakes log their activity to.</description>
                </parameter></parameters></mojo></mojos></plugin>
                """
            .formatted(NativeReleaseMojo.class.getName());
        installArtifact(
            localRepository,
            "native-release-maven-plugin",
            "maven-plugin",
            Map.of(
                "META-INF/maven/plugin.xml",
                descriptor.getBytes(StandardCharsets.UTF_8),
                mojo,
                mojoClass
            )
        );
        return """
                <plugin><groupId>rs.robusta.functionaltest</groupId>
                <artifactId>native-release-maven-plugin</artifactId><version>1.0.0</version>
                <configuration><activity>%s</activity></configuration>
                <executions><execution><phase>validate</phase><goals><goal>release</goal></goals>
                </execution></executions>
                </plugin>
                """
            .formatted(activity.toAbsolutePath());
    }

    private static void installArtifact(
        Path localRepository,
        String artifactId,
        String packaging,
        Map<String, byte[]> entries
    ) throws IOException {
        Path directory = Files.createDirectories(
            localRepository
                .resolve("rs/robusta/functionaltest")
                .resolve(artifactId)
                .resolve("1.0.0")
        );
        Files.writeString(
            directory.resolve(artifactId + "-1.0.0.pom"),
            """
                <project><modelVersion>4.0.0</modelVersion><groupId>rs.robusta.functionaltest</groupId>
                <artifactId>%s</artifactId><version>1.0.0</version><packaging>%s</packaging></project>
                """
                .formatted(artifactId, packaging)
        );
        try (
            JarOutputStream jar = new JarOutputStream(
                Files.newOutputStream(directory.resolve(artifactId + "-1.0.0.jar")),
                new Manifest()
            )
        ) {
            for (Map.Entry<String, byte[]> entry : entries.entrySet()) {
                jar.putNextEntry(new JarEntry(entry.getKey()));
                jar.write(entry.getValue());
            }
        }
    }

    private static Result run(
        Path project,
        Path localRepository,
        Path wrapperProject,
        String input,
        String... arguments
    ) throws IOException, InterruptedException {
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
        command.addAll(List.of(arguments));
        if (isWindows()) {
            command = windowsShellCommand(command);
        }
        ProcessBuilder builder = new ProcessBuilder(command)
            .directory(project.toRealPath().toFile())
            .redirectErrorStream(input == null);
        builder.environment().put("MAVEN_BASEDIR", wrapperProject.toAbsolutePath().toString());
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
            String output = new String(
                process.getInputStream().readAllBytes(),
                StandardCharsets.UTF_8
            );
            int exitCode = process.waitFor();
            return new Result(exitCode, output, errors == null ? "" : Files.readString(errors));
        } finally {
            if (errors != null) {
                Files.delete(errors);
            }
        }
    }

    /**
     * Runs the Windows wrapper through {@code cmd}, which hands its arguments to {@code java.exe}
     * as raw text. {@link ProcessBuilder} neither escapes embedded quotes nor requotes an argument
     * that is already quoted, so the line is quoted here by the rules {@code java.exe} splits it
     * with, and {@code /s} strips only the outer quotes.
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

    private static void copyWrapper(Path project) throws IOException {
        Map<String, Boolean> wrapperFiles = new LinkedHashMap<>();
        wrapperFiles.put("wrapper/mvnw", true);
        wrapperFiles.put("wrapper/mvnw.cmd", false);
        wrapperFiles.put("wrapper/.mvn/wrapper/maven-wrapper.jar", false);
        wrapperFiles.put("wrapper/.mvn/wrapper/maven-wrapper.properties", false);
        for (Map.Entry<String, Boolean> entry : wrapperFiles.entrySet()) {
            String resource = entry.getKey();
            String relativePath = resource.substring("wrapper/".length());
            Path destination = project.resolve(relativePath);
            Files.createDirectories(destination.getParent());
            try (var input = resourceStream(resource)) {
                Files.copy(input, destination);
            }
            if (entry.getValue()) {
                destination.toFile().setExecutable(true);
            }
        }
    }

    private static InputStream resourceStream(String resource) throws IOException {
        URL url = FunctionalTestSupport.class.getClassLoader().getResource(resource);
        if (url == null) {
            throw new IOException("Missing functional-test resource " + resource);
        }
        return url.openStream();
    }

    private static boolean isWindows() {
        return System.getProperty("os.name").toLowerCase(Locale.ROOT).contains("windows");
    }
}
