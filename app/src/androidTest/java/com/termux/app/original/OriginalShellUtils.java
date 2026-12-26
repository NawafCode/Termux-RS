package com.termux.app.original;

import java.lang.reflect.Field;

/** The part of {@code ShellUtils} that changed with the port to Rust. Do not change it. */
final class OriginalShellUtils {

    public static int getPid(Process p) {
        try {
            Field f = p.getClass().getDeclaredField("pid");
            f.setAccessible(true);
            try {
                return f.getInt(p);
            } finally {
                f.setAccessible(false);
            }
        } catch (Throwable e) {
            return -1;
        }
    }

}
