package com.termux.app;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertTrue;

import android.net.LocalServerSocket;
import android.net.LocalSocket;
import android.net.LocalSocketAddress;
import android.system.ErrnoException;
import android.system.Os;
import android.system.OsConstants;
import android.system.StructStat;

import androidx.test.ext.junit.runners.AndroidJUnit4;
import androidx.test.platform.app.InstrumentationRegistry;

import com.termux.app.original.OriginalFileTypes;
import com.termux.app.original.OriginalFileUtils;
import com.termux.shared.errors.Error;
import com.termux.shared.file.FileUtils;
import com.termux.shared.file.filesystem.FileTypes;
import com.termux.shared.file.tests.FileUtilsTests;
import com.termux.shared.logger.Logger;

import org.apache.commons.io.filefilter.AbstractFileFilter;
import org.apache.commons.io.filefilter.NameFileFilter;
import org.apache.commons.io.filefilter.TrueFileFilter;
import org.junit.After;
import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.rules.Timeout;
import org.junit.runner.RunWith;

import java.io.BufferedReader;
import java.io.File;
import java.io.FileOutputStream;
import java.io.InputStreamReader;
import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.List;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.Future;
import java.util.concurrent.atomic.AtomicInteger;

/**
 * Runs {@link FileUtils}, which calls Rust, and its Java original on equal directories and compares
 * the errors and what is left on disk.
 */
@RunWith(AndroidJUnit4.class)
public class FileUtilsParityTest {

    private static final int NORMAL = FileTypes.FILE_TYPE_NORMAL_FLAGS, ANY = FileTypes.FILE_TYPE_ANY_FLAGS;
    private static final long OLD = 1_600_000_000_123L;

    /** Files of {@link #createFiles}, and paths that are missing or written in another way. */
    private static final String[] PATHS = {
        "@/a", "@/a/", "@/a/f1", "@/a/sub", "@/a/empty", "@/a/link", "@/a/new/child", "@/b", "@//b//b1", "@/file", "@/file/child",
        "@/file2", "@/exec", "@/link", "@/dlink", "@/dlink/", "@/dlink/f1", "@/dangling", "@/loop", "@/loop/child", "@/fifo", "@/socket",
        "@/missing", "@/missing/deep/er", "@/a/../b", "@/./file", "@/readonly", "@/readonly/f", "@/readonly/new", "@/noread", "@/noread/f",
        "@/closed", "@/closed/f", "@/secret", "@/اسم 😀", "@/a/nested/copy"
    };

    /** An operation that waits for the other end of a pipe must not stop all tests. */
    @Rule
    public final Timeout mTimeout = Timeout.seconds(120);

    private File mBase;
    private List<String> mDifferences;
    private final AtomicInteger mCount = new AtomicInteger();

    @Before
    public void setUp() throws Exception {
        mBase = new File(InstrumentationRegistry.getInstrumentation().getTargetContext().getCacheDir().getCanonicalFile(), "parity");
        remove(mBase);
        assertTrue(mBase.mkdir());
        mDifferences = Collections.synchronizedList(new ArrayList<>());
    }

    @After
    public void tearDown() throws Exception {
        OriginalFileUtils.legacy = false;
        remove(mBase);
    }

    private void assertSame() {
        assertTrue(mCount.get() > 0);
        assertTrue(mDifferences.size() + " of " + mCount + " differ:\n"
            + String.join("\n", mDifferences.subList(0, Math.min(24, mDifferences.size()))), mDifferences.isEmpty());
        android.util.Log.i("FileUtilsParityTest", mCount + " calls compared");
    }

    // Files

    private static void remove(File file) throws Exception {
        StructStat stat;
        try {
            stat = Os.lstat(file.getPath());
        } catch (ErrnoException e) {
            return;
        }
        if (OsConstants.S_ISDIR(stat.st_mode)) {
            Os.chmod(file.getPath(), 0700);
            for (File child : file.listFiles()) remove(child);
        }
        Os.remove(file.getPath());
    }

    private static void write(File file, byte[] data, int mode) throws Exception {
        try (FileOutputStream out = new FileOutputStream(file)) {
            out.write(data);
        }
        Os.chmod(file.getPath(), mode);
        assertTrue(file.setLastModified(OLD));
    }

    private static byte[] text(String text) {
        return text.getBytes(StandardCharsets.UTF_8);
    }

    private static void createFiles(File root) throws Exception {
        for (String directory : new String[]{"a/sub/deep", "a/empty", "a/nested", "b", "readonly", "noread", "closed"})
            assertTrue(new File(root, directory).mkdirs());
        write(new File(root, "a/f1"), text("one"), 0640);
        write(new File(root, "a/sub/f2"), text("two\nlines\n"), 0600);
        write(new File(root, "a/sub/deep/run"), text("#!"), 0755);
        write(new File(root, "b/b1"), text("b"), 0600);
        write(new File(root, "file"), text("content"), 0644);
        write(new File(root, "file2"), new byte[300_000], 0600);
        write(new File(root, "exec"), text("#!/bin/sh"), 0711);
        write(new File(root, "secret"), text("s"), 0);
        write(new File(root, "اسم 😀"), text("نص"), 0600);
        for (String directory : new String[]{"readonly", "noread", "closed"})
            write(new File(root, directory + "/f"), text(directory), 0600);
        // Not old
        assertTrue(new File(root, "a/sub/recent").createNewFile());
        Os.symlink("f1", root + "/a/link");
        Os.symlink("../b", root + "/a/dlink");
        Os.symlink("file", root + "/link");
        Os.symlink(root + "/a", root + "/dlink");
        Os.symlink("nothing", root + "/dangling");
        Os.symlink("loop", root + "/loop");
        Os.mkfifo(root + "/fifo", 0600);
        LocalSocket socket = new LocalSocket();
        socket.bind(new LocalSocketAddress(root + "/socket", LocalSocketAddress.Namespace.FILESYSTEM));
        new LocalServerSocket(socket.getFileDescriptor()).close();
        socket.close();
        for (String directory : new String[]{"a/sub/deep", "a/sub", "a/empty", "a", "b", "readonly", "noread", "closed"})
            assertTrue(new File(root, directory).setLastModified(OLD));
        Os.chmod(root + "/a/empty", 0750);
        Os.chmod(root + "/readonly", 0500);
        Os.chmod(root + "/noread", 0300);
        Os.chmod(root + "/closed", 0);
    }

    private static void describe(File file, String name, StringBuilder text) throws Exception {
        StructStat stat = Os.lstat(file.getPath());
        text.append(name).append(' ').append(Integer.toOctalString(stat.st_mode)).append(' ');
        // Files get the time at which they are created, unless it is copied.
        text.append(file.lastModified() == OLD ? "old" : "new");
        if (OsConstants.S_ISLNK(stat.st_mode)) {
            text.append(" -> ").append(Os.readlink(file.getPath()));
        } else if (OsConstants.S_ISREG(stat.st_mode)) {
            Os.chmod(file.getPath(), 0600);
            byte[] data = Files.readAllBytes(file.toPath());
            text.append(' ').append(data.length).append(' ').append(Arrays.hashCode(data));
        }
        text.append('\n');
        if (OsConstants.S_ISDIR(stat.st_mode)) {
            Os.chmod(file.getPath(), 0700);
            String[] children = file.list();
            Arrays.sort(children);
            for (String child : children) describe(new File(file, child), name + "/" + child, text);
        }
    }

    // Calls

    private static String describe(Throwable throwable) {
        StringBuilder text = new StringBuilder(String.valueOf(throwable));
        for (Throwable suppressed : throwable.getSuppressed()) text.append(" + ").append(suppressed);
        return text.toString();
    }

    private static String describe(Object result) {
        if (!(result instanceof Error)) return String.valueOf(result);
        Error error = (Error) result;
        StringBuilder text = new StringBuilder();
        text.append(error.getType()).append(' ').append(error.getCode()).append(' ').append(error.getMessage())
            .append(" [").append(error.getLabel()).append(']');
        for (Throwable throwable : error.getThrowablesList()) text.append(' ').append(describe(throwable));
        return text.toString();
    }

    private static boolean accepts(Class<?> type, Object argument) {
        if (type == boolean.class) return argument instanceof Boolean;
        if (type == int.class) return argument instanceof Integer;
        return argument == null || type.isInstance(argument);
    }

    /** Calls a method with {@code @} in texts replaced by the root directory. */
    private static Object call(Class<?> type, File root, String name, Object... arguments) throws Exception {
        Object[] values = arguments.clone();
        for (int i = 0; i < values.length; i++) {
            if (values[i] instanceof String) values[i] = ((String) values[i]).replace("@", root.getPath());
            if (values[i] instanceof String[]) {
                List<String> paths = new ArrayList<>();
                for (String path : (String[]) values[i]) paths.add(path == null ? null : path.replace("@", root.getPath()));
                values[i] = paths;
            }
        }
        methods:
        for (Method method : type.getMethods()) {
            Class<?>[] types = method.getParameterTypes();
            if (!method.getName().equals(name) || types.length != values.length) continue;
            for (int i = 0; i < types.length; i++) if (!accepts(types[i], values[i])) continue methods;
            try {
                return method.invoke(null, values);
            } catch (InvocationTargetException e) {
                return e.getCause().getClass().getName();
            }
        }
        throw new AssertionError("No method " + name + Arrays.deepToString(arguments));
    }

    private interface Action {
        String run(Class<?> type, File root) throws Exception;
    }

    private void compare(String name, Action action) throws Exception {
        List<String> results = new ArrayList<>();
        for (Class<?> type : new Class<?>[]{OriginalFileUtils.class, FileUtils.class}) {
            File root = new File(mBase, (type == FileUtils.class ? "rs" : "ja") + Thread.currentThread().getId());
            assertTrue(root.mkdir());
            createFiles(root);
            StringBuilder result = new StringBuilder(action.run(type, root)).append('\n');
            describe(root, "@", result);
            remove(root);
            results.add(result.toString().replace(root.getPath(), "@"));
        }
        mCount.incrementAndGet();
        if (!results.get(0).equals(results.get(1)))
            mDifferences.add("--- " + name + "\n" + difference(results.get(0), results.get(1)));
    }

    private static String difference(String original, String port) {
        List<String> old = new ArrayList<>(Arrays.asList(original.split("\n"))), now = new ArrayList<>(Arrays.asList(port.split("\n")));
        List<String> onlyOld = new ArrayList<>(old), onlyNow = new ArrayList<>(now);
        onlyOld.removeAll(now);
        onlyNow.removeAll(old);
        return "java: " + onlyOld + "\nrust: " + onlyNow;
    }

    /** Compares one method that is called on files. */
    private void compare(String method, Object... arguments) throws Exception {
        compare(method + Arrays.deepToString(arguments), (type, root) -> describe(call(type, root, method, arguments)));
    }

    /** Compares a method that changes no files, without new files for each call. */
    private void compareQuery(File root, String method, Object... arguments) throws Exception {
        mCount.incrementAndGet();
        String original = describe(call(OriginalFileUtils.class, root, method, arguments));
        String port = describe(call(FileUtils.class, root, method, arguments));
        if (!original.equals(port)) mDifferences.add(method + Arrays.deepToString(arguments) + "\njava: " + original + "\nrust: " + port);
    }

    // Tests

    @Test
    public void queries() throws Exception {
        File root = new File(mBase, "queries");
        assertTrue(root.mkdir());
        createFiles(root);
        List<String> paths = new ArrayList<>(Arrays.asList(PATHS));
        paths.addAll(Arrays.asList(null, "", "/", "//", ".", "..", "x", "x/../y", "/x/./y/..", "@", "@/..", "@/a/.", "@/dlink/../b", "@/dangling/x",
            "@/loop/x/y", "@/file/x/../y", "/proc/self/exe", "/dev/null", "/system/bin/sh", "/data", "/data/x", "a\0b", "@/" + String.join("", Collections.nCopies(300, "n"))));
        for (String path : paths) {
            for (boolean flag : new boolean[]{false, true}) {
                for (String method : new String[]{"getFileType", "regularFileExists", "directoryFileExists", "regularOrDirectoryFileExists", "fileExists"})
                    compareQuery(root, method, path, flag);
                for (String directory : new String[]{null, "", "/", "@", "@/", "@/a", "@//a/./", "@/dlink", "@/fi"}) {
                    compareQuery(root, "isPathInDirPath", path, directory, flag);
                    compareQuery(root, "isPathInDirPaths", path, new String[]{"/none", directory}, flag);
                }
                for (String ignored : new String[]{"@/a/f1", "@/b/b1", "@/b", "@/noread/f", "@/closed/f", "/other"})
                    compareQuery(root, "validateDirectoryFileEmptyOrOnlyContainsSpecificFiles", "l", path, new String[]{ignored}, flag);
                compareQuery(root, "validateDirectoryFileEmptyOrOnlyContainsSpecificFiles", null, path, new String[]{}, flag);
                for (String permissions : new String[]{"r--", "-w-", "--x", "rwx", "r-x", "---", "bad", "", null})
                    compareQuery(root, "checkMissingFilePermissions", "l", path, permissions, flag);
            }
            compareQuery(root, "symlinkFileExists", path);
            for (String prefix : new String[]{null, "", "@", "@/a", "rel"}) compareQuery(root, "getCanonicalPath", path, prefix);
            for (String method : new String[]{"normalizePath", "getFileDirname", "getFileBasename", "getFileBasenameWithoutExtension"})
                compareQuery(root, method, path);
        }
        String[] ignored = {"@/a/f1", "@/a/sub/f2", "@/a/sub/deep/run", "@/a/sub/recent", "@/a/link", "@/a/dlink", "@/a/empty", "@/a/nested"};
        for (int i = 0; i <= ignored.length; i++)
            compareQuery(root, "validateDirectoryFileEmptyOrOnlyContainsSpecificFiles", "", "@/a", Arrays.copyOf(ignored, i), false);
        assertSame();
    }

    @Test
    public void singleFiles() throws Exception {
        List<String> paths = new ArrayList<>(Arrays.asList(PATHS));
        paths.addAll(Arrays.asList(null, "", "/proc/x/y"));
        for (String path : paths) {
            for (boolean flag : new boolean[]{false, true}) {
                compare("deleteRegularFile", "l", path, flag);
                compare("deleteDirectoryFile", null, path, flag);
                compare("deleteSymlinkFile", "", path, flag);
                compare("deleteSocketFile", "l", path, flag);
                compare("deleteFile", "l", path, flag);
                compare("deleteFile", "l", path, true, flag, 1);
                compare("deleteFile", "l", path, true, flag, ANY);
                compare("createRegularFile", "l", path, "r-x", true, flag);
                compare("createDirectoryFile", "l", path, "r-x", true, flag);
                for (String permissions : new String[]{null, "rwx", "r--"}) {
                    for (String parent : new String[]{null, "@", "@/a", "@/dlink"}) {
                        compare("validateRegularFileExistenceAndPermissions", "l", path, parent, permissions, true, flag, flag);
                        compare("validateDirectoryFileExistenceAndPermissions", "l", path, parent, flag, permissions, true, false, flag, !flag);
                    }
                }
            }
            compare("clearDirectory", path);
            compare("createRegularFile", path);
            compare("createDirectoryFile", path);
            compare("createParentDirectoryFile", null, path);
            for (String permissions : new String[]{"rwx", "r-x", "---", "-w-", "bad", null}) {
                compare("setFilePermissions", "l", path, permissions);
                compare("setMissingFilePermissions", path, permissions);
            }
        }
        assertSame();
    }

    @Test
    public void oldFiles() throws Exception {
        for (String path : new String[]{"@", "@/a", "@/dlink", "@/dlink/", "@/file", "@/missing", "@/readonly", "@/noread", "@/closed", "@/loop", "", null}) {
            for (int days : new int[]{0, 1, 100_000, -1}) {
                for (int types : new int[]{1, NORMAL, ANY}) {
                    compare("deleteFilesOlderThanXDays", "l", path, null, days, true, types);
                    compare("deleteFilesOlderThanXDays", null, path, TrueFileFilter.INSTANCE, days, false, types);
                    compare("deleteFilesOlderThanXDays", "l", path, new NameFileFilter(new String[]{"a", "sub", "readonly"}), days, true, types);
                }
            }
        }
        assertSame();
    }

    /** Every file with every other. Uses all processors, as there are thousands of calls. */
    @Test
    public void pairs() throws Exception {
        List<String> destinations = new ArrayList<>(Arrays.asList(PATHS));
        destinations.addAll(Arrays.asList("@/a/sub/x", "@/ab", "@/a/sub/deep"));
        ExecutorService threads = Executors.newFixedThreadPool(Runtime.getRuntime().availableProcessors());
        List<Future<?>> results = new ArrayList<>();
        for (String source : PATHS)
            for (String destination : destinations) results.add(threads.submit(() -> {
                comparePair(source, destination);
                return null;
            }));
        try {
            for (Future<?> result : results) result.get();
        } finally {
            threads.shutdownNow();
        }
        assertSame();
    }

    @Test
    public void exceptionsOfFiltersStopBeforeFilesAreDeleted() throws Exception {
        compare("failing filter", (type, root) -> describe(call(type, root, "deleteFilesOlderThanXDays", "l", "@/a",
            new AbstractFileFilter() {
                @Override
                public boolean accept(File file) {
                    throw new IllegalStateException();
                }
            }, 0, true, NORMAL)));
        assertSame();
    }

    /** The checks that the class had before. They throw if one fails. */
    @Test
    public void ownTests() throws Exception {
        Method method = FileUtilsTests.class.getDeclaredMethod("runTestsInner", String.class);
        method.setAccessible(true);
        method.invoke(null, new File(mBase, "own").getPath());
    }

    private void comparePair(String source, String destination) throws Exception {
        compare("copyFile", "l", source, destination, false);
        compare("moveFile", null, source, destination, true);
        compare("copyOrMoveFile", "l", source, destination, true, false, NORMAL, true, false);
        compare("copyOrMoveFile", "l", source, destination, false, false, NORMAL, false, false);
        compare("createSymlinkFile", "l", source, destination);
        compare("createSymlinkFile", "l", source, destination, false, true, false);
        // Both wait for someone to write into the pipe.
        if (!source.equals("@/fifo")) compare("copyOrMoveFile", "l", source, destination, false, false, ANY, true, false);
    }

    @Test
    public void otherPairs() throws Exception {
        for (String source : new String[]{null, "", "@/a", "@/file"}) {
            for (String destination : new String[]{null, "", "@/new"}) {
                compare("copyRegularFile", "l", source, destination, false);
                compare("moveRegularFile", "l", source, destination, false);
                compare("copyDirectoryFile", "l", source, destination, false);
                compare("moveDirectoryFile", "l", source, destination, false);
                compare("copySymlinkFile", "l", source, destination, false);
                compare("moveSymlinkFile", "l", source, destination, false);
                compare("createSymlinkFile", source, destination);
            }
        }
        // Relative targets
        for (String target : new String[]{"file", "../b", "./x", "a/f1", ".."})
            for (String destination : new String[]{"@/a/new", "@/link", "@/file"})
                compare("createSymlinkFile", "l", target, destination, false, true, false);
        // To another filesystem or a place that is not writable
        for (String source : new String[]{"@/a", "@/file", "@/link"}) {
            for (String destination : new String[]{"/proc/new", "/data/new", "/system/new", "/dev/null"}) {
                compare("copyFile", "l", source, destination, false);
                compare("moveFile", "l", source, destination, false);
            }
        }
        assertSame();
    }

    /** Android 7 and lower copied regular files with another library. */
    @Test
    public void copiesBeforeAndroid8() throws Exception {
        for (String source : new String[]{"@/file", "@/file2", "@/exec", "@/a/f1", "@/اسم 😀"}) {
            for (String destination : new String[]{"@/new", "@/missing/new", "@/exec", "@/b/new"}) {
                compare("copy before Android 8: " + source + " " + destination, (type, root) -> {
                    if (type == OriginalFileUtils.class) {
                        OriginalFileUtils.legacy = true;
                        String result = describe(call(type, root, "copyFile", "l", source, destination, false));
                        OriginalFileUtils.legacy = false;
                        return result;
                    }
                    return describe(com.termux.shared.jni.FilesJni.toError(com.termux.shared.jni.FilesJni.copyOrMove("l",
                        source.replace("@", root.getPath()), destination.replace("@", root.getPath()), false, false, NORMAL, true, true, true)));
                });
            }
        }
        assertSame();
    }

    @Test
    public void texts() throws Exception {
        for (String path : PATHS) {
            for (boolean flag : new boolean[]{false, true}) {
                compare("read " + path, (type, root) -> {
                    StringBuilder text = new StringBuilder("<");
                    Object error = call(type, root, "readTextFromFile", "l", path, StandardCharsets.UTF_8, text, flag);
                    return describe(error) + text;
                });
                compare("writeTextToFile", "l", path, StandardCharsets.UTF_8, "نص\r\n😀", flag);
                compare("writeTextToFile", null, path, null, null, flag);
            }
            compare("writeSerializableObjectToFile", "l", path, "text");
            compare("read object " + path, (type, root) -> {
                Object result = call(type, root, "readSerializableObjectFromFile", "l", path, String.class, true);
                return describe(result.getClass().getField("error").get(result)) + result.getClass().getField("serializableObject").get(result);
            });
        }
        assertSame();
    }

    @Test
    public void typesOfFiles() {
        for (int flags = -1; flags < 256; flags++)
            assertEquals(OriginalFileTypes.convertFileTypeFlagsToNamesString(flags), FileTypes.convertFileTypeFlagsToNamesString(flags));
    }

    @Test
    public void names() throws Exception {
        for (String name : new String[]{null, "", "a b/c:d", "A?\tÉ\n|", "نص 😀"})
            for (boolean whitespace : new boolean[]{false, true})
                for (boolean lower : new boolean[]{false, true})
                    compareQuery(mBase, "sanitizeFileName", name, whitespace, lower);
        for (String text : new String[]{null, "", "rwx", "---", "rw", "xwr", "r-x\n"}) compareQuery(mBase, "isValidPermissionString", text);
        assertSame();
    }

    /** The messages of an operation, in order, are part of what users send in reports. */
    @Test
    public void logMessages() throws Exception {
        int level = Logger.getLogLevel();
        List<List<String>> logs = new ArrayList<>();
        try {
            Logger.setLogLevel(null, Logger.LOG_LEVEL_VERBOSE);
            for (Class<?> type : new Class<?>[]{OriginalFileUtils.class, FileUtils.class}) {
                File root = new File(mBase, type == FileUtils.class ? "rs" : "ja");
                assertTrue(root.mkdir());
                createFiles(root);
                String marker = "start " + type.getName() + System.nanoTime();
                Logger.logError(marker);
                call(type, root, "createRegularFile", "l", "@/x/y/z", "r-x", true, false);
                call(type, root, "copyFile", "l", "@/a", "@/c", false);
                call(type, root, "moveFile", "", "@/c", "@/d", false);
                call(type, root, "moveFile", "l", "@/a", "@/a/sub/x", false);
                call(type, root, "moveFile", "l", "@/file", "@/missing/file", false);
                call(type, root, "createSymlinkFile", "l", "file", "@/link");
                call(type, root, "deleteFile", "l", "@/socket", false, true, NORMAL);
                call(type, root, "clearDirectory", "@/b");
                call(type, root, "deleteFilesOlderThanXDays", "l", "@/d", TrueFileFilter.INSTANCE, 1, true, NORMAL);
                call(type, root, "setFilePermissions", "@/exec", "---");
                call(type, root, "setMissingFilePermissions", "l", "@/secret", "rwx");
                call(type, root, "setFilePermissions", "@/exec", "bad");
                call(type, root, "checkMissingFilePermissions", "@/exec", "bad", true);
                call(type, root, "getFileType", "@/closed/f", false);
                call(type, root, "getFileType", "@/loop", true);
                call(type, root, "getFileType", "@/missing", true);
                logs.add(readLog(marker, root));
            }
        } finally {
            Logger.setLogLevel(null, level);
        }
        assertTrue("Only " + logs.get(0), logs.get(0).size() > 40);
        assertEquals(String.join("\n", logs.get(0)), String.join("\n", logs.get(1)));
    }

    private static List<String> readLog(String marker, File root) throws Exception {
        Process process = new ProcessBuilder("logcat", "-d", "-v", "tag", "--pid", String.valueOf(android.os.Process.myPid())).start();
        List<String> lines = new ArrayList<>();
        boolean started = false;
        try (BufferedReader reader = new BufferedReader(new InputStreamReader(process.getInputStream()))) {
            String line;
            while ((line = reader.readLine()) != null) {
                if (line.contains(marker)) started = true;
                else if (started && line.contains(Logger.getDefaultLogTag())) lines.add(line.replace(root.getPath(), "@"));
            }
        }
        return lines;
    }

}
