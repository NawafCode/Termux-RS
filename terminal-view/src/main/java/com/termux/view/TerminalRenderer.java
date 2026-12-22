package com.termux.view;

import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.PorterDuff;
import android.graphics.Rect;
import android.graphics.RectF;
import android.graphics.Typeface;
import android.os.Build;
import android.text.TextPaint;

import com.termux.terminal.TerminalBuffer;
import com.termux.terminal.TerminalEmulator;
import com.termux.terminal.TerminalRow;
import com.termux.terminal.TextStyle;
import com.termux.terminal.WcWidth;

/**
 * Renderer of a {@link TerminalEmulator} into a {@link Canvas}.
 * <p/>
 * Saves font metrics, so needs to be recreated each time the typeface or font size changes.
 */
public final class TerminalRenderer {

    final int mTextSize;
    final Typeface mTypeface;
    private final TextPaint mTextPaint = new TextPaint();
    /** Unstyled baseline paint used for bidi measurement/shaping so drawTextRun state never leaks across cells. */
    private final TextPaint mBidiBasePaint = new TextPaint();
    private boolean mBidiEnabled = true;
    private final Rect mBitmapSrcRect = new Rect();
    private final RectF mBitmapDestRect = new RectF();

    /** The width of a single mono spaced character obtained by {@link Paint#measureText(String)} on a single 'X'. */
    final float mFontWidth;
    /** The {@link Paint#getFontSpacing()}. See http://www.fampennings.nl/maarten/android/08numgrid/font.png */
    final int mFontLineSpacing;
    /** The {@link Paint#ascent()}. See http://www.fampennings.nl/maarten/android/08numgrid/font.png */
    private final int mFontAscent;
    /** The {@link #mFontLineSpacing} + {@link #mFontAscent}. */
    final int mFontLineSpacingAndAscent;

    private final float[] asciiMeasures = new float[127];

    public TerminalRenderer(int textSize, Typeface typeface) {
        mTextSize = textSize;
        mTypeface = typeface;

        mTextPaint.setTypeface(typeface);
        mTextPaint.setAntiAlias(true);
        mTextPaint.setTextSize(textSize);

        mBidiBasePaint.setTypeface(typeface);
        mBidiBasePaint.setAntiAlias(true);
        mBidiBasePaint.setTextSize(textSize);

        mFontLineSpacing = (int) Math.ceil(mTextPaint.getFontSpacing());
        mFontAscent = (int) Math.ceil(mTextPaint.ascent());
        mFontLineSpacingAndAscent = mFontLineSpacing + mFontAscent;
        mFontWidth = mTextPaint.measureText("X");

        StringBuilder sb = new StringBuilder(" ");
        for (int i = 0; i < asciiMeasures.length; i++) {
            sb.setCharAt(0, (char) i);
            asciiMeasures[i] = mTextPaint.measureText(sb, 0, 1);
        }
    }

    public void setBidiEnabled(boolean enabled) {
        mBidiEnabled = enabled;
    }

    /** Render the terminal to a canvas with at a specified row scroll, and an optional rectangular selection. */
    public final void render(TerminalEmulator mEmulator, Canvas canvas, int topRow,
                             int selectionY1, int selectionY2, int selectionX1, int selectionX2) {
        mEmulator.pushColorsToNativeIfModified();
        final TerminalBuffer screen = mEmulator.getScreen();
        final TerminalBuffer.FrameSnapshot snapshot = screen.captureFrameSnapshot(topRow, mEmulator.mRows);
        if (snapshot == null) return;
        final boolean reverseVideo = snapshot.reverseVideo;
        final int columns = snapshot.columns;
        final int cursorCol = snapshot.cursorCol;
        final int cursorRow = snapshot.cursorRow;
        final boolean cursorVisible = snapshot.cursorVisible;
        final int[] palette = mEmulator.mColors.mCurrentColors;
        final int cursorShape = snapshot.cursorStyle;

        if (reverseVideo)
            canvas.drawColor(palette[TextStyle.COLOR_INDEX_FOREGROUND], PorterDuff.Mode.SRC);

        float heightOffset = mFontLineSpacingAndAscent;
        for (int rowIdx = 0; rowIdx < snapshot.capturedRowCount; rowIdx++) {
            int row = topRow + rowIdx;
            heightOffset += mFontLineSpacing;

            final int cursorX = (row == cursorRow && cursorVisible) ? cursorCol : -1;
            int selx1 = -1, selx2 = -1;
            if (row >= selectionY1 && row <= selectionY2) {
                if (row == selectionY1) selx1 = selectionX1;
                selx2 = (row == selectionY2) ? selectionX2 : columns;
            }

            TerminalRow lineObject = snapshot.rows[rowIdx];
            TerminalTextLayout layout = mBidiEnabled && lineObject.mayContainBidi()
                ? TerminalTextLayout.forRow(lineObject, columns) : null;
            if (layout != null) {
                renderBidiRow(mEmulator, canvas, lineObject, layout, heightOffset, cursorX, selx1, selx2,
                    cursorShape, reverseVideo);
                continue;
            }
            final char[] line = lineObject.mText;
            final int charsUsedInLine = lineObject.getSpaceUsed();

            long lastRunStyle = 0;
            boolean lastRunInsideCursor = false;
            boolean lastRunInsideSelection = false;
            int lastRunStartColumn = -1;
            int lastRunStartIndex = 0;
            boolean lastRunFontWidthMismatch = false;
            int currentCharIndex = 0;
            float measuredWidthForRun = 0.f;

            for (int column = 0; column < columns; ) {
                final char charAtIndex = line[currentCharIndex];
                final boolean charIsHighsurrogate = Character.isHighSurrogate(charAtIndex);
                final int charsForCodePoint = charIsHighsurrogate ? 2 : 1;
                final int codePoint = charIsHighsurrogate ? Character.toCodePoint(charAtIndex, line[currentCharIndex + 1]) : charAtIndex;
                final long style = lineObject.getStyle(column);
                if (TextStyle.isTerminalBitmap(style)) {
                    drawBitmapCell(mEmulator, canvas, column, heightOffset, style);
                    column += 1;
                    measuredWidthForRun = 0.f;
                    lastRunStyle = 0;
                    lastRunInsideCursor = false;
                    lastRunStartColumn = column + 1;
                    lastRunStartIndex = currentCharIndex;
                    lastRunFontWidthMismatch = false;
                    currentCharIndex += charsForCodePoint;
                    continue;
                }
                final int codePointWcWidth = WcWidth.width(codePoint);
                final boolean insideCursor = (cursorX == column || (codePointWcWidth == 2 && cursorX == column + 1));
                final boolean insideSelection = column >= selx1 && column <= selx2;

                // Check if the measured text width for this code point is not the same as that expected by wcwidth().
                // This could happen for some fonts which are not truly monospace, or for more exotic characters such as
                // smileys which android font renders as wide.
                // If this is detected, we draw this code point scaled to match what wcwidth() expects.
                final float measuredCodePointWidth = (codePoint < asciiMeasures.length) ? asciiMeasures[codePoint] : mTextPaint.measureText(line,
                    currentCharIndex, charsForCodePoint);
                final boolean fontWidthMismatch = Math.abs(measuredCodePointWidth / mFontWidth - codePointWcWidth) > 0.01;

                if (style != lastRunStyle || insideCursor != lastRunInsideCursor || insideSelection != lastRunInsideSelection || fontWidthMismatch || lastRunFontWidthMismatch) {
                    if (column == 0 || column == lastRunStartColumn) {
                        // Skip first column as there is nothing to draw, just record the current style.
                    } else {
                        final int columnWidthSinceLastRun = column - lastRunStartColumn;
                        final int charsSinceLastRun = currentCharIndex - lastRunStartIndex;
                        int cursorColor = lastRunInsideCursor ? mEmulator.mColors.mCurrentColors[TextStyle.COLOR_INDEX_CURSOR] : 0;
                        boolean invertCursorTextColor = false;
                        if (lastRunInsideCursor && cursorShape == TerminalEmulator.TERMINAL_CURSOR_STYLE_BLOCK) {
                            invertCursorTextColor = true;
                        }
                        drawTextRun(canvas, line, palette, heightOffset, lastRunStartColumn, columnWidthSinceLastRun,
                            lastRunStartIndex, charsSinceLastRun, measuredWidthForRun,
                            cursorColor, cursorShape, lastRunStyle, reverseVideo || invertCursorTextColor || lastRunInsideSelection);
                    }
                    measuredWidthForRun = 0.f;
                    lastRunStyle = style;
                    lastRunInsideCursor = insideCursor;
                    lastRunInsideSelection = insideSelection;
                    lastRunStartColumn = column;
                    lastRunStartIndex = currentCharIndex;
                    lastRunFontWidthMismatch = fontWidthMismatch;
                }
                measuredWidthForRun += measuredCodePointWidth;
                column += codePointWcWidth;
                currentCharIndex += charsForCodePoint;
                while (currentCharIndex < charsUsedInLine && WcWidth.width(line, currentCharIndex) <= 0) {
                    // Eat combining chars so that they are treated as part of the last non-combining code point,
                    // instead of e.g. being considered inside the cursor in the next run.
                    currentCharIndex += Character.isHighSurrogate(line[currentCharIndex]) ? 2 : 1;
                }
            }

            final int columnWidthSinceLastRun = columns - lastRunStartColumn;
            final int charsSinceLastRun = currentCharIndex - lastRunStartIndex;
            int cursorColor = lastRunInsideCursor ? mEmulator.mColors.mCurrentColors[TextStyle.COLOR_INDEX_CURSOR] : 0;
            boolean invertCursorTextColor = false;
            if (lastRunInsideCursor && cursorShape == TerminalEmulator.TERMINAL_CURSOR_STYLE_BLOCK) {
                invertCursorTextColor = true;
            }
            drawTextRun(canvas, line, palette, heightOffset, lastRunStartColumn, columnWidthSinceLastRun, lastRunStartIndex, charsSinceLastRun,
                measuredWidthForRun, cursorColor, cursorShape, lastRunStyle, reverseVideo || invertCursorTextColor || lastRunInsideSelection);
        }
    }

    private void drawTextRun(Canvas canvas, char[] text, int[] palette, float y, int startColumn, int runWidthColumns,
                             int startCharIndex, int runWidthChars, float mes, int cursor, int cursorStyle,
                             long textStyle, boolean reverseVideo) {
        drawTextRun(canvas, text, palette, y, startColumn, runWidthColumns, startCharIndex, runWidthChars,
            mes, cursor, cursorStyle, textStyle, reverseVideo, null, 0, 0);
    }

    private void renderBidiRow(TerminalEmulator emulator, Canvas canvas, TerminalRow row,
                               TerminalTextLayout layout, float y, int cursor, int selStart, int selEnd,
                               int cursorShape, boolean reverseVideo) {
        int[] palette = emulator.mColors.mCurrentColors;
        for (TerminalTextLayout.Run run : layout.runs) {
            boolean isRtl = run.isRtl();
            TerminalTextLayout.Cell[] cells = run.cells;
            for (int i = 0; i < cells.length; ) {
                TerminalTextLayout.Cell first = cells[i];
                long style = row.getStyle(first.column);
                if (first.bitmap) {
                    drawBitmapCell(emulator, canvas, first.visualColumn, y, style);
                    i++;
                    continue;
                }
                if (first.start >= first.end) {
                    i++;
                    continue;
                }

                boolean atCursor = cursor >= first.column && cursor < first.column + first.width;
                boolean selected = first.column + first.width > selStart && first.column <= selEnd;
                boolean reverse = reverseVideo || selected
                    || (atCursor && cursorShape == TerminalEmulator.TERMINAL_CURSOR_STYLE_BLOCK);

                if (isRtl) {
                    int effect = TextStyle.decodeEffect(style);
                    boolean bold = (effect & (TextStyle.CHARACTER_ATTRIBUTE_BOLD | TextStyle.CHARACTER_ATTRIBUTE_BLINK)) != 0;
                    boolean italic = (effect & TextStyle.CHARACTER_ATTRIBUTE_ITALIC) != 0;
                    int fontEffect = (bold ? 1 : 0) | (italic ? 2 : 0);
                    TerminalTextLayout.ShapedRun shaped =
                        run.getOrCreateShapedRun(row.mText, fontEffect, mBidiBasePaint, mTextSize, mTypeface);

                    int end = i + 1;
                    int minVisualCol = first.visualColumn;
                    int spanColumns = first.width;
                    if (!atCursor) {
                        while (end < cells.length) {
                            TerminalTextLayout.Cell next = cells[end];
                            if (next.bitmap || next.start >= next.end) break;
                            if (row.getStyle(next.column) != style) break;
                            boolean nextAtCursor = cursor >= next.column && cursor < next.column + next.width;
                            if (nextAtCursor) break;
                            boolean nextSelected = next.column + next.width > selStart && next.column <= selEnd;
                            if (nextSelected != selected) break;
                            if (next.visualColumn + next.width != minVisualCol) break;
                            if (!shaped.hasUniformAdvance(i, first.width, end, next.width)) break;
                            minVisualCol = next.visualColumn;
                            spanColumns += next.width;
                            end++;
                        }
                    }
                    drawTextRun(canvas, row.mText, palette, y, minVisualCol, spanColumns,
                        first.start, 0, spanColumns * mFontWidth,
                        atCursor ? palette[TextStyle.COLOR_INDEX_CURSOR] : 0,
                        cursorShape, style, reverse, shaped, i, end);
                    i = end;
                } else {
                    // Batch contiguous same-style LTR cells (including trailing spaces)
                    // into one drawTextRun call instead of drawing cell by cell.
                    int end = i + 1;
                    int spanColumns = first.width;
                    int charStart = first.start;
                    int charEnd = first.end;
                    int nextVisualCol = first.visualColumn + first.width;
                    float measuredWidth = measureLtrCell(row.mText, first.start, first.end);
                    boolean firstMismatch = Math.abs(measuredWidth / mFontWidth - first.width) > 0.01;
                    if (!atCursor && !firstMismatch) {
                        while (end < cells.length) {
                            TerminalTextLayout.Cell next = cells[end];
                            if (next.bitmap || next.start >= next.end) break;
                            if (row.getStyle(next.column) != style) break;
                            boolean nextAtCursor = cursor >= next.column && cursor < next.column + next.width;
                            if (nextAtCursor) break;
                            boolean nextSelected = next.column + next.width > selStart && next.column <= selEnd;
                            if (nextSelected != selected) break;
                            if (next.visualColumn != nextVisualCol || next.start != charEnd) break;
                            float nextWidth = measureLtrCell(row.mText, next.start, next.end);
                            if (Math.abs(nextWidth / mFontWidth - next.width) > 0.01) break;
                            measuredWidth += nextWidth;
                            spanColumns += next.width;
                            charEnd = next.end;
                            nextVisualCol += next.width;
                            end++;
                        }
                    }
                    drawTextRun(canvas, row.mText, palette, y, first.visualColumn, spanColumns,
                        charStart, charEnd - charStart, measuredWidth,
                        atCursor ? palette[TextStyle.COLOR_INDEX_CURSOR] : 0,
                        cursorShape, style, reverse, null, 0, 0);
                    i = end;
                }
            }
        }
    }

    private float measureLtrCell(char[] text, int start, int end) {
        if (end - start == 1 && text[start] < asciiMeasures.length) {
            return asciiMeasures[text[start]];
        }
        return mBidiBasePaint.measureText(text, start, end - start);
    }

    private void drawBitmapCell(TerminalEmulator emulator, Canvas canvas, int column, float y, long style) {
        Bitmap bitmap = emulator.getScreen().getSixelBitmap(style);
        if (bitmap == null) return;
        float left = column * mFontWidth;
        float top = y - mFontLineSpacing;
        if (!emulator.getScreen().fillSixelRect(style, mBitmapSrcRect)) return;
        mBitmapDestRect.set(left, top, left + mFontWidth, top + mFontLineSpacing);
        canvas.drawBitmap(bitmap, mBitmapSrcRect, mBitmapDestRect, null);
    }

    private void drawTextRun(Canvas canvas, char[] text, int[] palette, float y, int startColumn, int runWidthColumns,
                             int startCharIndex, int runWidthChars, float mes, int cursor, int cursorStyle,
                             long textStyle, boolean reverseVideo, TerminalTextLayout.ShapedRun shaped,
                             int cellStartIndex, int cellEndIndex) {
        int foreColor = TextStyle.decodeForeColor(textStyle);
        final int effect = TextStyle.decodeEffect(textStyle);
        int backColor = TextStyle.decodeBackColor(textStyle);
        final boolean bold = (effect & (TextStyle.CHARACTER_ATTRIBUTE_BOLD | TextStyle.CHARACTER_ATTRIBUTE_BLINK)) != 0;
        final boolean underline = (effect & TextStyle.CHARACTER_ATTRIBUTE_UNDERLINE) != 0;
        final boolean italic = (effect & TextStyle.CHARACTER_ATTRIBUTE_ITALIC) != 0;
        final boolean strikeThrough = (effect & TextStyle.CHARACTER_ATTRIBUTE_STRIKETHROUGH) != 0;
        final boolean dim = (effect & TextStyle.CHARACTER_ATTRIBUTE_DIM) != 0;

        if ((foreColor & 0xff000000) != 0xff000000) {
            // Let bold have bright colors if applicable (one of the first 8):
            if (bold && foreColor >= 0 && foreColor < 8) foreColor += 8;
            foreColor = palette[foreColor];
        }

        if ((backColor & 0xff000000) != 0xff000000) {
            backColor = palette[backColor];
        }

        // Reverse video here if _one and only one_ of the reverse flags are set:
        final boolean reverseVideoHere = reverseVideo ^ (effect & (TextStyle.CHARACTER_ATTRIBUTE_INVERSE)) != 0;
        if (reverseVideoHere) {
            int tmp = foreColor;
            foreColor = backColor;
            backColor = tmp;
        }

        float left = startColumn * mFontWidth;
        float right = left + runWidthColumns * mFontWidth;

        mes = mes / mFontWidth;
        boolean savedMatrix = false;
        if (mes > 0 && Math.abs(mes - runWidthColumns) > 0.01) {
            canvas.save();
            canvas.scale(runWidthColumns / mes, 1.f);
            left *= mes / runWidthColumns;
            right *= mes / runWidthColumns;
            savedMatrix = true;
        }

        if (backColor != palette[TextStyle.COLOR_INDEX_BACKGROUND]) {
            // Only draw non-default background.
            mTextPaint.setColor(backColor);
            canvas.drawRect(left, y - mFontLineSpacingAndAscent + mFontAscent, right, y, mTextPaint);
        }

        if (cursor != 0) {
            mTextPaint.setColor(cursor);
            float cursorHeight = mFontLineSpacingAndAscent - mFontAscent;
            if (cursorStyle == TerminalEmulator.TERMINAL_CURSOR_STYLE_UNDERLINE) cursorHeight /= 4.f;
            else if (cursorStyle == TerminalEmulator.TERMINAL_CURSOR_STYLE_BAR) right -= (((right - left) * 3) / 4.f);
            canvas.drawRect(left, y - cursorHeight, right, y, mTextPaint);
        }

        if ((effect & TextStyle.CHARACTER_ATTRIBUTE_INVISIBLE) == 0) {
            if (dim) {
                int red = (0xFF & (foreColor >> 16));
                int green = (0xFF & (foreColor >> 8));
                int blue = (0xFF & foreColor);
                // Dim color handling used by libvte which in turn took it from xterm
                // (https://bug735245.bugzilla-attachments.gnome.org/attachment.cgi?id=284267):
                red = red * 2 / 3;
                green = green * 2 / 3;
                blue = blue * 2 / 3;
                foreColor = 0xFF000000 + (red << 16) + (green << 8) + blue;
            }

            mTextPaint.setFakeBoldText(bold);
            mTextPaint.setUnderlineText(underline);
            mTextPaint.setTextSkewX(italic ? -0.35f : 0.f);
            mTextPaint.setStrikeThruText(strikeThrough);
            mTextPaint.setColor(foreColor);

            // The text alignment is the default Paint.Align.LEFT.
            if (shaped != null) {
                shaped.drawSpan(canvas, cellStartIndex, cellEndIndex, left, left + runWidthColumns * mFontWidth, y - mFontLineSpacingAndAscent, mTextPaint);
            } else if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) {
                canvas.drawTextRun(text, startCharIndex, runWidthChars, startCharIndex, runWidthChars, left, y - mFontLineSpacingAndAscent, false, mTextPaint);
            } else {
                canvas.drawText(text, startCharIndex, runWidthChars, left, y - mFontLineSpacingAndAscent, mTextPaint);
            }
        }

        if (savedMatrix) canvas.restore();
    }

    public float getFontWidth() {
        return mFontWidth;
    }

    public int getFontLineSpacing() {
        return mFontLineSpacing;
    }
}
