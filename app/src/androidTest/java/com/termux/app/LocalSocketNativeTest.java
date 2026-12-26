package com.termux.app;

import static org.junit.Assert.assertArrayEquals;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertTrue;

import android.net.LocalSocket;
import android.net.LocalSocketAddress;
import android.os.Process;

import androidx.annotation.NonNull;
import androidx.test.ext.junit.runners.AndroidJUnit4;
import androidx.test.platform.app.InstrumentationRegistry;

import com.termux.shared.jni.models.JniResult;
import com.termux.shared.net.socket.local.LocalSocketManager;
import com.termux.shared.net.socket.local.LocalSocketRunConfig;
import com.termux.shared.net.socket.local.PeerCred;

import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;

import java.io.File;
import java.io.OutputStream;
import java.lang.reflect.Constructor;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;

/** Exercises the native methods of {@link LocalSocketManager} over a real AF_UNIX socket. */
@RunWith(AndroidJUnit4.class)
public class LocalSocketNativeTest {

    private static final String TITLE = "Test";

    /** Gives access to the name of the library that holds the native methods. */
    private static final class Library extends LocalSocketManager {
        private Library(@NonNull android.content.Context context, @NonNull LocalSocketRunConfig config) {
            super(context, config);
        }

        static void load() {
            System.loadLibrary(LOCAL_SOCKET_LIBRARY);
        }
    }

    private File mSocketFile;
    private int mServerFd = -1;
    private int mClientFd = -1;
    private LocalSocket mPeer;

    @Before
    public void setUp() throws Exception {
        Library.load();
        mSocketFile = new File(InstrumentationRegistry.getInstrumentation().getTargetContext().getCacheDir(), "native-test.sock");
        mSocketFile.delete();

        JniResult server = LocalSocketManager.createServerSocket(TITLE,
            mSocketFile.getAbsolutePath().getBytes(StandardCharsets.UTF_8), 5);
        assertSuccess(server);
        mServerFd = server.intData;

        mPeer = new LocalSocket();
        mPeer.connect(new LocalSocketAddress(mSocketFile.getAbsolutePath(), LocalSocketAddress.Namespace.FILESYSTEM));

        JniResult client = LocalSocketManager.accept(TITLE, mServerFd);
        assertSuccess(client);
        mClientFd = client.intData;
    }

    @After
    public void tearDown() throws Exception {
        if (mPeer != null) mPeer.close();
        if (mClientFd >= 0) LocalSocketManager.closeSocket(TITLE, mClientFd);
        if (mServerFd >= 0) LocalSocketManager.closeSocket(TITLE, mServerFd);
        mSocketFile.delete();
    }

    /** A read filled by several packets must stop at the end of the array and leave the rest queued. */
    @Test
    public void chunkedReadStaysInsideTheArray() throws Exception {
        final byte[] sent = new byte[6000];
        for (int i = 0; i < sent.length; i++) sent[i] = (byte) (i * 31 + (i >> 8));

        Thread writer = new Thread(() -> {
            try {
                OutputStream out = mPeer.getOutputStream();
                for (int i = 0; i < sent.length; i += 1000) {
                    out.write(sent, i, 1000);
                    out.flush();
                    Thread.sleep(30);
                }
            } catch (Exception e) {
                throw new RuntimeException(e);
            }
        });
        writer.start();

        byte[] first = new byte[4500];
        JniResult result = LocalSocketManager.read(TITLE, mClientFd, first, 0);
        assertSuccess(result);
        assertEquals(first.length, result.intData);
        assertArrayEquals(Arrays.copyOfRange(sent, 0, 4500), first);

        byte[] rest = new byte[1500];
        result = LocalSocketManager.read(TITLE, mClientFd, rest, 0);
        writer.join();
        assertSuccess(result);
        assertEquals(rest.length, result.intData);
        assertArrayEquals(Arrays.copyOfRange(sent, 4500, 6000), rest);
    }

    @Test
    public void sendAvailableAndEndOfFile() throws Exception {
        assertSuccess(LocalSocketManager.send(TITLE, mClientFd, "مرحبا".getBytes(StandardCharsets.UTF_8), 0));
        byte[] received = new byte[10];
        assertEquals(received.length, mPeer.getInputStream().read(received));
        assertEquals("مرحبا", new String(received, StandardCharsets.UTF_8));

        mPeer.getOutputStream().write(new byte[]{1, 2, 3});
        mPeer.shutdownOutput();
        assertEquals(3, LocalSocketManager.available(TITLE, mClientFd).intData);
        byte[] data = new byte[8];
        assertEquals(3, LocalSocketManager.read(TITLE, mClientFd, data, 0).intData);
        assertArrayEquals(new byte[]{1, 2, 3, 0, 0, 0, 0, 0}, data);
    }

    @Test
    public void peerCredentialsAreFilled() throws Exception {
        // The constructor is package-private.
        Constructor<PeerCred> constructor = PeerCred.class.getDeclaredConstructor();
        constructor.setAccessible(true);
        PeerCred cred = constructor.newInstance();
        assertSuccess(LocalSocketManager.getPeerCred(TITLE, mClientFd, cred));
        assertEquals(Process.myPid(), cred.pid);
        assertEquals(Process.myUid(), cred.uid);
        assertTrue(cred.cmdline, cred.cmdline.startsWith("com.termux"));
        assertTrue(cred.pname, cred.pname.startsWith("com.termux"));
    }

    @Test
    public void failuresCarryTitleAndErrno() {
        JniResult result = LocalSocketManager.accept("عنوان 😀", 9999);
        assertEquals(-1, result.retval);
        assertEquals(9, result.errno);
        assertEquals("عنوان 😀: acceptNative(): Failed to accept client on fd 9999: Bad file descriptor", result.errmsg);

        result = LocalSocketManager.read(TITLE, mClientFd, new byte[1], 1);
        assertEquals(-1, result.retval);
        assertEquals(0, result.errno);
        assertEquals("Test: readNative(): Deadline \"1\" timeout", result.errmsg);
    }

    private static void assertSuccess(JniResult result) {
        assertEquals(result == null ? "null result" : result.errmsg, 0, result == null ? -1 : result.retval);
    }
}
