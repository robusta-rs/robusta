package rs.robusta.gradle;

import java.io.File;
import java.io.IOException;
import java.util.ArrayList;
import java.util.List;

import org.gradle.api.GradleException;
import org.gradle.api.provider.Provider;
import org.gradle.api.services.BuildService;
import org.gradle.api.services.BuildServiceParameters;

/** Serializes Robusta tasks and tracks the source runs that finished. */
public abstract class RobustaSourceRuns implements BuildService<BuildServiceParameters.None> {
    private final List<Run> completed = new ArrayList<>();

    synchronized boolean covers(Run run) {
        for (Run outer : completed) {
            if (outer.covers(run)) {
                return true;
            }
        }
        return false;
    }

    synchronized void record(Run run) {
        completed.add(run);
    }

    static File directory(File directory) {
        try {
            return directory.getCanonicalFile();
        } catch (IOException failure) {
            throw new GradleException("Cannot resolve Robusta directory: " + directory, failure);
        }
    }

    static final class Run {
        final File directory;
        final String command;
        // Another task may produce the arguments, so they are read only when runs are compared.
        final Provider<List<String>> arguments;
        final File workingDirectory;

        Run(RobustaFixedCommandTask task) {
            directory = directory(task.getSourceDirectory().get().getAsFile());
            command = task.getName();
            arguments = task.getArguments();
            workingDirectory = directory(task.getWorkingDirectory().get().getAsFile());
        }

        boolean covers(Run inner) {
            return inner.command.equals(command)
                && inner.workingDirectory.equals(workingDirectory)
                && inner.directory.toPath().startsWith(directory.toPath())
                && inner.arguments.get().equals(arguments.get());
        }
    }
}
