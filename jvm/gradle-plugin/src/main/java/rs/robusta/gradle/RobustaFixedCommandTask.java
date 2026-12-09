package rs.robusta.gradle;

import java.util.ArrayList;
import java.util.List;

import org.gradle.api.InvalidUserDataException;
import org.gradle.api.file.DirectoryProperty;
import org.gradle.api.provider.Property;
import org.gradle.api.tasks.Internal;
import org.gradle.api.tasks.TaskAction;
import org.gradle.work.DisableCachingByDefault;
import rs.robusta.plugin.common.CommandLineArguments;
import rs.robusta.plugin.common.RobustaFixedCommand;
import rs.robusta.plugin.common.SourceDirectories;

/** Executes one fixed cwd-native Robusta command. */
@DisableCachingByDefault(
    because = "Robusta intentionally owns discovery, configuration, and source mutation."
)
public abstract class RobustaFixedCommandTask extends AbstractRobustaTask {
    /** Creates an untracked task for one fixed Robusta command. */
    public RobustaFixedCommandTask() {
        doNotTrackState(
            "Robusta owns cwd-based discovery, configuration, ignores, and source mutation."
        );
        onlyIf(task -> {
            RobustaFixedCommandTask sourceTask = (RobustaFixedCommandTask) task;
            return !sourceTask.getSourceDirectory().isPresent()
                || !sourceTask.getSourceRuns().get().covers(new RobustaSourceRuns.Run(sourceTask));
        });
    }

    /** @return the source scope, absent for tasks that read no sources */
    @Internal
    public abstract DirectoryProperty getSourceDirectory();

    /** @return successful source runs in this build */
    @Internal
    public abstract Property<RobustaSourceRuns> getSourceRuns();

    /** Executes this task's fixed command followed by its {@link #getArguments() arguments}. */
    @TaskAction
    public void runCommand() {
        RobustaFixedCommand command = RobustaFixedCommand.forGradleTaskName(getName());
        List<String> extraArguments = getArguments().get();
        RobustaFixedCommand fixTask = fixTaskForVerification(command);
        if (fixTask != null) {
            int fix = extraArguments.indexOf("--fix");
            int optionsEnd = extraArguments.indexOf("--");
            if (fix >= 0 && (optionsEnd < 0 || fix < optionsEnd)) {
                throw new InvalidUserDataException(
                    "--fix cannot be used with "
                        + getName()
                        + ". Run "
                        + fixTask.gradleTaskName()
                        + " to write fixes."
                );
            }
        }

        List<String> arguments = new ArrayList<>(command.arguments());
        RobustaSourceRuns.Run sourceRun = getSourceDirectory().isPresent()
            ? new RobustaSourceRuns.Run(this)
            : null;
        if (sourceRun != null) {
            for (String path : CommandLineArguments.paths(extraArguments)) {
                if (!SourceDirectories.contains(
                    sourceRun.directory,
                    sourceRun.workingDirectory,
                    path
                )) {
                    throw new InvalidUserDataException(
                        getPath()
                            + " can only select paths inside "
                            + sourceRun.directory
                            + ", not "
                            + path
                            + "."
                    );
                }
            }
            if (!sourceRun.directory.equals(sourceRun.workingDirectory)) {
                arguments.add(sourceRun.directory.getPath());
            } else if (!sourceRun.arguments.isEmpty()) {
                // Keep extra paths from replacing the project's scope.
                arguments.add(".");
            }
        }
        arguments.addAll(extraArguments);
        failOnNonZeroExit(executeRobusta(arguments));
        if (sourceRun != null) {
            getSourceRuns().get().record(sourceRun);
        }
    }

    private static RobustaFixedCommand fixTaskForVerification(RobustaFixedCommand command) {
        switch (command) {
            case CHECK:
                return RobustaFixedCommand.CHECK_FIX;
            case FORMAT:
                return RobustaFixedCommand.FORMAT_FIX;
            case LINT:
                return RobustaFixedCommand.LINT_FIX;
            default:
                return null;
        }
    }
}
