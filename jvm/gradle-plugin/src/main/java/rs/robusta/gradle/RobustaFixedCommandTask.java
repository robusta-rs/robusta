package rs.robusta.gradle;

import java.io.File;
import java.util.ArrayList;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Set;

import org.gradle.api.InvalidUserDataException;
import org.gradle.api.file.DirectoryProperty;
import org.gradle.api.provider.ListProperty;
import org.gradle.api.provider.Property;
import org.gradle.api.tasks.Internal;
import org.gradle.api.tasks.TaskAction;
import org.gradle.work.DisableCachingByDefault;
import rs.robusta.plugin.common.CommandLineArguments;
import rs.robusta.plugin.common.RobustaFixedCommand;
import rs.robusta.plugin.common.RobustaPluginException;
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

    /** @return finished source runs in this build */
    @Internal
    public abstract Property<RobustaSourceRuns> getSourceRuns();

    /** @return the runs of this task in inner projects that the build also selects */
    @Internal
    public abstract ListProperty<RobustaSourceRuns.Run> getInnerRuns();

    /** Executes this task's fixed command followed by its {@link #getArguments() arguments}. */
    @TaskAction
    public void runCommand() {
        RobustaFixedCommand command = RobustaFixedCommand.forGradleTaskName(getName());
        List<String> extraArguments = getArguments().get();
        try {
            command.requireVerifying(extraArguments, RobustaFixedCommand::gradleTaskName);
        } catch (RobustaPluginException failure) {
            throw new InvalidUserDataException(failure.getMessage(), failure);
        }

        List<String> arguments = new ArrayList<>(command.arguments());
        RobustaSourceRuns.Run sourceRun =
            getSourceDirectory().isPresent() ? new RobustaSourceRuns.Run(this) : null;
        if (sourceRun != null) {
            try {
                SourceDirectories.requireInside(
                    sourceRun.directory,
                    sourceRun.workingDirectory,
                    extraArguments,
                    getPath()
                );
            } catch (RobustaPluginException failure) {
                throw new InvalidUserDataException(failure.getMessage(), failure);
            }
            // Paths named in the arguments take the place of the project's directory.
            if (CommandLineArguments.selectedPaths(extraArguments).isEmpty()) {
                arguments.addAll(
                    SourceDirectories.paths(
                        sourceRun.directory,
                        sourceRun.workingDirectory,
                        directoriesInDifferentRepositories(sourceRun)
                    )
                );
            }
        }
        arguments.addAll(extraArguments);
        int exitCode = executeRobusta(arguments);
        if (sourceRun != null) {
            getSourceRuns().get().record(sourceRun);
        }
        failOnNonZeroExit(exitCode);
    }

    private Set<File> directoriesInDifferentRepositories(RobustaSourceRuns.Run outer) {
        Set<File> directories = new LinkedHashSet<>();
        for (RobustaSourceRuns.Run inner : getInnerRuns().get()) {
            if (SourceDirectories.inDifferentRepository(outer.directory, inner.directory)
                    && outer.covers(inner)) {
                directories.add(inner.directory);
            }
        }
        return directories;
    }
}
