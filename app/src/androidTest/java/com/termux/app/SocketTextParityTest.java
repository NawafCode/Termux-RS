package com.termux.app;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertTrue;

import android.content.Context;
import android.net.LocalSocket;
import android.net.LocalSocketAddress;

import androidx.annotation.NonNull;
import androidx.test.ext.junit.runners.AndroidJUnit4;
import androidx.test.platform.app.InstrumentationRegistry;

import com.termux.app.original.OriginalLocalClientSocket;
import com.termux.shared.errors.Error;
import com.termux.shared.net.socket.local.LocalClientSocket;
import com.termux.shared.net.socket.local.LocalSocketManager;
import com.termux.shared.net.socket.local.LocalSocketManagerClientBase;
import com.termux.shared.net.socket.local.LocalSocketRunConfig;
import com.termux.shared.shell.am.AmSocketServer;
import com.termux.shared.shell.am.AmSocketServerRunConfig;

import org.junit.Rule;
import org.junit.Test;
import org.junit.rules.Timeout;
import org.junit.runner.RunWith;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.List;
import java.util.Random;
import java.util.concurrent.ArrayBlockingQueue;
import java.util.concurrent.BlockingQueue;
import java.util.concurrent.TimeUnit;

/** Exchanges text over a real server socket with Rust and with the Java original. */
@RunWith(AndroidJUnit4.class)
public class SocketTextParityTest {

    private static final String TITLE = "Parity";

    @Rule
    public final Timeout mTimeout = Timeout.seconds(60);

    private final Context mContext = InstrumentationRegistry.getInstrumentation().getTargetContext();

    private interface Peer {
        void run(LocalSocket socket) throws Exception;
    }

    private interface Exchange {
        String run(LocalClientSocket socket) throws Exception;
    }

    /** Connects {@code peer} to a server that handles the client with {@code exchange}. */
    private String exchange(int timeout, long deadline, Peer peer, Exchange exchange) throws Exception {
        File file = new File(mContext.getCacheDir(), "parity.sock");
        BlockingQueue<String> results = new ArrayBlockingQueue<>(1);
        LocalSocketRunConfig config = new LocalSocketRunConfig(TITLE, file.getPath(), new LocalSocketManagerClientBase() {
            @Override
            protected String getLogTag() {
                return "SocketTextParityTest";
            }

            @Override
            public void onClientAccepted(@NonNull LocalSocketManager manager, @NonNull LocalClientSocket socket) {
                String result;
                try {
                    result = exchange.run(socket).replaceAll("fd \\d+", "fd #").replaceAll("Deadline \"\\d+\"", "Deadline #");
                } catch (Throwable t) {
                    result = "thrown " + t;
                }
                socket.closeClientSocket(true);
                results.add(result);
            }
        });
        config.setReceiveTimeout(timeout);
        config.setSendTimeout(timeout);
        config.setDeadline(deadline);
        LocalSocketManager manager = new LocalSocketManager(mContext, config);
        assertEquals(null, manager.start());
        try (LocalSocket socket = new LocalSocket()) {
            socket.connect(new LocalSocketAddress(file.getPath(), LocalSocketAddress.Namespace.FILESYSTEM));
            peer.run(socket);
            return results.poll(20, TimeUnit.SECONDS);
        } finally {
            manager.stop();
        }
    }

    private static String describe(StringBuilder data, Error error) {
        return (error == null ? "success" : error.getType() + " " + error.getCode() + " " + error.getMessage()) + "|" + data.length() + "|" + data;
    }

    private void compareReading(String name, int timeout, long deadline, Peer peer) throws Exception {
        String original = exchange(timeout, deadline, peer, socket -> {
            StringBuilder data = new StringBuilder("before ");
            return describe(data, OriginalLocalClientSocket.readDataOnInputStream(socket, TITLE, data, true));
        });
        String port = exchange(timeout, deadline, peer, socket -> {
            StringBuilder data = new StringBuilder("before ");
            return describe(data, socket.readDataOnInputStream(data, true));
        });
        assertEquals(name, original, port);
    }

    private static byte[] bytes(String text) {
        return text.getBytes(StandardCharsets.ISO_8859_1);
    }

    @Test
    public void reading() throws Exception {
        List<byte[]> texts = new ArrayList<>();
        for (String text : new String[]{"", "start --user 0 -n a/.b", "نص 😀 é", String.join("", Collections.nCopies(5000, "نص😀x"))})
            texts.add(text.getBytes(StandardCharsets.UTF_8));
        for (String text : new String[]{"a\0b", "\0", "\u00c3", "a\u00e2\u0082", "\u00ed\u00a0\u0080x", "\u00c3(\u00f0\u009f\u0098x\u0080", "a\u00ffb", "\u00ffa", "\u00c3\u00ff\u00a9 b\u00ff\u00ff c", "\ufeffx"})
            texts.add(bytes(text));
        // Characters across the border of a window
        for (int length = 8188; length <= 8194; length++) {
            char[] fill = new char[length];
            Arrays.fill(fill, 'a');
            texts.add((new String(fill) + "😀é end").getBytes(StandardCharsets.UTF_8));
            texts.add((new String(fill) + "\0 end").getBytes(StandardCharsets.UTF_8));
        }
        Random random = new Random(7);
        byte[] pieces = bytes("ab\u00c3\u00a9\u00f0\u009f\u0098\u0080\u00e2\u0082\u00ff\u00ed\u00a0\u00f4\u0090");
        for (int i = 0; i < 400; i++) {
            byte[] text = new byte[1 + random.nextInt(60)];
            for (int j = 0; j < text.length; j++) text[j] = pieces[random.nextInt(pieces.length)];
            texts.add(text);
        }
        for (byte[] text : texts) {
            compareReading(Arrays.toString(Arrays.copyOf(text, Math.min(text.length, 80))), 5000, 0, socket -> {
                socket.getOutputStream().write(text);
                socket.shutdownOutput();
            });
        }
    }

    /** The peer keeps its side open. */
    @Test
    public void readingThatEndsLate() throws Exception {
        for (String text : new String[]{"", "abc", "abc\0def", "\u00c3"})
            compareReading("timeout " + text, 200, 0, socket -> socket.getOutputStream().write(bytes(text)));
        compareReading("deadline", 5000, 350, socket -> {
            for (int i = 0; i < 5; i++) {
                Thread.sleep(100);
                try {
                    socket.getOutputStream().write('a');
                } catch (java.io.IOException e) {
                    // The other side stopped
                }
            }
        });
        compareReading("slow", 1000, 0, socket -> {
            for (byte part : "é😀!".getBytes(StandardCharsets.UTF_8)) {
                socket.getOutputStream().write(part);
                Thread.sleep(20);
            }
            socket.shutdownOutput();
        });
    }

    @Test
    public void writing() throws Exception {
        for (String text : new String[]{"", "0\0out\0err", "نص 😀 é", "half \ud83d x", "\ude00", String.join("", Collections.nCopies(20000, "نص😀x"))}) {
            List<String> results = new ArrayList<>();
            for (boolean isOriginal : new boolean[]{true, false}) {
                ByteArrayOutputStream received = new ByteArrayOutputStream();
                String result = exchange(5000, 0, socket -> receive(socket, received), socket -> describe(new StringBuilder(),
                    isOriginal ? OriginalLocalClientSocket.sendDataToOutputStream(socket, TITLE, text, true) : socket.sendDataToOutputStream(text, true)));
                results.add(result + received.toString("UTF-8"));
            }
            assertEquals(results.get(0), results.get(1));
        }
        // Closed by the peer, closed by us, or not read by the peer
        String large = String.join("", Collections.nCopies(1_000_000, "x"));
        for (int i = 0; i < 3; i++) {
            int number = i;
            List<String> results = new ArrayList<>();
            for (boolean isOriginal : new boolean[]{true, false}) {
                results.add(exchange(200, 0, socket -> {
                    if (number == 0) socket.close();
                }, socket -> {
                    if (number == 0) Thread.sleep(100);
                    if (number == 1) socket.closeClientSocket(true);
                    String text = number == 2 ? large : "text";
                    StringBuilder data = new StringBuilder();
                    String sent = describe(data, isOriginal ? OriginalLocalClientSocket.sendDataToOutputStream(socket, TITLE, text, true) : socket.sendDataToOutputStream(text, true));
                    if (number != 1) return sent;
                    return sent + describe(data, isOriginal ? OriginalLocalClientSocket.readDataOnInputStream(socket, TITLE, data, true) : socket.readDataOnInputStream(data, true));
                }));
            }
            assertTrue(results.get(0), results.get(0).startsWith("LocalSocket Error 205 "));
            assertEquals(results.get(0), results.get(1));
        }
    }

    private static void receive(LocalSocket socket, ByteArrayOutputStream received) throws Exception {
        InputStream in = socket.getInputStream();
        byte[] buffer = new byte[4096];
        int length;
        while ((length = in.read(buffer)) > 0) received.write(buffer, 0, length);
    }

    /** What the {@code termux-am} program does. */
    @Test
    public void amCommands() throws Exception {
        File file = new File(mContext.getCacheDir(), "parity-am.sock");
        AmSocketServerRunConfig config = new AmSocketServerRunConfig("Am", file.getPath(), new AmSocketServer.AmSocketServerClient() {
            @Override
            protected String getLogTag() {
                return "SocketTextParityTest";
            }
        });
        LocalSocketManager manager = AmSocketServer.start(mContext, config);
        try {
            assertTrue(am(file, "broadcast -a com.termux.test.NOTHING --es text 'نص 😀'").startsWith("0\0Broadcasting: Intent { act=com.termux.test.NOTHING "));
            assertTrue(am(file, "no-such-command").contains("unknown command 'no-such-command'"));
            assertTrue(am(file, "").startsWith("0\0"));
            // Needs the permission to display over other apps, which the test does not have
            String failure = am(file, "startservice -n com.termux/.none");
            assertTrue(failure.startsWith("1\0\0"));
            // Only one result
            assertEquals(3, failure.split("\0", -1).length);
        } finally {
            manager.stop();
        }
    }

    private static String am(File file, String command) throws Exception {
        try (LocalSocket socket = new LocalSocket()) {
            socket.connect(new LocalSocketAddress(file.getPath(), LocalSocketAddress.Namespace.FILESYSTEM));
            OutputStream out = socket.getOutputStream();
            out.write(command.getBytes(StandardCharsets.UTF_8));
            socket.shutdownOutput();
            ByteArrayOutputStream received = new ByteArrayOutputStream();
            receive(socket, received);
            android.util.Log.i("SocketTextParityTest", received.toString("UTF-8").replace('\0', '|'));
            return received.toString("UTF-8");
        }
    }

}
