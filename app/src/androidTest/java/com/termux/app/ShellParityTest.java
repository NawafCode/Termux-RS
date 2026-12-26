package com.termux.app;

import static org.junit.Assert.assertArrayEquals;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import android.content.Context;
import android.system.Os;
import android.system.OsConstants;

import androidx.test.ext.junit.runners.AndroidJUnit4;
import androidx.test.platform.app.InstrumentationRegistry;

import com.termux.app.original.OriginalAppShell;
import com.termux.app.original.OriginalResultSender;
import com.termux.app.original.OriginalShellEnvironmentUtils;
import com.termux.app.original.OriginalTermuxShellUtils;
import com.termux.shared.errors.Error;
import com.termux.shared.logger.Logger;
import com.termux.shared.shell.NativeProcess;
import com.termux.shared.shell.command.ExecutionCommand;
import com.termux.shared.shell.command.environment.AndroidShellEnvironment;
import com.termux.shared.shell.command.environment.ShellEnvironmentUtils;
import com.termux.shared.shell.command.environment.ShellEnvironmentVariable;
import com.termux.shared.shell.command.result.ResultConfig;
import com.termux.shared.shell.command.result.ResultData;
import com.termux.shared.shell.command.result.ResultSender;
import com.termux.shared.shell.command.runner.app.AppShell;
import com.termux.shared.termux.shell.TermuxShellUtils;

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
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.HashMap;
import java.util.List;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicInteger;

/**
 * Runs commands and writes their results with the classes that call Rust and with their Java
 * originals, and compares everything a caller can see.
 */
@RunWith(AndroidJUnit4.class)
public class ShellParityTest {

    @Rule
    public final Timeout mTimeout = Timeout.seconds(60);

    private Context mContext;
    private File mBase;
    private final List<String> mDifferences = new ArrayList<>();
    private int mCount;

    @Before
    public void setUp() throws Exception {
        mContext = InstrumentationRegistry.getInstrumentation().getTargetContext();
        mBase = new File(mContext.getCacheDir().getCanonicalFile(), "shell-parity");
        remove(mBase);
        assertTrue(mBase.mkdir());
    }

    @After
    public void tearDown() {
        remove(mBase);
    }

    private static void remove(File file) {
        file.setWritable(true);
        File[] children = file.listFiles();
        if (children != null && !Files.isSymbolicLink(file.toPath())) for (File child : children) remove(child);
        file.delete();
    }

    private void compare(String name, String original, String port) {
        mCount++;
        if (!original.equals(port)) mDifferences.add("--- " + name + "\njava: " + shorten(original) + "\nrust: " + shorten(port));
    }

    private static String shorten(String text) {
        return text.length() > 1200 ? text.substring(0, 1200) + "… " + text.length() + " " + text.hashCode() : text;
    }

    private void assertSame() {
        assertTrue(mCount > 0);
        android.util.Log.i("ShellParityTest", mCount + " calls compared");
        assertTrue(mDifferences.size() + " of " + mCount + " differ:\n" + String.join("\n", mDifferences), mDifferences.isEmpty());
    }

    private File write(String name, String text, int mode) throws Exception {
        File file = new File(mBase, name);
        try (FileOutputStream out = new FileOutputStream(file)) {
            out.write(text.getBytes(StandardCharsets.ISO_8859_1));
        }
        Os.chmod(file.getPath(), mode);
        return file;
    }

    // Commands

    private static ExecutionCommand command(String executable, String[] arguments, String stdin, String directory) {
        return new ExecutionCommand(7, executable, arguments, stdin, directory, ExecutionCommand.Runner.APP_SHELL.getName(), false);
    }

    private static String describe(ExecutionCommand command) {
        StringBuilder text = new StringBuilder();
        text.append(command.resultData.exitCode).append('|').append(command.resultData.stdout).append('|').append(command.resultData.stderr)
            .append('|').append(command.hasExecuted()).append(command.isSuccessful()).append(command.isStateFailed())
            .append(command.mPid > 0).append('|').append(command.shellName).append('|').append(command.commandLabel);
        for (Error error : command.resultData.errorsList) text.append('\n').append(describe(error));
        return text.toString();
    }

    private static String describe(Error error) {
        if (error == null) return "null";
        StringBuilder text = new StringBuilder(error.getType() + " " + error.getCode() + " " + error.getMessage() + " [" + error.getLabel() + "]");
        List<Throwable> throwables;
        try {
            throwables = error.getThrowablesList();
        } catch (NullPointerException e) {
            // Thrown if the error was set without any
            return text.toString();
        }
        for (Throwable throwable : throwables)
            for (Throwable cause = throwable; cause != null; cause = cause.getCause()) text.append(" <- ").append(cause);
        return text.toString();
    }

    private void compareCommand(String executable, String[] arguments, String stdin, String directory) {
        HashMap<String, String> variables = new HashMap<>();
        variables.put("EXTRA", "قيمة =1");
        variables.put("NOT VALID", "x");
        ExecutionCommand original = command(executable, arguments, stdin, directory), port = command(executable, arguments, stdin, directory);
        boolean originalStarted = OriginalAppShell.execute(mContext, original, null, new AndroidShellEnvironment(), variables, true) != null;
        boolean portStarted = AppShell.execute(mContext, port, null, new AndroidShellEnvironment(), variables, true) != null;
        compare(executable + Arrays.toString(arguments), originalStarted + describe(original), portStarted + describe(port));
    }

    private void compareScript(String script, String stdin) {
        compareCommand("/system/bin/sh", new String[]{"-c", script}, stdin, "/");
    }

    @Test
    public void scripts() {
        for (String script : new String[]{
            "echo out; echo err >&2; exit 3", "true", "printf 'no newline'", "printf '\\n\\n'", "printf 'a\\r\\nb\\rc\\r\\r\\nd\\n\\re\\r'",
            "printf '\\377\\303\\n\\303\\251\\355\\240\\200x\\360\\237\\230\\200\\360\\237\\n\\0z\\342\\202'",
            "env | sort", "pwd; echo $PWD; umask", "echo نص 😀", "kill -9 $$", "kill -15 $$", "exit 255",
            "grep -E 'Sig(Blk|Ign|Cgt)' /proc/self/status", "ls /proc/self/fd | wc -l", "exec 2>&1; echo a; echo b >&2",
            // More than fits into a pipe, on both streams
            "i=0; while [ $i -lt 9000 ]; do echo line $i; echo error $i >&2; i=$((i+1)); done", "head -c 500000 /dev/zero | tr '\\0' 'x'",
            // Leaves a program behind that still writes
            "(sleep 0.3; echo late) & echo first", "exec >&-; sleep 0.1; echo x >&2", "exec 2>&- >&-; sleep 0.1; exit 5"})
            compareScript(script, null);
        assertSame();
    }

    @Test
    public void input() {
        String large = String.join("\n", Collections.nCopies(40_000, "0123456789 نص"));
        for (String script : new String[]{"cat", "read a; echo $a", "exit 3", "head -n 1; exit 0", "cat >/dev/null; echo done", "exec <&-; sleep 0.1; echo closed", "sh"})
            for (String stdin : new String[]{"echo one", "echo a\necho b\n", " ", large}) compareScript(script, stdin);
        assertSame();
    }

    @Test
    public void commandsThatDoNotStart() throws Exception {
        String script = write("script", "echo script $0 $1\n", 0700).getPath();
        String[] executables = {null, "", "/missing", "missing-program", "sh", "ls", "/system", script, write("not-executable", "echo\n", 0600).getPath(),
            write("shebang", "#!/system/bin/sh -e\necho shebang $1\n", 0700).getPath(), write("bad-shebang", "#!/missing/sh\n", 0700).getPath(),
            write("empty", "", 0700).getPath(), "/system/bin/sh/x", "/system/bin/toybox"};
        for (String executable : executables)
            for (String directory : new String[]{null, "", "/", "/missing", "/system/bin/sh", mBase.getPath() + "//", "."})
                compareCommand(executable, new String[]{"-1", "a b"}, null, directory);
        compareCommand("/system/bin/echo", null, null, "/");
        compareCommand("/system/bin/echo", new String[]{"", "نص", "a\0b"}, null, "/");
        compareCommand("/system/bin/echo", new String[]{"", "نص", "\"q\" $x"}, null, "/");
        assertSame();
    }

    /** A command without input that waits for some, until it is killed or its input is closed. */
    @Test
    public void runningCommands() throws Exception {
        List<String> results = new ArrayList<>();
        for (boolean isOriginal : new boolean[]{true, false}) {
            StringBuilder text = new StringBuilder();
            for (String action : new String[]{"SIGKILL", "destroy", "write"}) {
                ExecutionCommand command = command("/system/bin/sh", new String[]{"-c", "echo started; cat; echo end"}, null, "/");
                CountDownLatch exited = new CountDownLatch(1);
                Process process;
                Runnable signal;
                if (isOriginal) {
                    OriginalAppShell shell = OriginalAppShell.execute(mContext, command, s -> exited.countDown(), new AndroidShellEnvironment(), null, false);
                    process = shell.getProcess();
                    signal = shell::kill;
                } else {
                    AppShell shell = AppShell.execute(mContext, command, s -> exited.countDown(), new AndroidShellEnvironment(), null, false);
                    process = shell.getProcess();
                    signal = shell::kill;
                }
                while (command.resultData.stdout.length() == 0) Thread.sleep(10);
                assertEquals(command.mPid, com.termux.shared.shell.ShellUtils.getPid(process));
                boolean isRunning;
                try {
                    process.exitValue();
                    isRunning = false;
                } catch (IllegalThreadStateException e) {
                    isRunning = true;
                }
                switch (action) {
                    case "SIGKILL": signal.run(); break;
                    case "destroy": process.destroy(); break;
                    case "write":
                        process.getOutputStream().write("typed\n".getBytes());
                        process.getOutputStream().close();
                        break;
                }
                boolean reported = exited.await(700, TimeUnit.MILLISECONDS);
                // Shows whether the command was stopped at all
                boolean stopped = !new File("/proc/" + command.mPid).exists();
                text.append(action).append(' ').append(isRunning).append(reported).append(stopped).append(' ').append(describe(command)).append('\n');
                if (!stopped) Os.kill(command.mPid, 9);
                text.append(process.waitFor()).append('\n');
            }
            results.add(text.toString());
        }
        compare("running commands", results.get(0), results.get(1));
        android.util.Log.i("ShellParityTest", results.get(1));
        assertSame();
    }

    /** The Java original marked the command as failed, but left it running. */
    @Test
    public void killIfExecutingStopsTheCommand() throws Exception {
        for (boolean processResult : new boolean[]{true, false}) {
            ExecutionCommand command = command("/system/bin/sh", new String[]{"-c", "echo started; cat; echo end"}, null, "/");
            AtomicInteger results = new AtomicInteger();
            AppShell shell = AppShell.execute(mContext, command, s -> results.incrementAndGet(), new AndroidShellEnvironment(), null, false);
            while (command.resultData.stdout.length() == 0) Thread.sleep(10);

            shell.killIfExecuting(mContext, processResult);
            assertEquals(137, shell.getProcess().waitFor());
            assertFalse(new File("/proc/" + command.mPid).exists());
            shell.killIfExecuting(mContext, processResult);
            // Time for a second report, which must not come
            Thread.sleep(200);
            assertEquals(processResult ? 1 : 0, results.get());
            assertTrue(command.isStateFailed());
            assertEquals(processResult ? Integer.valueOf(137) : null, command.resultData.exitCode);
            assertEquals("started\n", command.resultData.stdout.toString());
        }
    }

    /** The id of a command that ended can belong to another process. */
    @Test
    public void onlyRunningCommandsAreKilled() throws Exception {
        // What the command leaves behind keeps its output open, so the command counts as executing.
        ExecutionCommand command = command("/system/bin/sh", new String[]{"-c", "echo started; sleep 3 & exit 5"}, null, "/");
        AtomicInteger results = new AtomicInteger();
        AppShell shell = AppShell.execute(mContext, command, s -> results.incrementAndGet(), new AndroidShellEnvironment(), null, false);
        NativeProcess process = (NativeProcess) shell.getProcess();
        assertEquals(5, process.waitFor());
        assertTrue(command.isExecuting());
        assertFalse(new File("/proc/" + command.mPid).exists());

        // Fails with an exception if there is a signal for a process that does not exist
        assertFalse(process.kill(OsConstants.SIGKILL));
        shell.killIfExecuting(mContext, true);
        assertTrue(command.isStateFailed());
        assertEquals(1, results.get());
    }

    @Test
    public void manyCommandsAtOnce() throws Exception {
        int files = new File("/proc/self/fd").list().length;
        List<ExecutionCommand> commands = new ArrayList<>();
        CountDownLatch exited = new CountDownLatch(60);
        for (int i = 0; i < 60; i++) {
            ExecutionCommand command = command("/system/bin/sh", new String[]{"-c", "read a; sleep 0.0" + i % 10 + "; echo $a; exit " + i}, "input " + i, "/");
            commands.add(command);
            AppShell.execute(mContext, command, s -> exited.countDown(), new AndroidShellEnvironment(), null, false);
        }
        assertTrue(exited.await(30, TimeUnit.SECONDS));
        for (int i = 0; i < 60; i++) {
            assertEquals("input " + i + "\n", commands.get(i).resultData.stdout.toString());
            assertEquals(Integer.valueOf(i), commands.get(i).resultData.exitCode);
        }
        Thread.sleep(200);
        System.gc();
        int left = new File("/proc/self/fd").list().length;
        assertTrue(files + " files before, " + left + " after", left <= files + 10);
    }

    // Results

    private String send(boolean isOriginal, File directory, ResultConfig config, ResultData data) throws Exception {
        assertTrue(directory.mkdir());
        write(directory.getName() + "/old", "old content", 0600);
        config.resultDirectoryPath = config.resultDirectoryPath.replace("@", directory.getPath());
        if (config.resultDirectoryAllowedParentPath != null) config.resultDirectoryAllowedParentPath = directory.getPath();
        Error error = isOriginal ? OriginalResultSender.sendCommandResultData(mContext, null, "l", config, data, true)
            : ResultSender.sendCommandResultData(mContext, null, "l", config, data, true);
        StringBuilder text = new StringBuilder(describe(error)).append('\n');
        list(directory, text);
        remove(directory);
        return normalize(text.toString(), directory);
    }

    private static String normalize(String text, File directory) {
        return text.replace(directory.getPath(), "@").replaceAll("\\d{4}-\\d\\d-\\d\\d_\\d\\d\\.\\d\\d\\.\\d\\d\\.\\d{3}", "<time>");
    }

    private static void list(File file, StringBuilder text) throws Exception {
        text.append(file.getPath()).append(' ').append(Integer.toOctalString(Os.lstat(file.getPath()).st_mode));
        File[] children = file.listFiles();
        if (children == null) text.append(" <").append(new String(Files.readAllBytes(file.toPath()), StandardCharsets.UTF_8)).append(">");
        text.append('\n');
        if (children == null) return;
        Arrays.sort(children);
        for (File child : children) list(child, text);
    }

    private static ResultData data(String stdout, String stderr, Integer exitCode, String error) {
        ResultData data = new ResultData();
        data.stdout.append(stdout);
        data.stderr.append(stderr);
        data.exitCode = exitCode;
        if (error != null) {
            data.setStateFailed(3, "first");
            data.setStateFailed(12, error);
        }
        return data;
    }

    @Test
    public void resultFiles() throws Exception {
        Object[][] results = {{"out\n", "", 0, null}, {"out", "", 4, null}, {"", "", null, null}, {"`a` ```b```", "err\n", 0, null}, {"نص 😀\r\n", "%s", 1, "bad `x`"},
            {"", "", null, "error"}, {"half \ud83d", "\ude00", 0, null}, {String.join("", Collections.nCopies(9000, "long ")), "", 0, null}};
        String[] directories = {"@", "@/new/deep", "@/old", "/missing/x", "@//"};
        Object[][] configs = {{true, "file", null, null, null}, {true, "old", null, null, null}, {true, null, null, null, null}, {true, "a/b", null, null, null},
            {true, "file", "%1$s-%3$s", "%5$s %1$d", null}, {true, "file", "%q", "%9$s", null}, {true, "new", null, null, null},
            {false, null, null, null, null}, {false, null, null, null, ".txt"}, {false, null, null, null, "/x"}, {false, null, null, null, ""}};
        int number = 0;
        for (Object[] result : results) for (String directory : directories) for (Object[] config : configs) for (boolean allowed : new boolean[]{false, true}) {
            List<String> texts = new ArrayList<>();
            for (boolean isOriginal : new boolean[]{true, false}) {
                ResultConfig value = new ResultConfig();
                value.resultDirectoryPath = directory;
                value.resultDirectoryAllowedParentPath = allowed ? "@" : null;
                value.resultSingleFile = (Boolean) config[0];
                value.resultFileBasename = (String) config[1];
                value.resultFileOutputFormat = (String) config[2];
                value.resultFileErrorFormat = (String) config[3];
                value.resultFilesSuffix = (String) config[4];
                texts.add(send(isOriginal, new File(mBase, (isOriginal ? "ja" : "rs") + number), value,
                    data((String) result[0], (String) result[1], (Integer) result[2], (String) result[3])));
            }
            number++;
            compare(directory + Arrays.toString(config) + allowed + Arrays.toString(result).substring(0, 10), texts.get(0), texts.get(1));
        }
        assertSame();
    }

    // Environment

    @Test
    public void interpreters() throws Exception {
        List<String> paths = new ArrayList<>(Arrays.asList("/missing", "/system", "/system/bin/sh", "", "//"));
        String[] headers = {"", "ab", "echo hi\n", "#!/bin/sh\n", "#!/usr/bin/env python\n", "#! /bin/bash -e\n", "#!/data/x\n", "#!/bin/sh", "\u007fELF\2\1", "#!/usr/bin/\u00e9 \n", "#!/bin/" + String.join("", Collections.nCopies(300, "x"))};
        for (int i = 0; i < headers.length; i++) paths.add(write("header" + i, headers[i], 0600).getPath());
        paths.add(write("unreadable", "#!/bin/sh\n", 0).getPath());
        for (String path : paths)
            for (String[] arguments : new String[][]{null, {}, {"a", null}})
                assertArrayEquals(path, OriginalTermuxShellUtils.setupShellCommandArguments(path, arguments), TermuxShellUtils.setupShellCommandArguments(path, arguments));
    }

    @Test
    public void environmentFiles() {
        HashMap<String, String> variables = new HashMap<>(System.getenv());
        String[][] others = {{"A", "\"`\\$x"}, {"B", ""}, {"C D", "x"}, {"1", "x"}, {"", "x"}, {"Z\n", "x"}, {"_", "نص 😀\n"}, {"N", null}, {"M", "a\0b"}};
        for (String[] variable : others) variables.put(variable[0], variable[1]);
        assertEquals(OriginalShellEnvironmentUtils.convertEnvironmentToDotEnvFile(variables), ShellEnvironmentUtils.convertEnvironmentToDotEnvFile(variables));
        assertEquals(OriginalShellEnvironmentUtils.convertEnvironmentToEnviron(variables), ShellEnvironmentUtils.convertEnvironmentToEnviron(variables));
        List<ShellEnvironmentVariable> escaped = new ArrayList<>(Arrays.asList(new ShellEnvironmentVariable("B", "$A", true), new ShellEnvironmentVariable("A", "$B")));
        assertEquals(OriginalShellEnvironmentUtils.convertEnvironmentToDotEnvFile(new ArrayList<>(escaped)), ShellEnvironmentUtils.convertEnvironmentToDotEnvFile(escaped));
        assertEquals(OriginalShellEnvironmentUtils.isValidEnvironmentVariableName(null), ShellEnvironmentUtils.isValidEnvironmentVariableName(null));
    }

    // Log

    @Test
    public void logMessages() throws Exception {
        int level = Logger.getLogLevel();
        List<List<String>> logs = new ArrayList<>();
        try {
            Logger.setLogLevel(null, Logger.LOG_LEVEL_VERBOSE);
            for (boolean isOriginal : new boolean[]{true, false}) {
                String marker = "start " + System.nanoTime();
                Logger.logError(marker);
                ExecutionCommand command = command("/system/bin/sh", new String[]{"-c", "echo one; echo; echo two; exit 2"}, "input", "/");
                if (isOriginal) OriginalAppShell.execute(mContext, command, null, new AndroidShellEnvironment(), null, true);
                else AppShell.execute(mContext, command, null, new AndroidShellEnvironment(), null, true);
                for (boolean single : new boolean[]{true, false}) {
                    ResultConfig config = new ResultConfig();
                    config.resultDirectoryPath = "@";
                    config.resultSingleFile = single;
                    config.resultFileBasename = "name";
                    send(isOriginal, new File(mBase, (isOriginal ? "ja" : "rs")), config, data(String.join("", Collections.nCopies(5000, "a")), "e", 1, "bad"));
                }
                logs.add(readLog(marker, new File(mBase, isOriginal ? "ja" : "rs"), command.mPid));
            }
        } finally {
            Logger.setLogLevel(null, level);
        }
        assertTrue("Only " + logs.get(0), logs.get(0).size() > 40);
        assertEquals(String.join("\n", logs.get(0)), String.join("\n", logs.get(1)));
    }

    /** Reads the log without the lines of the class that the port does not use. */
    private static List<String> readLog(String marker, File root, int pid) throws Exception {
        Process process = new ProcessBuilder("logcat", "-d", "-v", "tag", "--pid", String.valueOf(android.os.Process.myPid())).start();
        List<String> lines = new ArrayList<>();
        boolean started = false;
        try (BufferedReader reader = new BufferedReader(new InputStreamReader(process.getInputStream()))) {
            String line;
            while ((line = reader.readLine()) != null) {
                if (line.contains(marker)) started = true;
                else if (started && line.contains(Logger.getDefaultLogTag()) && !line.contains("Using custom log level"))
                    lines.add(normalize(line, root).replace(String.valueOf(pid), "<pid>").replace("OriginalAppShell", "AppShell").replace("OriginalResultSender", "ResultSender"));
            }
        }
        return lines;
    }

}
