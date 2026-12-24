package rs.robusta.maven;

import java.nio.file.Files;
import java.nio.file.Path;

import org.junit.jupiter.api.BeforeEach;
import org.junit.jupiter.api.Test;
import org.junit.jupiter.api.Timeout;
import org.junit.jupiter.api.io.TempDir;
import org.junit.jupiter.params.ParameterizedTest;
import org.junit.jupiter.params.provider.ValueSource;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertTrue;
import static rs.robusta.maven.FunctionalTestSupport.*;
import static rs.robusta.plugin.common.FakeRobusta.assertSerialActivity;

@Timeout(120)
class RobustaProcessLockFunctionalTest {
    @TempDir Path temporaryDirectory;
    @TempDir Path localRepository;
    private Path root;
    private Path activity;

    @BeforeEach
    void createReactorRoot() throws Exception {
        root = createProject(temporaryDirectory.resolve("root"), modules("alpha", "beta"));
        activity = Files.createDirectory(root.resolve("activity"));
    }

    @Test
    void serializesNativeProcessesAcrossParallelModulesAndGoals() throws Exception {
        writeModules(robusta("format-fix", "--exit=0"), robusta("version", "--exit=0"));
        runner(root, localRepository).withArguments("-T", "3", "validate").runNoError();
        assertSerialActivity(activity, 2);
    }

    @Test
    void serializesNativeProcessesAcrossPluginRealms() throws Exception {
        String dependencies = separateRealmDependencies(localRepository);
        writeModules(
            robusta("format-fix", "--exit=0"),
            robusta("config", "--exit=0", dependencies)
        );
        runner(root, localRepository).withArguments("-T", "3", "validate").runNoError();
        assertSerialActivity(activity, 2);
    }

    @ParameterizedTest
    @ValueSource(ints = {1, 2})
    void nativeFailureReleasesTheSlotForAnotherModule(int exitCode) throws Exception {
        writeModules(robusta("format-fix", "--exit=" + exitCode), robusta("version", "--exit=0"));
        MavenRunner.Result result = runner(root, localRepository)
            .withArguments("-T", "3", "--fail-at-end", "validate")
            .runHasError();
        assertTrue(
            result.output().contains("beta") && result.output().contains("SUCCESS"),
            result.output()
        );
        assertSerialActivity(activity, 2);
    }

    @Test
    void unrelatedMavenWorkCanRunWhileTheNativeProcessWaits() throws Exception {
        writeModules(
            robusta("format-fix", "--exit=0 --await-release"),
            nativeReleaseBuild(localRepository, activity)
        );
        runner(root, localRepository).withArguments("-T", "3", "validate").runNoError();
        assertEquals("1", Files.readString(activity.resolve("release")));
        assertSerialActivity(activity, 1);
    }

    private void writeModules(String alpha, String beta) throws Exception {
        writeProject(root.resolve("alpha"), alpha);
        writeProject(root.resolve("beta"), beta);
    }

    private String robusta(String goal, String args) {
        return robusta(goal, args, "");
    }

    private String robusta(String goal, String args, String dependencies) {
        String activityArg = "--activity=\"" + activity.toString().replace('\\', '/') + "\"";
        return robustaBuild(
            dependencies,
            argsConfiguration(activityArg + " " + args),
            validateExecution(goal)
        );
    }
}
