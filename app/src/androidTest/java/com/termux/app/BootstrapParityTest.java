package com.termux.app;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertTrue;

import android.system.ErrnoException;
import android.system.Os;
import android.system.OsConstants;

import androidx.test.ext.junit.runners.AndroidJUnit4;
import androidx.test.platform.app.InstrumentationRegistry;

import com.termux.app.original.OriginalBootstrap;
import com.termux.shared.errors.Error;
import com.termux.shared.jni.FilesJni;

import org.junit.After;
import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.rules.Timeout;
import org.junit.runner.RunWith;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.security.MessageDigest;
import java.util.Arrays;
import java.util.zip.CRC32;
import java.util.zip.ZipEntry;
import java.util.zip.ZipOutputStream;

/** Unpacks archives with Rust and with the Java original and compares the files. */
@RunWith(AndroidJUnit4.class)
public class BootstrapParityTest {

    @Rule
    public final Timeout mTimeout = Timeout.seconds(120);

    private File mBase;

    @Before
    public void setUp() throws Exception {
        mBase = new File(InstrumentationRegistry.getInstrumentation().getTargetContext().getCacheDir().getCanonicalFile(), "bootstrap-parity");
        remove(mBase);
        assertTrue(mBase.mkdir());
    }

    @After
    public void tearDown() {
        remove(mBase);
    }

    private static void remove(File file) {
        if (Files.isSymbolicLink(file.toPath())) {
            file.delete();
            return;
        }
        file.setWritable(true);
        File[] children = file.listFiles();
        if (children != null) for (File child : children) remove(child);
        file.delete();
    }

    private static ByteBuffer direct(byte[] bytes) {
        ByteBuffer buffer = ByteBuffer.allocateDirect(bytes.length);
        buffer.put(bytes).flip();
        return buffer.asReadOnlyBuffer();
    }

    /** Lists the type, permissions, target and content of every file. */
    private static String describe(File directory) throws Exception {
        StringBuilder text = new StringBuilder();
        describe(directory, "", text);
        return text.toString();
    }

    private static void describe(File file, String name, StringBuilder text) throws Exception {
        int mode = Os.lstat(file.getPath()).st_mode;
        text.append(name).append(' ').append(Integer.toOctalString(mode));
        if (OsConstants.S_ISLNK(mode)) text.append(" -> ").append(Os.readlink(file.getPath()));
        if (OsConstants.S_ISREG(mode)) text.append(' ').append(file.length()).append(' ')
            .append(Arrays.hashCode(MessageDigest.getInstance("SHA-256").digest(Files.readAllBytes(file.toPath()))));
        text.append('\n');
        if (!OsConstants.S_ISDIR(mode)) return;
        String[] children = file.list();
        Arrays.sort(children);
        for (String child : children) describe(new File(file, child), name + "/" + child, text);
    }

    private interface Unpack {
        Error run(String directory) throws Exception;
    }

    private String run(String name, boolean existing, Unpack unpack) throws Exception {
        File directory = new File(mBase, name);
        assertTrue(directory.mkdir());
        if (existing) {
            Files.write(new File(directory, "file").toPath(), new byte[]{1, 2, 3});
            assertTrue(new File(directory, "bin").mkdir());
            Files.createSymbolicLink(new File(directory, "link").toPath(), new File("file").toPath());
        }
        String result;
        try {
            Error error = unpack.run(directory.getPath());
            result = error == null ? "success" : error.getType() + " " + error.getCode() + " " + error.getMessage();
        } catch (Exception e) {
            result = "exception " + e;
        }
        result = (result + "\n" + describe(directory)).replace(directory.getPath(), "@");
        remove(directory);
        return result;
    }

    private void compare(byte[] archive, String expected) throws Exception {
        for (boolean existing : new boolean[]{false, true}) {
            String original = run("java", existing, directory -> OriginalBootstrap.unpack(archive, directory));
            String port = run("rust", existing, directory -> FilesJni.unpackBootstrap(direct(archive), directory));
            assertEquals(original, port);
            if (!existing) assertTrue(port, port.startsWith(expected));
        }
    }

    /** Takes the name and content of each entry. */
    private static byte[] zip(boolean stored, String... entries) throws Exception {
        ByteArrayOutputStream bytes = new ByteArrayOutputStream();
        try (ZipOutputStream zip = new ZipOutputStream(bytes)) {
            for (int i = 0; i < entries.length; i += 2) {
                byte[] content = entries[i + 1].getBytes(StandardCharsets.UTF_8);
                ZipEntry entry = new ZipEntry(entries[i]);
                if (stored) {
                    CRC32 crc = new CRC32();
                    crc.update(content);
                    entry.setMethod(ZipEntry.STORED);
                    entry.setSize(content.length);
                    entry.setCrc(crc.getValue());
                }
                zip.putNextEntry(entry);
                zip.write(content);
                zip.closeEntry();
            }
        }
        return bytes.toByteArray();
    }

    @Test
    public void realPackages() throws Exception {
        ByteBuffer archive = TermuxInstaller.loadZip();
        byte[] bytes = new byte[archive.remaining()];
        archive.duplicate().get(bytes);

        long start = System.nanoTime();
        File java = new File(mBase, "java"), rust = new File(mBase, "rust");
        assertTrue(java.mkdir() && rust.mkdir());
        assertEquals(null, OriginalBootstrap.unpack(bytes, java.getPath()));
        long middle = System.nanoTime();
        assertEquals(null, FilesJni.unpackBootstrap(archive, rust.getPath()));
        long end = System.nanoTime();
        android.util.Log.i("BootstrapParityTest", "java " + (middle - start) / 1_000_000 + " ms, rust " + (end - middle) / 1_000_000 + " ms");

        String files = describe(java);
        assertTrue(files.split("\n").length > 3000);
        assertEquals(files, describe(rust));
    }

    @Test
    public void smallArchives() throws Exception {
        String large = String.join("", java.util.Collections.nCopies(30_000, "0123456789"));
        for (boolean stored : new boolean[]{false, true}) {
            compare(zip(stored, "bin/", "", "bin/a", "x", "etc//b", "", "libexec/c/d", large, "lib/apt/methods/http", "h", "lib/apt/other", "o",
                "نص/😀", "n", "SYMLINKS.txt", "a←./bin/link\n../x y←./new/dir/link\n←./z←\n"), "exception android.system.ErrnoException: symlink failed: ENOENT");
            compare(zip(stored, "SYMLINKS.txt", "a←./link2\r\nmissing←b/c", "late", "1"), "success");
            compare(zip(stored, "a", "1"), "exception java.lang.RuntimeException: No SYMLINKS.txt encountered");
            compare(zip(stored, "SYMLINKS.txt", ""), "exception java.lang.RuntimeException: No SYMLINKS.txt encountered");
            for (String line : new String[]{"a", "a←", "a←b←c", "←", "x←y\n\nx←z"})
                compare(zip(stored, "SYMLINKS.txt", line), "exception java.lang.RuntimeException: Malformed symlink line: ");
            compare(zip(stored, "SYMLINKS.txt", "a←b\na←b\n"), "exception android.system.ErrnoException: symlink failed: EEXIST");
            // A file where a directory has to be and the other way round
            compare(zip(stored, "SYMLINKS.txt", "a←b", "file", "1", "file/x", "2"), "FileUtils Error 154 ");
            compare(zip(stored, "SYMLINKS.txt", "a←b", "d/x", "1", "d", "2"), "exception java.io.FileNotFoundException: @/d: open failed: EISDIR");
            // Only different with the files that exist
            compare(zip(stored, "SYMLINKS.txt", "a←b", "bin", "1"), "success");
            compare(zip(stored, "SYMLINKS.txt", "a←link", "link", "123"), "exception android.system.ErrnoException: symlink failed: EEXIST");
        }
    }

    @Test
    public void damagedArchives() throws Exception {
        byte[] archive = zip(true, "SYMLINKS.txt", "a←b", "x", "content");
        int content = new String(archive, StandardCharsets.ISO_8859_1).indexOf("content");
        archive[content]++;
        // The packages are not used after a failure, so it does not matter what was written before
        for (byte[] damaged : new byte[][]{archive, {}, {1, 2, 3}, "not a zip file at all".getBytes()}) {
            assertTrue(run("java", false, directory -> OriginalBootstrap.unpack(damaged, directory)).startsWith("exception "));
            assertTrue(run("rust", false, directory -> FilesJni.unpackBootstrap(direct(damaged), directory)).startsWith("exception "));
        }
    }

}
