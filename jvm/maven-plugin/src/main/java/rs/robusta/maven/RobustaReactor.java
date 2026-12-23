package rs.robusta.maven;

import java.io.File;
import java.io.IOException;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;

import org.apache.maven.execution.MavenSession;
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
    private final List<File> configDirectories;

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
        List<File> selected = new ArrayList<>();
        for (MavenProject project : session.getProjects()) {
            Module module = new Module(project);
            modules.add(module);
            if (!selected.contains(module.directory)) {
                selected.add(module.directory);
            }
        }
        configDirectories = outermost(selected);
    }

    // An enclosing module's run serves the modules inside it: its configuration file applies there
    // too, and it reports the same CLI version.
    private static List<File> outermost(List<File> selected) {
        List<File> outermost = new ArrayList<>();
        for (File candidate : selected) {
            boolean covered = false;
            for (File outer : selected) {
                if (!outer.equals(candidate) && candidate.toPath().startsWith(outer.toPath())) {
                    covered = true;
                    break;
                }
            }
            if (!covered) {
                outermost.add(candidate);
            }
        }
        return outermost;
    }

    static RobustaReactor get(MavenSession session) throws MojoExecutionException {
        MavenProject owner = session.getTopLevelProject();
        synchronized (owner) {
            // Modules whose plugin declarations differ load this class in separate realms, so the
            // shared project holds a JDK map with one reactor per realm's own class.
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
        if (execution.getSource() != MojoExecution.Source.CLI) {
            return false;
        }
        Module inner = new Module(project);
        if (!source) {
            return !configDirectories.contains(inner.directory);
        }
        for (Module outer : modules) {
            if (outer.covers(inner, execution)) {
                return true;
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
        if (execution.getSource() == MojoExecution.Source.CLI) {
            Module outer = new Module(project);
            for (Module inner : modules) {
                if (outer.covers(inner, execution)
                        && SourceDirectories.inDifferentRepository(
                            outer.directory,
                            inner.directory
                        )) {
                    directories.add(inner.directory);
                }
            }
        }
        return directories;
    }

    // Source goals all run from the root, so modules that configure the same arguments run the
    // same command.
    private static List<String> configuredArguments(MavenProject project, MojoExecution execution) {
        String key = execution.getPlugin().getKey();
        Plugin plugin = project.getPlugin(key);
        if (plugin == null && project.getPluginManagement() != null) {
            plugin = project.getPluginManagement().getPluginsAsMap().get(key);
        }
        Xpp3Dom args = null;
        if (plugin != null) {
            PluginExecution pluginExecution =
                plugin.getExecutionsAsMap().get(execution.getExecutionId());
            Xpp3Dom configuration = (Xpp3Dom) (pluginExecution != null
                ? pluginExecution.getConfiguration()
                : plugin.getConfiguration());
            args = configuration == null ? null : configuration.getChild("args");
        }
        return Arrays.asList(
            args == null ? null : args.getValue(),
            project.getProperties().getProperty("robusta.args")
        );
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

        boolean covers(Module inner, MojoExecution execution) {
            return !inner.directory.equals(directory)
                && inner.directory.toPath().startsWith(directory.toPath())
                && configuredArguments(inner.project, execution)
                    .equals(configuredArguments(project, execution));
        }
    }
}
