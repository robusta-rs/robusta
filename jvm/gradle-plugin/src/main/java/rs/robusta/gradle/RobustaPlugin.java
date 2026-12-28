package rs.robusta.gradle;

import java.io.File;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.Callable;

import org.gradle.api.GradleException;
import org.gradle.api.Plugin;
import org.gradle.api.Project;
import org.gradle.api.artifacts.Configuration;
import org.gradle.api.artifacts.dsl.DependencyHandler;
import org.gradle.api.provider.Provider;
import rs.robusta.plugin.common.RobustaBinary;
import rs.robusta.plugin.common.RobustaFixedCommand;
import rs.robusta.plugin.common.RobustaPlatform;
import rs.robusta.plugin.common.RobustaPluginException;

/** Thin Gradle adapter for the Robusta CLI executable. */
public final class RobustaPlugin implements Plugin<Project> {
    private File directory;

    @Override
    public void apply(Project project) {
        directory = RobustaSourceRuns.directory(project.getProjectDir());
        File cacheRoot = new File(project.getGradle().getGradleUserHomeDir(), "caches/robusta");
        String pluginVersion = pluginVersion();
        Configuration binaryJar = binaryJar(project, pluginVersion);
        Provider<RobustaLock> lock = project
            .getGradle()
            .getSharedServices()
            .registerIfAbsent(
                "robustaLock",
                RobustaLock.class,
                spec -> spec.getMaxParallelUsages().set(1)
            );
        Provider<RobustaSourceRuns> sourceRuns = RobustaSourceRuns.registerIfAbsent(project);
        project
            .getTasks()
            .withType(AbstractRobustaTask.class)
            .configureEach(task -> {
                task.usesService(lock);
                task.usesService(sourceRuns);
                task.getBinaryJar().from(binaryJar);
                task.getCacheRoot().fileValue(cacheRoot);
                task.getPluginVersion().set(pluginVersion);
            });

        List<RobustaFixedCommandTask> tasks = new ArrayList<>();
        for (RobustaFixedCommand command : RobustaFixedCommand.values()) {
            project
                .getTasks()
                .register(command.gradleTaskName(), RobustaFixedCommandTask.class, task -> {
                    task.setGroup("robusta");
                    task.setDescription(command.description());
                    task.getWorkingDirectory()
                        .convention(project.getLayout().getProjectDirectory());
                    if (command.readsSources()) {
                        task.getWorkingDirectory()
                            .convention(project.getRootProject().getLayout().getProjectDirectory());
                        task.getSourceDirectory().set(project.getLayout().getProjectDirectory());
                        task.getSourceRuns().set(sourceRuns);
                        task.mustRunAfter(
                            (Callable<List<String>>) () -> earlierTasks(project, command)
                        );
                    }
                    tasks.add(task);
                });
        }
        project
            .getGradle()
            .getTaskGraph()
            .whenReady(graph -> {
                for (RobustaFixedCommandTask task : tasks) {
                    if (!graph.hasTask(task) || !task.getEnabled()) {
                        continue;
                    }
                    for (String path : enclosingTasks(project, task)) {
                        if (!graph.hasTask(path)) {
                            continue;
                        }
                        if (task.getSourceDirectory().isPresent()) {
                            ((RobustaFixedCommandTask) project.getTasks().getByPath(path))
                                .getInnerRuns()
                                .add(new RobustaSourceRuns.Run(task));
                        } else {
                            // The enclosing project's configuration and CLI version apply here.
                            task.setEnabled(false);
                        }
                    }
                }
            });
    }

    /** The tasks that run before this project's task for {@code command} when a build runs both. */
    private List<String> earlierTasks(Project project, RobustaFixedCommand command) {
        List<String> paths = new ArrayList<>();
        for (Project other : project.getRootProject().getAllprojects()) {
            RobustaPlugin plugin = other.getPlugins().findPlugin(RobustaPlugin.class);
            if (plugin == null) {
                continue;
            }
            if (isEnclosedBy(plugin, other, project)) {
                paths.add(other.absoluteProjectPath(command.gradleTaskName()));
            }
            // A fix comes before any report on the files it writes.
            if (!command.writesSources() && (isInside(plugin) || plugin.isInside(this))) {
                for (RobustaFixedCommand fix : RobustaFixedCommand.values()) {
                    if (fix.writesSources()) {
                        paths.add(other.absoluteProjectPath(fix.gradleTaskName()));
                    }
                }
            }
        }
        return paths;
    }

    private List<String> enclosingTasks(Project project, RobustaFixedCommandTask task) {
        List<String> paths = new ArrayList<>();
        for (Project other : project.getRootProject().getAllprojects()) {
            RobustaPlugin outer = other.getPlugins().findPlugin(RobustaPlugin.class);
            if (outer != null && isEnclosedBy(outer, other, project)) {
                paths.add(other.absoluteProjectPath(task.getName()));
            }
        }
        return paths;
    }

    private boolean isEnclosedBy(RobustaPlugin outer, Project outerProject, Project project) {
        return outerProject != project
            && isInside(outer)
            && (!directory.equals(outer.directory)
                || outerProject.getPath().compareTo(project.getPath()) < 0);
    }

    private boolean isInside(RobustaPlugin outer) {
        return directory.toPath().startsWith(outer.directory.toPath());
    }

    /**
     * The running platform's binary jar, resolved from the project's repositories. Nothing is
     * resolved until a task needs the binary, so an unsupported platform fails only the Robusta
     * tasks.
     */
    private static Configuration binaryJar(Project project, String pluginVersion) {
        DependencyHandler dependencies = project.getDependencies();
        Configuration configuration = project.getConfigurations().detachedConfiguration();
        configuration.setDescription("The Robusta binary for the running platform.");
        configuration.setTransitive(false);
        configuration.getDependencies().addLater(
            project.getProviders().provider(() -> {
                RobustaPlatform platform;
                try {
                    platform = RobustaPlatform.current();
                } catch (RobustaPluginException failure) {
                    throw new GradleException(failure.getMessage(), failure);
                }
                return dependencies.create(RobustaBinary.coordinates(pluginVersion, platform));
            })
        );
        return configuration;
    }

    private static String pluginVersion() {
        String version = RobustaPlugin.class.getPackage().getImplementationVersion();
        return version == null || version.trim().isEmpty() ? "development" : version;
    }
}
