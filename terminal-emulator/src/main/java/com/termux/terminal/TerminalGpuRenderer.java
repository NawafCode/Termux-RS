package com.termux.terminal;

import android.view.Surface;

import java.util.concurrent.atomic.AtomicLong;

/**
 * Public Java facade over the native Rust OpenGL ES 3.0 GPU renderer
 * ({@code native/crates/termux-render} + {@code native/crates/termux-jni/src/renderer.rs}).
 * <p>
 * Keeps {@link JNI} package-private while letting {@code :terminal-view} bind a
 * {@link Surface}, attach a {@link TerminalSession} for direct Rust-to-Rust
 * PTY-to-GPU wakeups, and query font metrics without exposing raw native handles.
 */
public final class TerminalGpuRenderer implements AutoCloseable {

    private final AtomicLong mHandle = new AtomicLong(0);
    private final float[] mMetricsScratch = new float[4];

    private float mFontWidth;
    private int mFontLineSpacing;
    private int mFontAscent;
    private int mFontLineSpacingAndAscent;

    private TerminalGpuRenderer(long handle, float[] metrics) {
        mHandle.set(handle);
        applyMetrics(metrics);
    }

    /**
     * Creates a native GLES3 renderer bound to {@code surface}, or returns
     * {@code null} when EGL/OpenGL ES 3.0 is unavailable (e.g. software/headless
     * environments or unsupported devices), allowing automatic Canvas fallback.
     */
    public static TerminalGpuRenderer create(TerminalEmulator emulator, Surface surface,
                                             int width, int height, float textSizePx,
                                             String fontPath, boolean bidiEnabled) {
        if (emulator == null || emulator.isClosed() || surface == null || !surface.isValid()) {
            return null;
        }
        float[] metrics = new float[4];
        try {
            long handle = JNI.rendererCreate(emulator.getNativeHandle(), surface, width, height,
                textSizePx, fontPath, bidiEnabled, metrics);
            if (handle == 0) return null;
            return new TerminalGpuRenderer(handle, metrics);
        } catch (Throwable ignored) {
            // UnsatisfiedLinkError in JVM unit tests / Robolectric, or EGL error.
            return null;
        }
    }

    private void applyMetrics(float[] m) {
        mFontWidth = m[0] > 1.0f ? m[0] : 12.0f;
        mFontLineSpacing = Math.max(1, Math.round(m[1]));
        mFontAscent = Math.round(m[2]);
        mFontLineSpacingAndAscent = Math.max(1, Math.round(m[3]));
    }

    public boolean isClosed() {
        return mHandle.get() == 0;
    }

    public float getFontWidth() {
        return mFontWidth;
    }

    public int getFontLineSpacing() {
        return mFontLineSpacing;
    }

    public int getFontAscent() {
        return mFontAscent;
    }

    public int getFontLineSpacingAndAscent() {
        return mFontLineSpacingAndAscent;
    }

    public synchronized void attachSession(TerminalSession session) {
        long handle = mHandle.get();
        if (handle == 0) return;
        long sessionHandle = (session != null) ? session.getNativeHandle() : 0L;
        JNI.rendererAttachSession(handle, sessionHandle);
    }

    public synchronized void setEmulator(TerminalEmulator emulator) {
        long handle = mHandle.get();
        if (handle == 0) return;
        long emulatorHandle = (emulator != null && !emulator.isClosed())
            ? emulator.getNativeHandle() : 0L;
        JNI.rendererSetEmulator(handle, emulatorHandle);
    }

    public synchronized void resizeSurface(Surface surface, int width, int height) {
        long handle = mHandle.get();
        if (handle == 0) return;
        JNI.rendererResizeSurface(handle, surface, width, height);
    }

    public synchronized void detachSurface() {
        long handle = mHandle.get();
        if (handle == 0) return;
        JNI.rendererDetachSurface(handle);
    }

    public synchronized void setFont(float textSizePx, String fontPath) {
        long handle = mHandle.get();
        if (handle == 0) return;
        JNI.rendererSetFont(handle, textSizePx, fontPath, mMetricsScratch);
        applyMetrics(mMetricsScratch);
    }

    public synchronized void updateViewState(int topRow, int selY1, int selY2, int selX1, int selX2,
                                             boolean bidiEnabled, float scrollbarAlpha) {
        long handle = mHandle.get();
        if (handle == 0) return;
        JNI.rendererUpdateViewState(handle, topRow, selY1, selY2, selX1, selX2,
            bidiEnabled, scrollbarAlpha);
    }

    public synchronized void notifyDirty() {
        long handle = mHandle.get();
        if (handle == 0) return;
        JNI.rendererNotifyDirty(handle);
    }

    public synchronized void onVsync() {
        long handle = mHandle.get();
        if (handle == 0) return;
        JNI.rendererOnVsync(handle);
    }

    @Override
    public synchronized void close() {
        long handle = mHandle.getAndSet(0);
        if (handle != 0) {
            JNI.rendererDestroy(handle);
        }
    }
}
