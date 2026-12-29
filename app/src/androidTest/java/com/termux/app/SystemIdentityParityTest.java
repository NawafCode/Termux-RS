package com.termux.app;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNull;

import android.os.Process;

import androidx.test.ext.junit.runners.AndroidJUnit4;
import androidx.test.platform.app.InstrumentationRegistry;

import com.termux.shared.android.SELinuxUtils;
import com.termux.shared.android.UserUtils;
import com.termux.shared.reflection.ReflectionUtils;

import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;

import java.lang.reflect.Method;

/** Compares user names and SELinux contexts with the hidden API of Android that Java used before. */
@RunWith(AndroidJUnit4.class)
public class SystemIdentityParityTest {

    @Before
    public void allowHiddenApi() {
        ReflectionUtils.bypassHiddenAPIReflectionRestrictions();
    }

    private static Object seLinux(String name, Class<?>[] types, Object... arguments) throws Exception {
        Method method = ReflectionUtils.getDeclaredMethod(Class.forName(SELinuxUtils.ANDROID_OS_SELINUX_CLASS), name, types);
        return ReflectionUtils.invokeMethod(method, null, arguments).value;
    }

    private static String originalUserName(int uid) throws Exception {
        Object os = ReflectionUtils.invokeField(Class.forName("libcore.io.Libcore"), "os", null).value;
        Method method = ReflectionUtils.getDeclaredMethod(os.getClass().getSuperclass(), "getpwuid", int.class);
        Object entry = ReflectionUtils.invokeMethod(method, os, uid).value;
        return entry == null ? null : (String) ReflectionUtils.invokeField(entry.getClass(), "pw_name", entry).value;
    }

    @Test
    public void contextsMatch() throws Exception {
        assertEquals(seLinux("getContext", new Class<?>[0]), SELinuxUtils.getContext());
        for (int pid : new int[]{Process.myPid(), 1, Integer.MAX_VALUE})
            assertEquals(seLinux("getPidContext", new Class<?>[]{int.class}, pid), SELinuxUtils.getPidContext(pid));

        String files = InstrumentationRegistry.getInstrumentation().getTargetContext().getFilesDir().getAbsolutePath();
        for (String path : new String[]{files, "/", "/system/bin/sh", "/proc/self", "/does/not/exist"})
            assertEquals(path, seLinux("getFileContext", new Class<?>[]{String.class}, path), SELinuxUtils.getFileContext(path));
    }

    @Test
    public void userNamesMatch() throws Exception {
        for (int uid : new int[]{0, 1000, 2000, Process.myUid(), 99999, 1500})
            assertEquals("uid " + uid, originalUserName(uid), UserUtils.getNameForUidFromLibcore(uid));
        assertNull(UserUtils.getNameForUidFromLibcore(-1));
    }

}
