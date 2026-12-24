package rs.robusta.plugin.common;

/**
 * A failure in the code both plugins share, which cannot throw either build tool's exception.
 * Each plugin translates it to its own.
 */
public class RobustaPluginException extends Exception {
    private static final long serialVersionUID = 1L;

    public RobustaPluginException(String message) {
        super(message);
    }

    public RobustaPluginException(String message, Throwable cause) {
        super(message, cause);
    }
}
