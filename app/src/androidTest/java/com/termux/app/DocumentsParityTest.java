package com.termux.app;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertTrue;

import android.database.Cursor;
import android.provider.DocumentsContract.Document;
import android.provider.DocumentsProvider;
import android.system.Os;

import androidx.test.ext.junit.runners.AndroidJUnit4;

import com.termux.app.original.OriginalDocumentsProvider;
import com.termux.filepicker.TermuxDocumentsProvider;
import com.termux.shared.termux.TermuxConstants;

import org.junit.After;
import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.rules.Timeout;
import org.junit.runner.RunWith;

import java.io.File;
import java.nio.file.Files;
import java.util.Arrays;
import java.util.Locale;

/** Asks the documents provider and its Java original for the same files. */
@RunWith(AndroidJUnit4.class)
public class DocumentsParityTest {

    @Rule
    public final Timeout mTimeout = Timeout.seconds(60);

    private final DocumentsProvider mOriginal = new OriginalDocumentsProvider();
    private final DocumentsProvider mPort = new TermuxDocumentsProvider();
    private final Locale mLocale = Locale.getDefault();
    private File mBase;
    private int mCount;

    private interface Call {
        Object run(DocumentsProvider provider) throws Exception;
    }

    @Before
    public void setUp() throws Exception {
        mBase = new File(TermuxConstants.TERMUX_HOME_DIR, "documents-parity");
        remove(mBase);
        assertTrue(mBase.mkdirs());
        for (String directory : new String[]{"sub/deep", "empty", "locked", "read-only", "image.png.d", "many"}) assertTrue(new File(mBase, directory).mkdirs());
        for (String file : new String[]{"a.txt", "A.TXT", "photo.PNG", "sub/photo.jpeg", "no-extension", ".hidden", "dot.", "نص 😀.pdf", "sub/deep/İstanbul Iı.txt", "ΣΑΣ.html",
            "read-only/file.gif", "x (2)", "x"}) Files.write(new File(mBase, file).toPath(), file.getBytes());
        for (int i = 0; i < 70; i++) Files.write(new File(mBase, "many/match" + i).toPath(), new byte[i]);
        assertTrue(new File(mBase, "a.txt").setLastModified(1_234_567_891_234L));
        Os.symlink("a.txt", new File(mBase, "link.webp").getPath());
        Os.symlink("missing", new File(mBase, "broken").getPath());
        Os.symlink("loop", new File(mBase, "loop").getPath());
        Os.symlink("/system/etc", new File(mBase, "outside").getPath());
        Os.symlink("sub", new File(mBase, "inside").getPath());
        Os.chmod(new File(mBase, "no-extension").getPath(), 0400);
        Os.chmod(new File(mBase, "read-only").getPath(), 0500);
        Os.chmod(new File(mBase, "locked").getPath(), 0);
    }

    @After
    public void tearDown() throws Exception {
        Locale.setDefault(mLocale);
        remove(mBase);
    }

    private static void remove(File file) throws Exception {
        if (!Files.isSymbolicLink(file.toPath()) && file.isDirectory()) {
            Os.chmod(file.getPath(), 0700);
            for (File child : file.listFiles()) remove(child);
        }
        file.delete();
    }

    private static String describe(DocumentsProvider provider, Call call) {
        Object result;
        try {
            result = call.run(provider);
        } catch (NullPointerException e) {
            // Its message names the variable
            return "NullPointerException";
        } catch (Exception e) {
            return e.toString();
        }
        if (!(result instanceof Cursor)) return String.valueOf(result);
        Cursor cursor = (Cursor) result;
        StringBuilder text = new StringBuilder(Arrays.toString(cursor.getColumnNames()));
        while (cursor.moveToNext()) {
            text.append('\n');
            for (int i = 0; i < cursor.getColumnCount(); i++) text.append(cursor.getType(i)).append(' ').append(cursor.getString(i)).append(" | ");
        }
        return text.toString();
    }

    private String compare(Call call) {
        mCount++;
        String original = describe(mOriginal, call);
        assertEquals(original, describe(mPort, call));
        return original;
    }

    private String[] ids() {
        return new String[]{mBase.getPath(), mBase + "/", mBase + "//sub", mBase + "/a.txt", mBase + "/A.TXT", mBase + "/photo.PNG", mBase + "/no-extension", mBase + "/.hidden", mBase + "/dot.",
            mBase + "/نص 😀.pdf", mBase + "/link.webp", mBase + "/broken", mBase + "/loop", mBase + "/outside", mBase + "/inside", mBase + "/locked", mBase + "/locked/x", mBase + "/read-only",
            mBase + "/read-only/file.gif", mBase + "/image.png.d", mBase + "/many", mBase + "/empty", mBase + "/missing", mBase + "/a.txt/x", "", "relative", "/system", "/system/bin/sh"};
    }

    @Test
    public void queries() throws Exception {
        String[] projection = {Document.COLUMN_ICON, Document.COLUMN_SIZE, "unknown"};
        for (String id : ids()) {
            for (String[] columns : new String[][]{null, projection}) {
                compare(provider -> provider.queryDocument(id, columns));
                compare(provider -> provider.queryChildDocuments(id, columns, (String) null));
            }
            compare(provider -> provider.getDocumentType(id));
            compare(provider -> provider.isChildDocument(mBase.getPath(), id));
        }
        String children = compare(provider -> provider.queryChildDocuments(mBase.getPath(), null, (String) null));
        assertTrue(children, children.split("\n").length > 20);
        android.util.Log.i("DocumentsParityTest", mCount + " calls compared");
    }

    @Test
    public void searches() throws Exception {
        compare(provider -> provider.querySearchDocuments(mBase.getPath(), "photo", null));
        // A directory that cannot be read ends every search
        assertEquals("NullPointerException", compare(provider -> provider.querySearchDocuments(mBase.getPath(), "nothing", null)));
        Os.chmod(new File(mBase, "locked").getPath(), 0700);
        for (String language : new String[]{"en", "ar", "tr", "lt"}) {
            Locale.setDefault(new Locale(language));
            for (String query : new String[]{"photo", "PHOTO", "txt", "", "نص", "😀", "istanbul", "i", "ı", "iı", "σας", "σασ", "match", "hosts", "."})
                for (String root : new String[]{mBase.getPath(), mBase + "/sub", mBase + "/inside", mBase + "/a.txt", mBase + "/outside", mBase + "/missing", mBase + "/many/"})
                    compare(provider -> provider.querySearchDocuments(root, query, null));
        }
        assertEquals(51, compare(provider -> provider.querySearchDocuments(mBase.getPath(), "match", null)).split("\n").length);
        android.util.Log.i("DocumentsParityTest", mCount + " calls compared");
    }

    /** Both providers work in their own directory. */
    @Test
    public void creating() throws Exception {
        File original = new File(mBase, "o"), port = new File(mBase, "p");
        for (File directory : new File[]{original, port}) {
            DocumentsProvider provider = directory == original ? mOriginal : mPort;
            assertTrue(directory.mkdir() && new File(directory, "read-only").mkdir());
            Os.chmod(directory + "/read-only", 0500);
            StringBuilder text = new StringBuilder();
            for (String parent : new String[]{directory.getPath(), directory + "/", directory + "/missing", directory + "/read-only"})
                for (String type : new String[]{Document.MIME_TYPE_DIR, "text/plain", null})
                    for (String name : new String[]{"a.txt", "a.txt", "نص 😀", "", "x/y", "a//b", ".."})
                        text.append(describe(provider, p -> p.createDocument(parent, type, name))).append('\n');
            text.append(describe(provider, p -> {
                p.deleteDocument(directory + "/a.txt (2)");
                p.deleteDocument(directory + "/a.txt (2)");
                return null;
            }));
            for (File file : sorted(directory)) text.append('\n').append(file).append(' ').append(Integer.toOctalString(Os.lstat(file.getPath()).st_mode));
            Files.write(new File(mBase, directory.getName() + ".result").toPath(), text.toString().replace(directory.getPath(), "@").getBytes());
        }
        String expected = new String(Files.readAllBytes(new File(mBase, "o.result").toPath()));
        assertTrue(expected, expected.contains("@/a.txt (4)"));
        assertEquals(expected, new String(Files.readAllBytes(new File(mBase, "p.result").toPath())));
    }

    private static File[] sorted(File directory) {
        File[] files = directory.listFiles();
        Arrays.sort(files);
        return files;
    }

    @Test
    public void largeDirectory() throws Exception {
        for (int i = 0; i < 2000; i++) Files.createFile(new File(mBase, "many/file" + i + ".txt").toPath());
        Call list = provider -> provider.queryChildDocuments(mBase + "/many", null, (String) null).getCount();
        compare(list);
        long[] best = {Long.MAX_VALUE, Long.MAX_VALUE};
        for (int i = 0; i < 10; i++) {
            for (int j = 0; j < 2; j++) {
                long start = System.nanoTime();
                list.run(j == 0 ? mOriginal : mPort);
                best[j] = Math.min(best[j], System.nanoTime() - start);
            }
        }
        android.util.Log.i("DocumentsParityTest", "2070 files: java " + best[0] / 1000 + " us, rust " + best[1] / 1000 + " us");
    }

}
