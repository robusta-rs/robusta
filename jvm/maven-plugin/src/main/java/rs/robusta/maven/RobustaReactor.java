package rs.robusta.maven;

import java.io.File;
import java.io.IOException;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.HashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;

import org.apache.maven.execution.MavenSession;
import org.apache.maven.model.ConfigurationContainer;
import org.apache.maven.model.Plugin;
import org.apache.maven.model.PluginExecution;
import org.apache.maven.plugin.MojoExecution;
import org.apache.maven.plugin.MojoExecutionException;
import org.apache.maven.project.MavenProject;
import org.codehaus.plexus.util.xml.Xpp3Dom;
import rs.robusta.plugin.common.SourceDirectories;

/** Root discovery and goal skipping for one Maven reactor. */
final class RobustaReactor {
    private final File root;
    private final List<Module> modules = new ArrayList<>();

    private RobustaReactor(MavenSession session) throws MojoExecutionException {
        File start = directory(new File(session.getExecutionRootDirectory()));
        File discovered = start;
        for (File ancestor = start; ancestor != null; ancestor = ancestor.getParentFile()) {
            if (new File(ancestor, ".mvn").isDirectory()) {
                discovered = ancestor;
                break;
            }
        }
        root = discovered;
        for (MavenProject project : session.getProjects()) {
            modules.add(new Module(project));
        }
    }

    static RobustaReactor get(MavenSession session) throws MojoExecutionException {
        MavenProject owner = session.getTopLevelProject();
        synchronized (owner) {
            // Modules with different plugin declarations load this class in separate realms.
            String key = RobustaReactor.class.getName() + ".byRealm";
            @SuppressWarnings("unchecked")
            Map<Class<?>, Object> reactors = (Map<Class<?>, Object>) owner.getContextValue(key);
            if (reactors == null) {
                reactors = new HashMap<>();
                owner.setContextValue(key, reactors);
            }
            RobustaReactor reactor = (RobustaReactor) reactors.get(RobustaReactor.class);
            if (reactor == null) {
                reactor = new RobustaReactor(session);
                reactors.put(RobustaReactor.class, reactor);
            }
            return reactor;
        }
    }

    File root() {
        return root;
    }

    boolean skips(MavenProject project, MojoExecution execution, boolean source)
            throws MojoExecutionException {
        Module inner = new Module(project);
        String phase = inner.phase(execution);
        List<String> arguments = inner.arguments(execution);
        for (Module outer : modules) {
            if (outer.encloses(inner)) {
                List<List<String>> runs = outer.runs(execution, phase);
                // An enclosing module's configuration and CLI version apply whatever the arguments.
                if (source ? runs.contains(arguments) : !runs.isEmpty()) {
                    return true;
                }
            }
        }
        return false;
    }

    /**
     * Returns the directories in a different repository whose modules skip a source goal because
     * this one runs it.
     */
    Set<File> directoriesInDifferentRepositories(MavenProject project, MojoExecution execution)
            throws MojoExecutionException {
        Set<File> directories = new LinkedHashSet<>();
        Module outer = new Module(project);
        String phase = outer.phase(execution);
        List<String> arguments = outer.arguments(execution);
        for (Module inner : modules) {
            if (outer.encloses(inner)
                    && inner.runs(execution, phase).contains(arguments)
                    && SourceDirectories.inDifferentRepository(outer.directory, inner.directory)) {
                directories.add(inner.directory);
            }
        }
        return directories;
    }

    static File directory(File file) throws MojoExecutionException {
        try {
            return file.getCanonicalFile();
        } catch (IOException failure) {
            throw new MojoExecutionException("Cannot resolve Robusta directory: " + file, failure);
        }
    }

    private static final class Module {
        final MavenProject project;
        final File directory;

        Module(MavenProject project) throws MojoExecutionException {
            this.project = project;
            directory = directory(project.getBasedir());
        }

        boolean encloses(Module inner) {
            return !inner.directory.equals(directory)
                && inner.directory.toPath().startsWith(directory.toPath());
        }

        /** Returns the arguments of each run of the goal in this module, if bound in {@code phase}. */
        List<List<String>> runs(MojoExecution execution, String phase) {
            // Maven runs a goal named on the command line in every module.
            if (execution.getSource() == MojoExecution.Source.CLI) {
                return Collections.singletonList(arguments(execution));
            }
            List<List<String>> runs = new ArrayList<>();
            Plugin plugin = project.getPlugin(execution.getPlugin().getKey());
            if (plugin != null) {
                for (PluginExecution bound : plugin.getExecutions()) {
                    if (bound.getPhase() != null
                            && bound.getPhase().equals(phase)
                            && bound.getGoals().contains(execution.getGoal())) {
                        runs.add(arguments(bound));
                    }
                }
            }
            return runs;
        }

        // Maven 4 renames some phases in the execution, so the POM's phases are compared.
        String phase(MojoExecution execution) {
            ConfigurationContainer declaration = declaration(execution);
            return declaration instanceof PluginExecution
                ? ((PluginExecution) declaration).getPhase()
                : null;
        }

        List<String> arguments(MojoExecution execution) {
            return arguments(declaration(execution));
        }

        /** Returns the POM's execution, else its plugin, or {@code null} without either. */
        private ConfigurationContainer declaration(MojoExecution execution) {
            String key = execution.getPlugin().getKey();
            Plugin plugin = project.getPlugin(key);
            if (plugin == null && project.getPluginManagement() != null) {
                plugin = project.getPluginManagement().getPluginsAsMap().get(key);
            }
            PluginExecution pluginExecution =
                plugin == null ? null : plugin.getExecutionsAsMap().get(execution.getExecutionId());
            return pluginExecution == null ? plugin : pluginExecution;
        }

        // Source goals run from the root, so equal arguments run the same command.
        private List<String> arguments(ConfigurationContainer container) {
            Xpp3Dom configuration =
                container == null ? null : (Xpp3Dom) container.getConfiguration();
            Xpp3Dom args = configuration == null ? null : configuration.getChild("args");
            return Arrays.asList(
                args == null ? null : args.getValue(),
                project.getProperties().getProperty("robusta.args")
            );
        }
    }
}
