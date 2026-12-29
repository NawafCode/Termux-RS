package com.termux.shared.android;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;

import com.termux.shared.jni.AppJni;

public class SELinuxUtils {

    public static final String ANDROID_OS_SELINUX_CLASS = "android.os.SELinux";

    /**
     * Gets the security context of the current process.
     *
     * @return Returns a {@link String} representing the security context of the current process.
     * This will be {@code null} if it cannot be read.
     */
    @Nullable
    public static String getContext() {
        return AppJni.processContext(0);
    }

    /**
     * Get the security context of a given process id.
     *
     * @param pid The pid of process.
     * @return Returns a {@link String} representing the security context of the given pid.
     * This will be {@code null} if it cannot be read.
     */
    @Nullable
    public static String getPidContext(int pid) {
        return pid <= 0 ? null : AppJni.processContext(pid);
    }

    /**
     * Get the security context of a file object.
     *
     * @param path The pathname of the file object.
     * @return Returns a {@link String} representing the security context of the file.
     * This will be {@code null} if it cannot be read.
     */
    @Nullable
    public static String getFileContext(@NonNull String path) {
        return AppJni.fileContext(path);
    }

}
