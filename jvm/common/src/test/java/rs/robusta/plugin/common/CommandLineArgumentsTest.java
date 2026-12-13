package rs.robusta.plugin.common;

import java.util.Collections;
import java.util.List;

import org.junit.jupiter.api.Test;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertThrows;

class CommandLineArgumentsTest {
    @Test
    void preservesQuotedBoundariesPathsAndOptionValues() throws RobustaPluginException {
        assertEquals(
            List.of(
                "lint",
                "--config",
                "path with spaces/robusta.yaml",
                "--option=value with spaces",
                "C:\\work\\Example.java",
                ""
            ),
            parse(
                "lint --config \"path with spaces/robusta.yaml\" "
                    + "'--option=value with spaces' C:\\work\\Example.java \"\""
            )
        );
    }

    @Test
    void supportsEscapedWhitespaceAndQuotes() throws RobustaPluginException {
        assertEquals(
            List.of("two words", "say \"hello\"", "it's fine"),
            parse("two\\ words \"say \\\"hello\\\"\" 'it'\\''s fine'")
        );
    }

    @Test
    void rejectsUnmatchedQuotes() {
        assertThrows(RobustaPluginException.class, () -> parse("lint \"unterminated"));
    }

    /**
     * Carried over from the Maven copy of this suite, which had gained a case
     * the Gradle copy lacked before the two were merged.
     */
    @Test
    void anAbsentArgumentStringYieldsNoArguments() throws RobustaPluginException {
        assertEquals(Collections.emptyList(), parse(""));
    }

    @Test
    void pathsExcludeOptionsAndTheirValues() {
        assertEquals(
            List.of("app", "-", ""),
            CommandLineArguments.paths(
                List.of(
                    "--config",
                    "shared/robusta.yaml",
                    "-c",
                    "robusta.yaml",
                    "--ignore-path",
                    "-",
                    "--threads=1",
                    "-Dstyle",
                    "--fix",
                    "app",
                    "-",
                    ""
                )
            )
        );
    }

    @Test
    void pathsIncludeEverythingAfterTheSeparator() {
        assertEquals(
            List.of("--threads", "lib"),
            CommandLineArguments.paths(
                List.of("--reporter", "--deny-warnings", "--", "--threads", "lib")
            )
        );
    }

    @Test
    void stdinFilepathReadsEitherOptionForm() {
        assertEquals(
            "app/Example.java",
            CommandLineArguments.stdinFilepath(
                List.of("--reporter", "json", "--stdin-filepath", "app/Example.java")
            )
        );
        assertEquals(
            "Example.java",
            CommandLineArguments.stdinFilepath(List.of("--stdin-filepath=Example.java"))
        );
    }

    @Test
    void stdinFilepathIgnoresSelectedFiles() {
        assertNull(CommandLineArguments.stdinFilepath(List.of("--threads", "1", "app")));
        assertNull(
            CommandLineArguments.stdinFilepath(List.of("--", "--stdin-filepath", "Example.java"))
        );
        assertNull(CommandLineArguments.stdinFilepath(List.of("--stdin-filepath", "--fix")));
    }

    private static List<String> parse(String commandLine) throws RobustaPluginException {
        return CommandLineArguments.parse(commandLine, "--args");
    }
}
