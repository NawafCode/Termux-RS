package com.termux.app;

import static org.junit.Assert.assertTrue;

import androidx.test.ext.junit.runners.AndroidJUnit4;

import org.junit.Test;
import org.junit.runner.RunWith;

import java.io.ByteArrayInputStream;
import java.nio.ByteBuffer;
import java.util.HashSet;
import java.util.Set;
import java.util.zip.ZipEntry;
import java.util.zip.ZipInputStream;

/** Checks the archive embedded in libtermux-bootstrap.so. */
@RunWith(AndroidJUnit4.class)
public class BootstrapZipTest {

    /** Reading every entry also verifies its CRC. */
    @Test
    public void embeddedZipIsComplete() throws Exception {
        Set<String> names = new HashSet<>();
        byte[] buffer = new byte[8192];
        ByteBuffer archive = TermuxInstaller.loadZip();
        byte[] zipBytes = new byte[archive.remaining()];
        archive.get(zipBytes);
        try (ZipInputStream zip = new ZipInputStream(new ByteArrayInputStream(zipBytes))) {
            ZipEntry entry;
            while ((entry = zip.getNextEntry()) != null) {
                names.add(entry.getName());
                while (zip.read(buffer) != -1) ;
            }
        }
        assertTrue("SYMLINKS.txt is missing", names.contains("SYMLINKS.txt"));
        assertTrue("bin/bash is missing", names.contains("bin/bash"));
    }
}
