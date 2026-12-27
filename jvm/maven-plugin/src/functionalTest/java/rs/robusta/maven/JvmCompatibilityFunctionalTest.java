package rs.robusta.maven;

import java.nio.file.Path;
import java.util.List;

import org.junit.jupiter.api.io.TempDir;
import org.junit.jupiter.params.ParameterizedTest;
import org.junit.jupiter.params.provider.MethodSource;
import rs.robusta.maven.MavenRunner.Result;
import rs.robusta.plugin.common.ConsumerJvm;
import rs.robusta.plugin.common.FakeRobusta;
import rs.robusta.plugin.common.FakeRobusta.Invocation;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertTrue;
import static rs.robusta.maven.FunctionalTestSupport.createProject;
import static rs.robusta.maven.FunctionalTestSupport.goalCoordinate;
import static rs.robusta.maven.FunctionalTestSupport.runner;
import static rs.robusta.plugin.common.FakeRobusta.readInvocations;

/** Runs the published plugin on each supported consumer JVM. */
class JvmCompatibilityFunctionalTest {
    // A wrapper that ignored the requested Java home fails the test.
    private static final String REPORTED_JVM = "Java version: ";

    @TempDir Path temporaryDirectory;
    @TempDir Path localRepository;

    @ParameterizedTest
    @MethodSource("rs.robusta.plugin.common.ConsumerJvm#all")
    void loadsAndExecutesOnConsumerJvm(ConsumerJvm jvm) throws Exception {
        Path project = createProject(temporaryDirectory.resolve("jvm-" + jvm.version()));
        Path record = temporaryDirectory.resolve("arguments.txt");
        FakeRobusta.writeBehavior(project, record, 0);

        Result result = runner(project, localRepository)
            .withEnvironment("JAVA_HOME", jvm.home().toString())
            .withArguments("--show-version", goalCoordinate("check"))
            .runNoError();

        assertEquals(
            List.of(new Invocation(project.toRealPath(), List.of("check"))),
            readInvocations(record)
        );
        assertTrue(
            result.output().contains(REPORTED_JVM + jvm.specificationVersion()),
            result.output()
        );
    }
}
