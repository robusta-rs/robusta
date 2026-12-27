package rs.robusta.plugin.common;

import java.nio.file.Path;
import java.util.Arrays;
import java.util.stream.Stream;

/** A JVM that Gradle or Maven runs the plugin on. */
public record ConsumerJvm(int version, Path home) {
    /**
     * Returns the JVMs the build passes, as {@code <java version>|<java home>} for each installed
     * JDK, so a missing one means fewer cases. Without entries, returns the current JVM.
     */
    public static Stream<ConsumerJvm> all() {
        String current = Runtime.version().feature() + "|" + System.getProperty("java.home");
        return Arrays.stream(System.getProperty("robusta.test.consumerJvms", current).split(","))
            .map(jvm -> jvm.split("\\|", 2))
            .map(fields -> new ConsumerJvm(Integer.parseInt(fields[0]), Path.of(fields[1])));
    }

    public String specificationVersion() {
        return version == 8 ? "1.8" : Integer.toString(version);
    }
}
