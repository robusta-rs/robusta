package rs.robusta.plugin.common;

import java.util.EnumSet;
import java.util.HashSet;
import java.util.List;
import java.util.Set;

import org.junit.jupiter.api.Test;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

class RobustaFixedCommandTest {
    @Test
    void eachGoalNameIsTheDocumentedProjectionOfItsTaskName() {
        // `robustaCheckFix` -> `check-fix`
        for (RobustaFixedCommand command : RobustaFixedCommand.values()) {
            String taskName = command.gradleTaskName();
            assertTrue(
                taskName.startsWith("robusta"),
                taskName + " does not carry the task prefix"
            );
            StringBuilder projected = new StringBuilder();
            for (char character : taskName.substring("robusta".length()).toCharArray()) {
                if (Character.isUpperCase(character) && projected.length() > 0) {
                    projected.append('-');
                }
                projected.append(Character.toLowerCase(character));
            }
            assertEquals(
                projected.toString(),
                command.mavenGoalName(),
                "projection of " + taskName
            );
        }
    }

    @Test
    void everyPublishedNameIsUniqueAndEveryRowRunsACommand() {
        Set<String> taskNames = new HashSet<>();
        Set<String> goalNames = new HashSet<>();
        for (RobustaFixedCommand command : RobustaFixedCommand.values()) {
            assertTrue(taskNames.add(command.gradleTaskName()), "duplicate task " + command);
            assertTrue(goalNames.add(command.mavenGoalName()), "duplicate goal " + command);
            assertFalse(command.arguments().isEmpty(), command + " runs no command");
            assertFalse(command.description().isEmpty(), command + " has no description");
        }
    }

    @Test
    void argumentsCannotBeMutatedThroughTheSharedTable() {
        assertThrows(
            UnsupportedOperationException.class,
            () -> RobustaFixedCommand.CHECK.arguments().add("--fix")
        );
    }

    @Test
    void onlyTheConfigAndVersionCommandsReadNoSources() {
        Set<RobustaFixedCommand> sourceless = EnumSet.of(
            RobustaFixedCommand.CONFIG,
            RobustaFixedCommand.INIT,
            RobustaFixedCommand.VERSION
        );
        for (RobustaFixedCommand command : RobustaFixedCommand.values()) {
            assertEquals(!sourceless.contains(command), command.readsSources(), command.name());
        }
    }

    @Test
    void onlyTheFixCommandsWriteSources() {
        Set<RobustaFixedCommand> fixing = EnumSet.of(
            RobustaFixedCommand.CHECK_FIX,
            RobustaFixedCommand.FORMAT_FIX,
            RobustaFixedCommand.LINT_FIX
        );
        for (RobustaFixedCommand command : RobustaFixedCommand.values()) {
            assertEquals(fixing.contains(command), command.writesSources(), command.name());
        }
    }

    @Test
    void onlyTheVerificationCommandsRejectTheFixOption() throws Exception {
        Set<RobustaFixedCommand> verifying = EnumSet.of(
            RobustaFixedCommand.CHECK,
            RobustaFixedCommand.FORMAT,
            RobustaFixedCommand.LINT
        );
        List<String> fix = List.of("--unsafe-fixes", "--fix");
        for (RobustaFixedCommand command : RobustaFixedCommand.values()) {
            command.requireVerifying(List.of("--", "--fix"), RobustaFixedCommand::mavenGoalName);
            if (verifying.contains(command)) {
                RobustaPluginException failure = assertThrows(
                    RobustaPluginException.class,
                    () -> command.requireVerifying(fix, RobustaFixedCommand::mavenGoalName)
                );
                assertEquals(
                    "--fix cannot be used with "
                        + command.mavenGoalName()
                        + ". Run "
                        + command.mavenGoalName()
                        + "-fix to write fixes.",
                    failure.getMessage()
                );
            } else {
                command.requireVerifying(fix, RobustaFixedCommand::mavenGoalName);
            }
        }
    }

    @Test
    void aTaskNameResolvesToItsCommandAndAnUnknownOneFails() {
        assertEquals(
            RobustaFixedCommand.INIT,
            RobustaFixedCommand.forGradleTaskName("robustaInit")
        );
        assertThrows(
            IllegalArgumentException.class,
            () -> RobustaFixedCommand.forGradleTaskName("robustaInitialise")
        );
    }
}
