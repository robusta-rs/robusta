package rs.robusta.plugin.common;

import java.io.File;
import java.io.IOException;
import java.nio.file.InvalidPathException;
import java.util.ArrayList;
import java.util.List;

/** Physical source containment under the native directory traversal policy. */
public final class SourceDirectories {
    private SourceDirectories() {}

    /**
     * Tests whether an enclosing source selection also visits an inner directory.
     *
     * @param outer canonical enclosing directory
     * @param inner canonical candidate directory
     * @return whether no native pruning or repository boundary separates them
     */
    public static boolean covers(File outer, File inner) {
        if (!inner.toPath().startsWith(outer.toPath())) {
            return false;
        }
        for (
            File directory = inner;
            !directory.equals(outer);
            directory = directory.getParentFile()
        ) {
            // Explicit roots bypass traversal pruning and restart repository ignore lookup.
            if (PrunedDirectories.contains(directory.getName())
                    || new File(directory, ".git").exists()
                    || new File(directory, ".jj").exists()) {
                return false;
            }
        }
        return true;
    }

    /**
     * Requires each source path among the arguments, and the virtual path of a standard-input
     * document, to name a file inside a directory.
     *
     * @param directory canonical directory
     * @param workingDirectory directory the native CLI resolves the paths from
     * @param arguments parsed arguments
     * @param label how the surrounding build tool names what selects the paths, used only in
     *     the failure message (the task's path for Gradle, {@code robusta.args} for Maven)
     * @throws RobustaPluginException naming the first path outside the directory
     */
    public static void requireInside(
        File directory,
        File workingDirectory,
        List<String> arguments,
        String label
    ) throws RobustaPluginException {
        List<String> paths = new ArrayList<>(CommandLineArguments.paths(arguments));
        String stdinFilepath = CommandLineArguments.stdinFilepath(arguments);
        if (stdinFilepath != null) {
            paths.add(stdinFilepath);
        }
        for (String path : paths) {
            if (!contains(directory, workingDirectory, path)) {
                throw new RobustaPluginException(
                    label + " can only select paths inside " + directory + ", not " + path + "."
                );
            }
        }
    }

    private static boolean contains(File directory, File workingDirectory, String path) {
        File file;
        try {
            file = workingDirectory.toPath().resolve(path).toFile().getCanonicalFile();
        } catch (InvalidPathException | IOException failure) {
            return false;
        }
        return file.toPath().startsWith(directory.toPath());
    }
}
