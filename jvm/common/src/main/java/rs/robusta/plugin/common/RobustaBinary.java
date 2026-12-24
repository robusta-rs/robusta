package rs.robusta.plugin.common;

import java.io.BufferedReader;
import java.io.IOException;
import java.io.InputStream;
import java.io.InputStreamReader;
import java.math.BigInteger;
import java.nio.channels.FileChannel;
import java.nio.channels.FileLock;
import java.nio.channels.FileLockInterruptionException;
import java.nio.channels.OverlappingFileLockException;
import java.nio.charset.StandardCharsets;
import java.nio.file.AtomicMoveNotSupportedException;
import java.nio.file.Files;
import java.nio.file.LinkOption;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.nio.file.StandardOpenOption;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;
import java.util.Locale;
import java.util.regex.Matcher;
import java.util.regex.Pattern;
import java.util.zip.ZipEntry;
import java.util.zip.ZipFile;

/**
 * The jar published for each platform, holding its binary and {@code .sha256} checksum, and
 * extraction of that binary into a cache.
 */
public final class RobustaBinary {
    /** The group of the published binary jars. */
    public static final String GROUP = "rs.robusta";

    /** The artifact of the published binary jars, whose classifier is the Rust target. */
    public static final String ARTIFACT = "robusta-binary";

    private static final Pattern CHECKSUM = Pattern.compile("([0-9a-fA-F]{64})(?:\\s+.+)?");
    private static final Pattern SAFE_VERSION = Pattern.compile("[0-9A-Za-z][0-9A-Za-z._+-]*");
    private static final long LOCK_RETRY_MILLIS = 10;

    private RobustaBinary() {}

    /**
     * Returns the Gradle coordinates of the jar holding {@code platform}'s binary.
     *
     * @param version the plugin version
     * @param platform the platform whose Rust target is the classifier
     * @return {@code group:artifact:version:classifier}
     */
    public static String coordinates(String version, RobustaPlatform platform) {
        return GROUP + ":" + ARTIFACT + ":" + version + ":" + platform.triple();
    }

    /**
     * Returns the jar's binary at {@code cacheRoot/version/triple}, extracting it when it is
     * missing or does not match the checksum in the jar.
     *
     * @param jar the resolved binary jar
     * @param platform the running platform
     * @param cacheRoot the build tool's Robusta cache directory
     * @param version the plugin version, a safe path segment
     * @return the extracted executable
     * @throws RobustaPluginException when extraction or verification fails
     */
    public static Path obtain(Path jar, RobustaPlatform platform, Path cacheRoot, String version)
            throws RobustaPluginException {
        if (!SAFE_VERSION.matcher(version).matches()) {
            throw new RobustaPluginException(
                "Invalid Robusta plugin version for cache path: " + version
            );
        }
        Path destination = destination(cacheRoot, version, platform);
        try (ZipFile archive = new ZipFile(jar.toFile())) {
            String expected = readChecksum(archive, platform.binaryName() + ".sha256");
            Files.createDirectories(destination.getParent());
            Path lockPath = destination.resolveSibling(destination.getFileName() + ".lock");
            try (
                FileChannel channel =
                    FileChannel.open(lockPath, StandardOpenOption.CREATE, StandardOpenOption.WRITE);
                FileLock ignored = lock(channel)
            ) {
                if (Files.exists(destination, LinkOption.NOFOLLOW_LINKS)) {
                    if (!Files.isRegularFile(destination, LinkOption.NOFOLLOW_LINKS)) {
                        throw new RobustaPluginException(
                            "Robusta cache path is not a regular file: " + destination
                        );
                    }
                    if (sha256(destination).equals(expected)) {
                        makeExecutable(destination, platform);
                        return destination;
                    }
                }
                extract(archive, platform, destination, expected);
                return destination;
            }
        } catch (IOException error) {
            throw new RobustaPluginException(
                "Could not extract the Robusta binary from " + jar + " to " + destination,
                error
            );
        }
    }

    static Path destination(Path cacheRoot, String version, RobustaPlatform platform) {
        return cacheRoot
            .resolve(version)
            .resolve(platform.triple())
            .resolve(platform.extractedBinaryName());
    }

    // Each class loader has its own copy of this class, so a monitor would not be shared.
    private static FileLock lock(FileChannel channel) throws IOException {
        while (true) {
            try {
                return channel.lock();
            } catch (OverlappingFileLockException held) {
                try {
                    Thread.sleep(LOCK_RETRY_MILLIS);
                } catch (InterruptedException interrupted) {
                    Thread.currentThread().interrupt();
                    throw new FileLockInterruptionException();
                }
            }
        }
    }

    private static void extract(
        ZipFile archive,
        RobustaPlatform platform,
        Path destination,
        String expected
    ) throws IOException, RobustaPluginException {
        Path temporary = Files.createTempFile(destination.getParent(), ".robusta-", ".tmp");
        try {
            try (InputStream input = openEntry(archive, platform.binaryName())) {
                Files.copy(input, temporary, StandardCopyOption.REPLACE_EXISTING);
            }
            String actual = sha256(temporary);
            if (!actual.equals(expected)) {
                throw new RobustaPluginException(
                    "Robusta checksum mismatch for "
                        + archive.getName()
                        + "!/"
                        + platform.binaryName()
                        + ": expected "
                        + expected
                        + ", actual "
                        + actual
                        + "."
                );
            }
            makeExecutable(temporary, platform);
            Files.move(
                temporary,
                destination,
                StandardCopyOption.ATOMIC_MOVE,
                StandardCopyOption.REPLACE_EXISTING
            );
        } catch (AtomicMoveNotSupportedException error) {
            throw new RobustaPluginException(
                "The Robusta cache filesystem cannot atomically install the binary at "
                    + destination,
                error
            );
        } finally {
            Files.deleteIfExists(temporary);
        }
    }

    private static String readChecksum(ZipFile archive, String entry)
            throws IOException, RobustaPluginException {
        String record;
        try (
            BufferedReader reader = new BufferedReader(
                new InputStreamReader(openEntry(archive, entry), StandardCharsets.US_ASCII)
            )
        ) {
            record = reader.readLine();
        }
        Matcher matcher = CHECKSUM.matcher(record == null ? "" : record);
        if (!matcher.matches()) {
            throw new RobustaPluginException(
                "Invalid Robusta checksum record " + archive.getName() + "!/" + entry
            );
        }
        return matcher.group(1).toLowerCase(Locale.ROOT);
    }

    private static InputStream openEntry(ZipFile archive, String entry)
            throws IOException, RobustaPluginException {
        ZipEntry found = archive.getEntry(entry);
        if (found == null) {
            throw new RobustaPluginException(
                "The Robusta binary jar " + archive.getName() + " is missing " + entry + "."
            );
        }
        return archive.getInputStream(found);
    }

    private static String sha256(Path path) throws IOException {
        MessageDigest digest;
        try {
            digest = MessageDigest.getInstance("SHA-256");
        } catch (NoSuchAlgorithmException error) {
            throw new IllegalStateException("Every Java runtime must provide SHA-256", error);
        }
        try (InputStream input = Files.newInputStream(path)) {
            byte[] buffer = new byte[16 * 1024];
            int read;
            while ((read = input.read(buffer)) != -1) {
                digest.update(buffer, 0, read);
            }
        }
        return String.format("%064x", new BigInteger(1, digest.digest()));
    }

    private static void makeExecutable(Path path, RobustaPlatform platform)
            throws RobustaPluginException {
        if (platform.isWindows()) {
            return;
        }
        if (!path.toFile().setExecutable(true, true) || !Files.isExecutable(path)) {
            throw new RobustaPluginException(
                "Could not mark the Robusta binary executable: " + path
            );
        }
    }
}
