package rs.robusta.maven;

import org.apache.maven.plugin.MojoExecutionException;
import org.apache.maven.plugin.MojoFailureException;
import org.apache.maven.plugins.annotations.Mojo;
import rs.robusta.plugin.common.RobustaFixedCommand;

/** Creates a starter robusta.yaml in this project directory. */
@Mojo(name = "init", threadSafe = true)
public final class InitMojo extends AbstractRobustaMojo {
    @Override
    public void execute() throws MojoExecutionException, MojoFailureException {
        run(RobustaFixedCommand.INIT);
    }
}
