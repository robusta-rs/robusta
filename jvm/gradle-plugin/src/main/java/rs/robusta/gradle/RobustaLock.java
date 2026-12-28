package rs.robusta.gradle;

import org.gradle.api.services.BuildService;
import org.gradle.api.services.BuildServiceParameters;

/**
 * Limits the build to one Robusta task at a time. Every copy of the plugin uses the same
 * registration, so its value may be of another copy's class and is never read.
 */
abstract class RobustaLock implements BuildService<BuildServiceParameters.None> {}
