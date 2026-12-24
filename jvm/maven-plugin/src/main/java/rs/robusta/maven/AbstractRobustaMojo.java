package rs.robusta.maven;

import java.io.File;
import java.io.IOException;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.locks.ReentrantLock;
import javax.inject.Inject;

import org.apache.maven.execution.MavenSession;
import org.apache.maven.plugin.AbstractMojo;
import org.apache.maven.plugin.MojoExecution;
import org.apache.maven.plugin.MojoExecutionException;
import org.apache.maven.plugin.MojoFailureException;
import org.apache.maven.plugin.descriptor.PluginDescriptor;
import org.apache.maven.plugins.annotations.Parameter;
import org.apache.maven.project.MavenProject;
import org.eclipse.aether.RepositorySystem;
import org.eclipse.aether.artifact.DefaultArtifact;
import org.eclipse.aether.repository.RemoteRepository;
import org.eclipse.aether.resolution.ArtifactRequest;
import org.eclipse.aether.resolution.ArtifactResolutionException;
import rs.robusta.plugin.common.CommandLineArguments;
import rs.robusta.plugin.common.RobustaBinary;
import rs.robusta.plugin.common.RobustaFixedCommand;
import rs.robusta.plugin.common.RobustaPlatform;
import rs.robusta.plugin.common.RobustaPluginException;
import rs.robusta.plugin.common.SourceDirectories;

/** Shared external-process boundary for Robusta goals. */
abstract class AbstractRobustaMojo extends AbstractMojo {
    @Parameter(defaultValue = "${project}", readonly = true, required = true)
    private MavenProject project;

    @Parameter(defaultValue = "${session}", readonly = true, required = true)
    private MavenSession session;

    @Parameter(defaultValue = "${plugin}", readonly = true, required = true)
    private PluginDescriptor pluginDescriptor;

    @Parameter(defaultValue = "${mojoExecution}", readonly = true, required = true)
    private MojoExecution mojoExecution;

    @Inject
    private RepositorySystem repositorySystem;

    /** The repositories that served the plugin, which serve its binary too. */
    @Parameter(
        defaultValue = "${project.remotePluginRepositories}",
        readonly = true,
        required = true
    )
    private List<RemoteRepository> pluginRepositories;

    /** Arguments appended to the goal's own. */
    @Parameter(property = "robusta.args", defaultValue = "")
    private String args;

    /**
     * Runs one fixed Robusta command in its source or configuration scope.
     *
     * <p>The command line comes from the shared table, so a goal does not restate it.
     */
    protected final void run(RobustaFixedCommand command)
            throws MojoExecutionException, MojoFailureException {
        boolean source = command.readsSources();
        if (!RobustaReactor.get(session).skips(project, mojoExecution, source)) {
            run(command, source);
        }
    }

    private void run(RobustaFixedCommand command, boolean source)
            throws MojoExecutionException, MojoFailureException {
        List<String> extraArguments;
        try {
            extraArguments = CommandLineArguments.parse(args == null ? "" : args, "robusta.args");
            command.requireVerifying(
                extraArguments,
                goal -> pluginDescriptor.getGoalPrefix() + ":" + goal.mavenGoalName()
            );
        } catch (RobustaPluginException failure) {
            throw new MojoExecutionException(failure.getMessage(), failure);
        }
        List<String> scopedArguments = new ArrayList<>(command.arguments());
        File workingDirectory = project.getBasedir();
        if (source) {
            workingDirectory = RobustaReactor.get(session).root();
            File directory = RobustaReactor.directory(project.getBasedir());
            try {
                SourceDirectories.requireInside(
                    directory,
                    workingDirectory,
                    extraArguments,
                    "robusta.args"
                );
            } catch (RobustaPluginException failure) {
                throw new MojoExecutionException(failure.getMessage(), failure);
            }
            // Paths in the arguments replace the module's directory.
            if (CommandLineArguments.selectedPaths(extraArguments).isEmpty()) {
                scopedArguments.addAll(
                    SourceDirectories.paths(
                        directory,
                        workingDirectory,
                        RobustaReactor.get(session)
                            .directoriesInDifferentRepositories(project, mojoExecution)
                    )
                );
            }
        }
        scopedArguments.addAll(extraArguments);
        execute(scopedArguments, workingDirectory);
    }

    private void execute(List<String> arguments, File workingDirectory)
            throws MojoExecutionException, MojoFailureException {
        ReentrantLock slot = processLock();
        Path executable = executable(slot);
        List<String> command = new ArrayList<>(arguments.size() + 1);
        command.add(executable.toAbsolutePath().toString());
        command.addAll(arguments);

        int exitCode;
        try {
            exitCode = RobustaProcess.run(
                new ProcessBuilder(command).directory(workingDirectory).inheritIO(),
                slot
            );
        } catch (IOException error) {
            throw new MojoExecutionException(
                "Could not run the Robusta executable: " + executable,
                error
            );
        } catch (InterruptedException error) {
            Thread.currentThread().interrupt();
            throw new MojoExecutionException(
                "Interrupted while running the Robusta executable",
                error
            );
        }
        failOnNonZeroExit(exitCode);
    }

    // Maven may rewrite a snapshot's jar in place on Windows, so no other goal reads it meanwhile.
    private Path executable(ReentrantLock slot) throws MojoExecutionException {
        try {
            slot.lockInterruptibly();
        } catch (InterruptedException interrupted) {
            Thread.currentThread().interrupt();
            throw new MojoExecutionException(
                "Interrupted while resolving the Robusta binary",
                interrupted
            );
        }
        try {
            RobustaPlatform platform = RobustaPlatform.detect(
                System.getProperty("os.name"),
                System.getProperty("os.arch")
            );
            DefaultArtifact artifact = new DefaultArtifact(
                RobustaBinary.GROUP,
                RobustaBinary.ARTIFACT,
                platform.triple(),
                "jar",
                pluginDescriptor.getVersion()
            );
            ArtifactRequest request = new ArtifactRequest(artifact, pluginRepositories, null);
            Path jar = repositorySystem
                .resolveArtifact(session.getRepositorySession(), request)
                .getArtifact()
                .getFile()
                .toPath();
            return RobustaBinary.obtain(jar, platform, cacheRoot(), pluginDescriptor.getVersion());
        } catch (RobustaPluginException | ArtifactResolutionException failure) {
            throw new MojoExecutionException(failure.getMessage(), failure);
        } finally {
            slot.unlock();
        }
    }

    private ReentrantLock processLock() {
        MavenProject owner = session.getTopLevelProject();
        synchronized (owner) {
            String key = AbstractRobustaMojo.class.getName() + ".processLock";
            ReentrantLock lock = (ReentrantLock) owner.getContextValue(key);
            if (lock == null) {
                lock = new ReentrantLock();
                owner.setContextValue(key, lock);
            }
            return lock;
        }
    }

    // A build that redirects its local repository takes the binary along.
    private Path cacheRoot() {
        return session
            .getRepositorySession()
            .getLocalRepository()
            .getBasedir()
            .toPath()
            .resolve(".cache")
            .resolve("robusta");
    }

    // A failure is the source's fault, an execution error the tool's.
    private static void failOnNonZeroExit(int exitCode)
            throws MojoExecutionException, MojoFailureException {
        if (exitCode == 0) {
            return;
        }
        if (exitCode == 1) {
            throw new MojoFailureException(
                "Robusta reported problems in the analyzed source (exit code 1)."
            );
        }
        throw new MojoExecutionException(
            "Robusta failed with operational exit code " + exitCode + "."
        );
    }
}
