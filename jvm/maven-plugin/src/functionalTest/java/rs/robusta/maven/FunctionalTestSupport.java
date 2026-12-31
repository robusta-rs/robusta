package rs.robusta.maven;

import java.io.IOException;
import java.io.InputStream;
import java.net.URL;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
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
    private static final String REAL_BINARY_PROPERTY = "robusta.real.binary";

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

    /** Creates a project like {@link #writeProject} with a copy of this module's Maven Wrapper. */
    static Path createProject(Path directory, String... elements) throws IOException {
        writeProject(directory, elements);
        copyWrapper(directory);
        return directory;
    }

    /**
     * Writes the POM of a project named like its directory, with {@code elements} added to
     * {@code <project>}.
     */
    static Path writeProject(Path directory, String... elements) throws IOException {
        Files.createDirectories(directory);
        Files.writeString(
            directory.resolve("pom.xml"),
            """
            <?xml version="1.0" encoding="UTF-8"?>
            <project xmlns="http://maven.apache.org/POM/4.0.0">
              <modelVersion>4.0.0</modelVersion>
              <groupId>rs.robusta.functionaltest</groupId>
              <artifactId>%s</artifactId>
              <version>1.0.0</version>
              <pluginRepositories>
                <pluginRepository>
                  <id>robusta-functional-test</id>
                  <url>%s</url>
                </pluginRepository>
              </pluginRepositories>
              %s
            </project>
            """
                .formatted(
                    directory.getFileName().toString().replace(' ', '-'),
                    pluginRepositoryUrl(),
                    String.join("\n", elements)
                )
        );
        return directory;
    }

    /** The elements that make a project the aggregator of {@code modules}. */
    static String modules(String... modules) {
        StringBuilder entries = new StringBuilder("<packaging>pom</packaging><modules>");
        for (String module : modules) {
            entries.append("<module>").append(module).append("</module>");
        }
        return entries.append("</modules>").toString();
    }

    /** The {@code <parent>} of a module whose parent project is in a directory named root. */
    static String parent(String relativePath) {
        return """
            <parent><groupId>rs.robusta.functionaltest</groupId><artifactId>root</artifactId>
            <version>1.0.0</version><relativePath>%s</relativePath></parent>
            """
            .formatted(relativePath);
    }

    /** The {@code <build>} that declares the Robusta plugin with {@code elements}. */
    static String robustaBuild(String... elements) {
        return build("rs.robusta", "robusta-maven-plugin", pluginVersion(), elements);
    }

    private static String build(
        String groupId,
        String artifactId,
        String version,
        String... elements
    ) {
        return """
            <build><plugins><plugin>
              <groupId>%s</groupId><artifactId>%s</artifactId><version>%s</version>
              %s
            </plugin></plugins></build>
            """
            .formatted(groupId, artifactId, version, String.join("\n", elements));
    }

    static String argsConfiguration(String args) {
        return "<configuration><args>" + args + "</args></configuration>";
    }

    /** The {@code <executions>} that bind {@code goal} to the {@code validate} phase. */
    static String validateExecution(String goal) {
        return "<executions><execution><phase>validate</phase><goals><goal>"
            + goal
            + "</goal></goals></execution></executions>";
    }

    static void writeJavaSource(Path project, String relativePath, String content)
            throws IOException {
        Path file = project.resolve(relativePath);
        Files.createDirectories(file.getParent());
        Files.writeString(file, content, StandardCharsets.UTF_8);
    }

    static String goalCoordinate(String goal) {
        return "rs.robusta:robusta-maven-plugin:" + pluginVersion() + ":" + goal;
    }

    /**
     * Runs Maven with the native fake as the plugin's binary. The fake replaces the published
     * binary jar in {@code localRepository}, so real runs need another.
     */
    static MavenRunner runner(Path project, Path localRepository) throws IOException {
        installFakeBinary(localRepository);
        return new MavenRunner(project, localRepository);
    }

    /** Runs Maven with the real CLI published beside the plugin. */
    static MavenRunner realRunner(Path project, Path localRepository) {
        Assumptions.assumeTrue(
            Boolean.getBoolean(REAL_BINARY_PROPERTY),
            "Pass -ProbustaDebugExecutable or -ProbustaBinariesDirectory to run the real CLI"
        );
        return new MavenRunner(project, localRepository);
    }

    /** The platform these tests run on, which must be one Robusta publishes a binary for. */
    static RobustaPlatform hostPlatform() {
        try {
            return RobustaPlatform.current();
        } catch (RobustaPluginException failure) {
            throw new IllegalStateException("Unsupported test host", failure);
        }
    }

    // A local artifact without a recorded origin wins over the published one.
    private static void installFakeBinary(Path localRepository) throws IOException {
        RobustaPlatform platform = hostPlatform();
        Path directory =
            localRepository.resolve("rs/robusta/robusta-binary").resolve(pluginVersion());
        String suffix = "-" + platform.triple() + ".jar";
        byte[] binary = Files.readAllBytes(Path.of(System.getProperty("robusta.fake.executable")));
        String checksum = FakeRobusta.sha256(binary);
        // Maven looks for a snapshot's timestamped name only if the build published a binary.
        for (String name : List.of(
            published("robusta-binary", suffix).getFileName().toString(),
            "robusta-binary-" + pluginVersion() + suffix
        )) {
            FakeRobusta.writeBinaryJar(directory.resolve(name), platform, binary, checksum);
        }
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
     * the {@code <build>} that binds it to {@code validate}. It stands in for a third-party plugin
     * without reaching a remote repository.
     */
    static String nativeReleaseBuild(Path localRepository, Path activity) throws IOException {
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
        return build(
            "rs.robusta.functionaltest",
            "native-release-maven-plugin",
            "1.0.0",
            "<configuration><activity>" + activity.toAbsolutePath() + "</activity></configuration>",
            validateExecution("release")
        );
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
}
