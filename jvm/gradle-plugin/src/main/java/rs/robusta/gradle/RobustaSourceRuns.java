package rs.robusta.gradle;

import java.io.File;
import java.io.IOException;
import java.util.ArrayList;
import java.util.List;

import org.gradle.api.GradleException;
import org.gradle.api.Project;
import org.gradle.api.provider.Provider;
import org.gradle.api.services.BuildService;
import org.gradle.api.services.BuildServiceParameters;
import org.gradle.api.services.BuildServiceRegistry;

/** Tracks the source runs that finished. */
public abstract class RobustaSourceRuns implements BuildService<BuildServiceParameters.None> {
    private final List<Run> completed = new ArrayList<>();

    // Adapted from https://github.com/diffplug/spotless/blob/f33e49e42aed469fffd75d8890707d4a2371901f/plugin-gradle/src/main/java/com/diffplug/gradle/spotless/SpotlessTaskService.java
    /*
     * Copyright 2021-2026 DiffPlug
     *
     * Licensed under the Apache License, Version 2.0 (the "License");
     * you may not use this file except in compliance with the License.
     * You may obtain a copy of the License at
     *
     *     http://www.apache.org/licenses/LICENSE-2.0
     *
     * Unless required by applicable law or agreed to in writing, software
     * distributed under the License is distributed on an "AS IS" BASIS,
     * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
     * See the License for the specific language governing permissions and
     * limitations under the License.
     */
    /**
     * Returns the service of this copy of the plugin. Gradle loads a copy for each distinct plugin
     * class path, and a task's property only accepts a service of its own copy's class.
     */
    static Provider<RobustaSourceRuns> registerIfAbsent(Project project) {
        BuildServiceRegistry services = project.getGradle().getSharedServices();
        for (int copy = 0; ; copy++) {
            Provider<RobustaSourceRuns> service = services.registerIfAbsent(
                "robustaSourceRuns" + copy,
                RobustaSourceRuns.class,
                spec -> {}
            );
            // The wildcard avoids a cast that fails on another copy's service.
            if (((Provider<?>) service).get() instanceof RobustaSourceRuns) {
                return service;
            }
        }
    }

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
        // Read late, since another task may produce the arguments.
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
