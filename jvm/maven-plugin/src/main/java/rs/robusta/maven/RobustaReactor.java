package rs.robusta.maven;

import java.io.File;
import java.io.IOException;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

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
    private final Map<MavenProject, File> directories = new LinkedHashMap<>();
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
            File candidate = directory(project.getBasedir());
            directories.put(project, candidate);
            if (!selected.contains(candidate)) {
                selected.add(candidate);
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
        File directory = directory(project.getBasedir());
        if (!source) {
            return !configDirectories.contains(directory);
        }
        List<String> arguments = configuredArguments(project, execution);
        for (Map.Entry<MavenProject, File> outer : directories.entrySet()) {
            if (!outer.getValue().equals(directory)
                    && SourceDirectories.covers(outer.getValue(), directory)
                    && configuredArguments(outer.getKey(), execution).equals(arguments)) {
                return true;
            }
        }
        return false;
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
            PluginExecution pluginExecution = plugin
                .getExecutionsAsMap()
                .get(execution.getExecutionId());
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
}
