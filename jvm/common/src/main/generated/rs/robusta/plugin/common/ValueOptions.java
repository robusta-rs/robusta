// Auto-generated code, DO NOT EDIT DIRECTLY!
// To regenerate: `just jvmgen`

package rs.robusta.plugin.common;

final class ValueOptions {
    private ValueOptions() {}

    static boolean contains(String name) {
        switch (name) {
            case "--allow":
            case "--color":
            case "--config":
            case "--debug":
            case "--deny":
            case "--ignore-path":
            case "--ignore-pattern":
            case "--max-warnings":
            case "--report-unused-suppressions-severity":
            case "--reporter":
            case "--stdin-filepath":
            case "--threads":
            case "--warn":
            case "-A":
            case "-D":
            case "-W":
            case "-c":
                return true;
            default:
                return false;
        }
    }
}
