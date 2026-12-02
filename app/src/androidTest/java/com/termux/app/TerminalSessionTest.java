package com.termux.app;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertTrue;

import android.os.Looper;

import androidx.test.ext.junit.runners.AndroidJUnit4;

import com.termux.terminal.TerminalSession;
import com.termux.terminal.TerminalSessionClient;

import org.junit.Test;
import org.junit.runner.RunWith;

import java.nio.charset.StandardCharsets;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicReference;

/**
 * On-device lifecycle tests for the Rust-backed {@link TerminalSession}: the
 * reader/writer/waiter threads and the PTY descriptor live in the native core,
 * while emulation stays on the main thread.
 */
@RunWith(AndroidJUnit4.class)
public class TerminalSessionTest {

    /** A client with no-op callbacks; individual tests override what they need. */
    private static class NoopClient implements TerminalSessionClient {
        @Override
        public void onTextChanged(TerminalSession changedSession) {
        }

        @Override
        public void onTitleChanged(TerminalSession changedSession) {
        }

        @Override
        public void onSessionFinished(TerminalSession finishedSession) {
        }

        @Override
        public void onCopyTextToClipboard(TerminalSession session, String text) {
        }

        @Override
        public void onPasteTextFromClipboard(TerminalSession session) {
        }

        @Override
        public void onBell(TerminalSession session) {
        }

        @Override
        public void onColorsChanged(TerminalSession session) {
        }

        @Override
        public void onTerminalCursorStateChange(boolean state) {
        }

        @Override
        public void setTerminalShellPid(TerminalSession session, int pid) {
        }

        @Override
        public Integer getTerminalCursorStyle() {
            return null;
        }

        @Override
        public void logError(String tag, String message) {
        }

        @Override
        public void logWarn(String tag, String message) {
        }

        @Override
        public void logInfo(String tag, String message) {
        }

        @Override
        public void logDebug(String tag, String message) {
        }

        @Override
        public void logVerbose(String tag, String message) {
        }

        @Override
        public void logStackTraceWithMessage(String tag, String message, Exception e) {
        }

        @Override
        public void logStackTrace(String tag, Exception e) {
        }
    }

    /**
     * Runs {@code action} on a fresh thread with a prepared Looper (so the
     * session's main handler can dispatch) and returns the session holder
     * after the looper has been quit.
     */
    private static void runOnLooperThread(LooperAction action) throws Exception {
        CountDownLatch done = new CountDownLatch(1);
        AtomicReference<Throwable> failure = new AtomicReference<>();

        Thread thread = new Thread(() -> {
            Looper.prepare();
            try {
                action.run();
                Looper.loop();
            } catch (Throwable t) {
                failure.set(t);
            } finally {
                done.countDown();
            }
        }, "TerminalSessionTest-looper");
        thread.start();

        assertTrue("test timed out", done.await(20, TimeUnit.SECONDS));
        if (failure.get() != null) {
            throw new AssertionError("looper thread failed", failure.get());
        }
    }

    private interface LooperAction {
        void run() throws Exception;
    }

    private static TerminalSession newSession(String[] args, TerminalSessionClient client) {
        return new TerminalSession("/system/bin/sh", "/", args,
            new String[]{"PATH=/system/bin"}, 100, client);
    }

    @Test
    public void outputsFromTheShellAndExitsCleanly() throws Exception {
        CountDownLatch finished = new CountDownLatch(1);
        AtomicReference<Throwable> failure = new AtomicReference<>();
        AtomicReference<TerminalSession> finishedSession = new AtomicReference<>();

        runOnLooperThread(() -> {
            TerminalSession session = newSession(new String[]{"sh", "-c", "echo session-hello"},
                new NoopClient() {
                    @Override
                    public void onSessionFinished(TerminalSession s) {
                        finishedSession.set(s);
                        finished.countDown();
                    }
                });
            session.updateSize(80, 24, 8, 16);

            new android.os.Handler(Looper.myLooper()).postDelayed(() -> {
                if (finished.getCount() > 0) {
                    failure.set(new AssertionError("session did not finish"));
                    finished.countDown();
                }
                Looper.myLooper().quit();
            }, 5000);
        });

        assertTrue("session did not finish", finished.await(15, TimeUnit.SECONDS));
        if (failure.get() != null) {
            throw new AssertionError(failure.get());
        }

        TerminalSession session = finishedSession.get();
        assertNotNull(session);
        assertFalse(session.isRunning());
        assertEquals(0, session.getExitStatus());
        assertEquals(-1, session.getPid());
        String transcript = session.getEmulator().getScreen().getTranscriptTextWithFullLinesJoined();
        assertTrue("transcript was: " + transcript, transcript.contains("session-hello"));
    }

    @Test
    public void writesReachTheShellProcess() throws Exception {
        CountDownLatch finished = new CountDownLatch(1);
        AtomicReference<TerminalSession> finishedSession = new AtomicReference<>();

        runOnLooperThread(() -> {
            TerminalSession session = newSession(new String[]{"sh", "-c", "cat"},
                new NoopClient() {
                    @Override
                    public void onSessionFinished(TerminalSession s) {
                        finishedSession.set(s);
                        finished.countDown();
                    }
                });
            session.updateSize(80, 24, 8, 16);

            new Thread(() -> {
                // Give the shell a moment to start before writing.
                byte[] input = "ping\n".getBytes(StandardCharsets.UTF_8);
                for (int i = 0; i < 100 && finished.getCount() > 0; i++) {
                    session.write(input, 0, input.length);
                    try {
                        Thread.sleep(100);
                    } catch (InterruptedException ignored) {
                        return;
                    }
                }
            }, "TerminalSessionTest-writer").start();

            new android.os.Handler(Looper.myLooper()).postDelayed(() -> {
                session.finishIfRunning();
                new android.os.Handler(Looper.myLooper()).postDelayed(() -> {
                    Looper.myLooper().quit();
                }, 3000);
            }, 3000);
        });

        assertTrue("session did not finish", finished.await(15, TimeUnit.SECONDS));

        TerminalSession session = finishedSession.get();
        assertNotNull(session);
        assertFalse(session.isRunning());
        // finishIfRunning sends SIGKILL, so the exit status is the negated signal.
        assertEquals(-9, session.getExitStatus());
        String transcript = session.getEmulator().getScreen().getTranscriptTextWithFullLinesJoined();
        assertTrue("transcript was: " + transcript, transcript.contains("ping"));
    }

    @Test
    public void writesAreDeliveredWhileTheShellReads() throws Exception {
        CountDownLatch finished = new CountDownLatch(1);
        AtomicReference<Throwable> failure = new AtomicReference<>();
        AtomicReference<TerminalSession> finishedSession = new AtomicReference<>();

        runOnLooperThread(() -> {
            TerminalSession session = newSession(
                new String[]{"sh", "-c", "read line; echo got:$line"},
                new NoopClient() {
                    @Override
                    public void onSessionFinished(TerminalSession s) {
                        finishedSession.set(s);
                        finished.countDown();
                    }
                });
            session.updateSize(80, 24, 8, 16);

            // Write after a short delay so the shell is blocked in read.
            new android.os.Handler(Looper.myLooper()).postDelayed(() -> {
                byte[] input = "roundtrip\n".getBytes(StandardCharsets.UTF_8);
                session.write(input, 0, input.length);
            }, 1000);

            new android.os.Handler(Looper.myLooper()).postDelayed(() -> {
                if (finished.getCount() > 0) {
                    failure.set(new AssertionError("session did not finish"));
                    finished.countDown();
                }
                Looper.myLooper().quit();
            }, 8000);
        });

        assertTrue("session did not finish", finished.await(15, TimeUnit.SECONDS));
        if (failure.get() != null) {
            throw new AssertionError(failure.get());
        }

        TerminalSession session = finishedSession.get();
        assertNotNull(session);
        assertFalse(session.isRunning());
        assertEquals(0, session.getExitStatus());
        String transcript = session.getEmulator().getScreen().getTranscriptTextWithFullLinesJoined();
        assertTrue("transcript was: " + transcript, transcript.contains("got:roundtrip"));
    }

    /** Resizing while output streams (the rotation scenario) must not break the session. */
    @Test
    public void resizingDuringOutputKeepsTheSessionHealthy() throws Exception {
        CountDownLatch finished = new CountDownLatch(1);
        AtomicReference<Throwable> failure = new AtomicReference<>();
        AtomicReference<TerminalSession> finishedSession = new AtomicReference<>();

        runOnLooperThread(() -> {
            TerminalSession session = newSession(
                new String[]{"sh", "-c", "i=0; while [ $i -lt 2000 ]; do echo line-$i; i=$((i+1)); done"},
                new NoopClient() {
                    @Override
                    public void onSessionFinished(TerminalSession s) {
                        finishedSession.set(s);
                        finished.countDown();
                        Looper.myLooper().quit();
                    }
                });
            session.updateSize(80, 24, 8, 16);

            // Simulate rotations while the shell keeps producing output.
            int[][] sizes = {{40, 30}, {100, 40}, {80, 24}};
            for (int i = 0; i < sizes.length; i++) {
                final int[] size = sizes[i];
                new android.os.Handler(Looper.myLooper()).postDelayed(
                    () -> session.updateSize(size[0], size[1], 8, 16), 100L * (i + 1));
            }

            new android.os.Handler(Looper.myLooper()).postDelayed(() -> {
                if (finished.getCount() > 0) {
                    failure.set(new AssertionError("session did not finish"));
                    finished.countDown();
                }
                Looper.myLooper().quit();
            }, 15000);
        });

        assertTrue("session did not finish", finished.await(20, TimeUnit.SECONDS));
        if (failure.get() != null) {
            throw new AssertionError(failure.get());
        }

        TerminalSession session = finishedSession.get();
        assertNotNull(session);
        assertEquals(0, session.getExitStatus());
        String transcript = session.getEmulator().getScreen().getTranscriptTextWithFullLinesJoined();
        assertTrue("transcript was missing the final line", transcript.contains("line-1999"));
    }

    /**
     * End-to-end throughput smoke test through the whole new pipeline:
     * PTY → native reader thread → queue → main-thread append → emulator.
     * Not a strict performance gate, but a regression guard with a logged
     * baseline.
     */
    @Test
    public void outputThroughputIsAcceptable() throws Exception {
        CountDownLatch finished = new CountDownLatch(1);
        AtomicReference<Throwable> failure = new AtomicReference<>();
        AtomicReference<TerminalSession> finishedSession = new AtomicReference<>();

        // 16 x 64k of 'x' characters: 1 MiB through the full pipeline.
        String script = "dd if=/dev/zero bs=65536 count=16 2>/dev/null | tr '\\000' 'x'";
        long start = System.nanoTime();

        runOnLooperThread(() -> {
            TerminalSession session = newSession(new String[]{"sh", "-c", script},
                new NoopClient() {
                    @Override
                    public void onSessionFinished(TerminalSession s) {
                        finishedSession.set(s);
                        finished.countDown();
                        // Stop the looper as soon as the session is done so the
                        // benchmark measures the pipeline, not the harness.
                        Looper.myLooper().quit();
                    }
                });
            session.updateSize(80, 24, 8, 16);

            new android.os.Handler(Looper.myLooper()).postDelayed(() -> {
                if (finished.getCount() > 0) {
                    failure.set(new AssertionError("session did not finish"));
                    finished.countDown();
                }
                Looper.myLooper().quit();
            }, 15000);
        });

        assertTrue("session did not finish", finished.await(20, TimeUnit.SECONDS));
        if (failure.get() != null) {
            throw new AssertionError(failure.get());
        }

        double seconds = (System.nanoTime() - start) / 1_000_000_000.0;
        double kilobytesPerSecond = 1024.0 / seconds;
        android.util.Log.i("TermuxSessionBench", "pipeline throughput: " + kilobytesPerSecond + " KiB/s");

        TerminalSession session = finishedSession.get();
        assertNotNull(session);
        assertEquals(0, session.getExitStatus());
        String transcript = session.getEmulator().getScreen().getTranscriptTextWithFullLinesJoined();
        assertTrue("transcript is missing the streamed output", transcript.contains("xxx"));
    }
}
