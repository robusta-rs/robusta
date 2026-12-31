package rs.robusta.maven;

import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;
import java.util.stream.Stream;

import org.junit.jupiter.api.io.TempDir;
import org.junit.jupiter.params.ParameterizedTest;
import org.junit.jupiter.params.provider.MethodSource;
import rs.robusta.maven.MavenRunner.Result;
import rs.robusta.plugin.common.FakeRobusta;
import rs.robusta.plugin.common.FakeRobusta.Invocation;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertTrue;
import static rs.robusta.maven.FunctionalTestSupport.createProject;
import static rs.robusta.maven.FunctionalTestSupport.goalCoordinate;
import static rs.robusta.maven.FunctionalTestSupport.modules;
import static rs.robusta.maven.FunctionalTestSupport.parent;
import static rs.robusta.maven.FunctionalTestSupport.robustaBuild;
import static rs.robusta.maven.FunctionalTestSupport.runner;
import static rs.robusta.maven.FunctionalTestSupport.validateExecution;
import static rs.robusta.maven.FunctionalTestSupport.writeProject;
import static rs.robusta.plugin.common.FakeRobusta.readInvocations;

class MavenCompatibilityFunctionalTest {
    // Maven 3.1 requests Maven Central over HTTP, which Central refuses.
    private static final String SETTINGS = """
        <settings><mirrors><mirror>
          <id>central-https</id><mirrorOf>central</mirrorOf>
          <url>https://repo.maven.apache.org/maven2</url>
        </mirror></mirrors></settings>
        """;

    @TempDir Path temporaryDirectory;
    @TempDir Path localRepository;

    @ParameterizedTest(name = "Maven {0}")
    @MethodSource("mavenVersions")
    void runsAGoalThatReadsSourcesAndOneThatDoesNot(String mavenVersion) throws Exception {
        Path project = createProject(
            temporaryDirectory.resolve("root"),
            modules("app"),
            robustaBuild(validateExecution("check"))
        );
        writeProject(project.resolve("app"), parent("../pom.xml"));
        Files.writeString(
            project.resolve(".mvn/wrapper/maven-wrapper.properties"),
            "distributionUrl=https://repo.maven.apache.org/maven2/org/apache/maven/apache-maven/%1$s/apache-maven-%1$s-bin.zip\n"
                .formatted(mavenVersion)
        );
        Path settings = Files.writeString(temporaryDirectory.resolve("settings.xml"), SETTINGS);
        Path record = temporaryDirectory.resolve("arguments.txt");
        FakeRobusta.writeBehavior(project, record, 0);

        Result result = runner(project, localRepository)
            .withArguments(
                "--show-version",
                "--settings",
                settings.toString(),
                "validate",
                goalCoordinate("version")
            )
            .runNoError();

        assertEquals(
            List.of(
                new Invocation(project.toRealPath(), List.of("check")),
                new Invocation(project.toRealPath(), List.of("--version"))
            ),
            readInvocations(record)
        );
        assertTrue(result.output().contains("Apache Maven " + mavenVersion + " "), result.output());
    }

    private static Stream<String> mavenVersions() {
        return Stream.of(System.getProperty("robusta.test.mavenVersions").split(","));
    }
}
