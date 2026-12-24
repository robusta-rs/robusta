package rs.robusta.plugin.common;

import java.io.File;
import java.io.IOException;
import java.nio.file.InvalidPathException;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.util.ArrayList;
import java.util.List;
import java.util.Set;

/** The source directories a project's command selects. */
public final class SourceDirectories {
    private SourceDirectories() {}

    /**
     * Returns the paths that make the native CLI read a project and the inner projects it covers.
     *
     * @param directory canonical project directory
     * @param workingDirectory canonical directory the CLI runs in
     * @param innerDirectories canonical directories of inner projects in other repositories
     * @return the paths, or none when the working directory is enough
     */
    public static List<String> paths(
        File directory,
        File workingDirectory,
        Set<File> innerDirectories
    ) {
        List<String> paths = new ArrayList<>();
        if (!innerDirectories.isEmpty() || !directory.equals(workingDirectory)) {
            paths.add(path(directory, workingDirectory));
        }
        for (File inner : innerDirectories) {
            paths.add(path(inner, workingDirectory));
        }
        return paths;
    }

    /**
     * Tests whether the native CLI needs an inner project's path beside the outer project's.
     *
     * @param outer canonical directory of the outer project
     * @param inner canonical directory inside it
     * @return whether a repository boundary or version-control metadata separates them
     */
    public static boolean inDifferentRepository(File outer, File inner) {
        for (
            File directory = inner;
            !directory.equals(outer);
            directory = directory.getParentFile()
        ) {
            // The native CLI skips version-control metadata unless a path names it.
            if (PrunedDirectories.contains(directory.getName())
                    || new File(directory, ".git").exists()
                    || new File(directory, ".jj").exists()) {
                return true;
            }
        }
        return false;
    }

    private static String path(File directory, File workingDirectory) {
        Path path = directory.toPath();
        Path root = workingDirectory.toPath();
        // Relative paths share the native cwd's spelling, including Windows short names.
        return path.startsWith(root)
            ? Paths.get(".").resolve(root.relativize(path)).toString()
            : path.toString();
    }

    /**
     * Requires the source paths and a standard-input document's path to be inside a directory.
     *
     * @param directory canonical directory
     * @param workingDirectory directory the native CLI resolves the paths from
     * @param arguments parsed arguments
     * @param label what selects the paths, for the failure message
     * @throws RobustaPluginException naming the first path outside
     */
    public static void requireInside(
        File directory,
        File workingDirectory,
        List<String> arguments,
        String label
    ) throws RobustaPluginException {
        for (String path : CommandLineArguments.selectedPaths(arguments)) {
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
