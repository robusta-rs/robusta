package rs.robusta.plugin.common;

import java.util.ArrayList;
import java.util.Collections;
import java.util.List;

/** Shell-style tokenizer for a user-supplied extra-argument string, and its source paths. */
public final class CommandLineArguments {
    private static final String STDIN_FILEPATH = "--stdin-filepath";

    private CommandLineArguments() {}

    /**
     * Splits {@code commandLine} into arguments the way a POSIX shell would.
     *
     * @param commandLine the raw user-supplied string
     * @param optionLabel how the surrounding build tool names this option, used
     *     only to make the failure message actionable ({@code --args} for
     *     Gradle, {@code robusta.args} for Maven)
     * @return the parsed arguments, never null
     * @throws RobustaPluginException when a quote is left unmatched
     */
    public static List<String> parse(String commandLine, String optionLabel)
            throws RobustaPluginException {
        List<String> arguments = new ArrayList<>();
        StringBuilder argument = new StringBuilder();
        char quote = 0;
        boolean started = false;

        for (int index = 0; index < commandLine.length(); index++) {
            char current = commandLine.charAt(index);

            if (quote == 0 && Character.isWhitespace(current)) {
                if (started) {
                    arguments.add(argument.toString());
                    argument.setLength(0);
                    started = false;
                }
                continue;
            }

            if (current == '\'' && quote != '"') {
                quote = quote == '\'' ? 0 : '\'';
                started = true;
                continue;
            }

            if (current == '"' && quote != '\'') {
                quote = quote == '"' ? 0 : '"';
                started = true;
                continue;
            }

            if (current == '\\' && quote != '\'' && index + 1 < commandLine.length()) {
                char next = commandLine.charAt(index + 1);
                if (isEscaped(next, quote)) {
                    argument.append(next);
                    started = true;
                    index++;
                    continue;
                }
            }

            argument.append(current);
            started = true;
        }

        if (quote != 0) {
            throw new RobustaPluginException(
                "Cannot parse " + optionLabel + ": unmatched " + quote + " quote"
            );
        }
        if (started) {
            arguments.add(argument.toString());
        }
        return Collections.unmodifiableList(arguments);
    }

    /**
     * Returns the arguments the native CLI reads as source paths.
     *
     * @param arguments parsed arguments
     * @return those after {@code --}, and before it those that are neither an option nor an
     *     option's value
     */
    static List<String> paths(List<String> arguments) {
        List<String> paths = new ArrayList<>();
        boolean optionsEnded = false;
        for (int index = 0; index < arguments.size(); index++) {
            String argument = arguments.get(index);
            if (optionsEnded || !isOption(argument)) {
                paths.add(argument);
            } else if (argument.equals("--")) {
                optionsEnded = true;
            } else if (ValueOptions.contains(argument)
                    && index + 1 < arguments.size()
                    && !isOption(arguments.get(index + 1))) {
                index++;
            }
        }
        return paths;
    }

    /**
     * Returns the virtual path under which the native CLI reads one document from standard input.
     *
     * @param arguments parsed arguments
     * @return the {@code --stdin-filepath} value before {@code --}, in either its separate or
     *     {@code =} form, or null when the arguments select files
     */
    public static String stdinFilepath(List<String> arguments) {
        for (int index = 0; index < arguments.size(); index++) {
            String argument = arguments.get(index);
            if (argument.equals("--")) {
                return null;
            }
            if (argument.startsWith(STDIN_FILEPATH + "=")) {
                return argument.substring(STDIN_FILEPATH.length() + 1);
            }
            if (argument.equals(STDIN_FILEPATH)
                    && index + 1 < arguments.size()
                    && !isOption(arguments.get(index + 1))) {
                return arguments.get(index + 1);
            }
        }
        return null;
    }

    /**
     * Returns the paths the arguments name for the native CLI to read.
     *
     * @param arguments parsed arguments
     * @return the source paths, followed by the virtual path of a standard-input document
     */
    public static List<String> selectedPaths(List<String> arguments) {
        List<String> paths = paths(arguments);
        String stdinFilepath = stdinFilepath(arguments);
        if (stdinFilepath != null) {
            paths.add(stdinFilepath);
        }
        return paths;
    }

    /**
     * Returns whether the native CLI reads an option among the arguments.
     *
     * @param arguments parsed arguments
     * @param option the option's exact spelling
     * @return whether it appears before {@code --}
     */
    static boolean hasOption(List<String> arguments, String option) {
        for (String argument : arguments) {
            if (argument.equals("--")) {
                return false;
            }
            if (argument.equals(option)) {
                return true;
            }
        }
        return false;
    }

    // The native CLI reads `-` alone as a value or a path.
    private static boolean isOption(String argument) {
        return argument.length() > 1 && argument.startsWith("-");
    }

    private static boolean isEscaped(char character, char quote) {
        if (quote == '"') {
            return character == '"' || character == '\\';
        }
        return Character.isWhitespace(character)
            || character == '\''
            || character == '"'
            || character == '\\';
    }
}
