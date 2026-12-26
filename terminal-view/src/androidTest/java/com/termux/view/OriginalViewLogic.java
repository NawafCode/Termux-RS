package com.termux.view;

import com.termux.terminal.TerminalBuffer;
import com.termux.terminal.TerminalEmulator;
import com.termux.terminal.TerminalRow;
import com.termux.terminal.WcWidth;

/**
 * Text selection and scrolling of {@code TerminalView} and {@code TextSelectionCursorController}
 * before the port to Rust, for {@link ViewLogicParityTest}. Do not change it.
 */
final class OriginalViewLogic {

    TerminalEmulator mEmulator;
    boolean mBidiEnabled = true;
    float mFontWidth;
    int mFontLineSpacing;
    int mFontLineSpacingAndAscent;
    int mTopRow;
    int mSelX1, mSelY1, mSelX2, mSelY2;
    boolean mSelecting;
    String mCalls = "";

    void setTopRow(int topRow) {
        mTopRow = topRow;
        mEmulator.setTopRow(topRow);
    }

    int[] getColumnAndRow(float x, float y) {
        int column = (int) (x / mFontWidth);
        int row = (int) ((y - mFontLineSpacingAndAscent) / mFontLineSpacing);
        TerminalTextLayout layout = getTextLayout(row + mTopRow);
        if (layout != null) column = layout.logicalColumn(column);
        if (mEmulator != null) column = Math.max(0, Math.min(mEmulator.mColumns - 1, column));
        return new int[] { column, row };
    }

    private TerminalTextLayout getTextLayout(int row) {
        if (!mBidiEnabled || mEmulator == null || mEmulator.isClosed()) return null;
        TerminalBuffer screen = mEmulator.getScreen();
        if (row < -screen.getActiveTranscriptRows() || row >= mEmulator.mRows) return null;
        return TerminalTextLayout.forRow(screen.allocateFullLineIfNecessary(screen.externalToInternalRow(row)), mEmulator.mColumns);
    }

    int getSelectionPointX(int column, int row, boolean end) {
        TerminalTextLayout layout = getTextLayout(row);
        int edge = layout == null ? column + (end ? 1 : 0) : layout.selectionEdge(column, end);
        if (layout == null && mEmulator != null && !mEmulator.isClosed()) {
            TerminalBuffer screen = mEmulator.getScreen();
            if (row >= -screen.getActiveTranscriptRows() && row < mEmulator.mRows) {
                column = Math.max(0, Math.min(mEmulator.mColumns - 1, column));
                TerminalRow line = screen.allocateFullLineIfNecessary(screen.externalToInternalRow(row));
                int index = line.findStartOfColumn(column);
                if (column > 0 && line.findStartOfColumn(column - 1) == index) column--;
                int charWidth = index < line.getSpaceUsed() ? WcWidth.width(line.mText, index) : 1;
                edge = column + (end ? charWidth : 0);
            }
        }
        return Math.round(edge * mFontWidth);
    }

    int getSelectionColumn(float x, int row, boolean end, int previous) {
        TerminalTextLayout layout = getTextLayout(row);
        float fontWidth = mFontWidth;
        return layout == null ? Math.round(x / fontWidth) - (end ? 1 : 0)
            : layout.selectionColumn(x / fontWidth, end, previous);
    }

    boolean isRtlAt(int column, int row) {
        TerminalTextLayout layout = getTextLayout(row);
        return layout != null && layout.isRtlAt(column);
    }

    int getCursorY(float y) {
        return (int) Math.floor((y - mFontLineSpacingAndAscent) / mFontLineSpacing) + mTopRow;
    }

    void setInitialTextSelectionPosition(int column, int row) {
        mSelX1 = mSelX2 = column;
        mSelY1 = mSelY2 = row;

        TerminalBuffer screen = mEmulator.getScreen();
        if (!" ".equals(screen.getSelectedText(mSelX1, mSelY1, mSelX1, mSelY1))) {
            // Selecting something other than whitespace. Expand to word.
            while (mSelX1 > 0 && !"".equals(screen.getSelectedText(mSelX1 - 1, mSelY1, mSelX1 - 1, mSelY1))) {
                mSelX1--;
            }
            while (mSelX2 < mEmulator.mColumns - 1 && !"".equals(screen.getSelectedText(mSelX2 + 1, mSelY1, mSelX2 + 1, mSelY1))) {
                mSelX2++;
            }
        }
    }

    void updatePosition(boolean startHandle, int x, int y) {
        TerminalBuffer screen = mEmulator.getScreen();
        final int scrollRows = screen.getActiveRows() - mEmulator.mRows;
        if (startHandle) {
            mSelY1 = getCursorY(y);
            mSelX1 = getSelectionColumn(x, mSelY1, false, mSelX1);
            if (mSelX1 < 0) {
                mSelX1 = 0;
            }

            if (mSelY1 < -scrollRows) {
                mSelY1 = -scrollRows;

            } else if (mSelY1 > mEmulator.mRows - 1) {
                mSelY1 = mEmulator.mRows - 1;
            }

            if (mSelY1 > mSelY2) {
                mSelY1 = mSelY2;
            }
            if (mSelY1 == mSelY2 && mSelX1 > mSelX2) {
                mSelX1 = mSelX2;
            }

            if (!mEmulator.isAlternateBufferActive()) {
                int topRow = mTopRow;

                if (mSelY1 <= topRow) {
                    topRow--;
                    if (topRow < -scrollRows) {
                        topRow = -scrollRows;
                    }
                } else if (mSelY1 >= topRow + mEmulator.mRows) {
                    topRow++;
                    if (topRow > 0) {
                        topRow = 0;
                    }
                }

                setTopRow(topRow);
            }

            mSelX1 = getValidCurX(screen, mSelY1, mSelX1);

        } else {
            mSelY2 = getCursorY(y);
            mSelX2 = getSelectionColumn(x, mSelY2, true, mSelX2);
            if (mSelX2 < 0) {
                mSelX2 = 0;
            }

            if (mSelY2 < -scrollRows) {
                mSelY2 = -scrollRows;
            } else if (mSelY2 > mEmulator.mRows - 1) {
                mSelY2 = mEmulator.mRows - 1;
            }

            if (mSelY1 > mSelY2) {
                mSelY2 = mSelY1;
            }
            if (mSelY1 == mSelY2 && mSelX1 > mSelX2) {
                mSelX2 = mSelX1;
            }

            if (!mEmulator.isAlternateBufferActive()) {
                int topRow = mTopRow;

                if (mSelY2 <= topRow) {
                    topRow--;
                    if (topRow < -scrollRows) {
                        topRow = -scrollRows;
                    }
                } else if (mSelY2 >= topRow + mEmulator.mRows) {
                    topRow++;
                    if (topRow > 0) {
                        topRow = 0;
                    }
                }

                setTopRow(topRow);
            }

            mSelX2 = getValidCurX(screen, mSelY2, mSelX2);
        }
    }

    private int getValidCurX(TerminalBuffer screen, int cy, int cx) {
        cx = Math.max(0, Math.min(mEmulator.mColumns - 1, cx));
        TerminalRow row = screen.allocateFullLineIfNecessary(screen.externalToInternalRow(cy));
        if (cx > 0 && row.findStartOfColumn(cx) == row.findStartOfColumn(cx - 1)) cx--;
        return cx;
    }

    /** From {@code onScreenUpdated()}. Calls of other methods are added to {@link #mCalls}. */
    void onScreenUpdated(boolean skipScrolling) {
        int rowsInHistory = mEmulator.getScreen().getActiveTranscriptRows();
        if (mTopRow < -rowsInHistory) setTopRow(-rowsInHistory);

        if (mSelecting || mEmulator.isAutoScrollDisabled()) {
            int rowShift = mEmulator.getScrollCounter();
            if (-mTopRow + rowShift > rowsInHistory) {
                if (mSelecting)
                    mCalls += "stop ";

                if (mEmulator.isAutoScrollDisabled()) {
                    setTopRow(-rowsInHistory);
                    skipScrolling = true;
                }
            } else {
                skipScrolling = true;
                setTopRow(mTopRow - rowShift);
                mCalls += "move" + rowShift + " ";
            }
        }

        if (!skipScrolling && mTopRow != 0) {
            if (mTopRow < -3) {
                mCalls += "bar ";
            }
            setTopRow(0);
        }

        mEmulator.clearScrollCounter();
    }

    /** From {@code doScroll()}, with the number of the branch that it takes. */
    String doScroll(int rowsDown) {
        if (!mEmulator.isMouseTrackingActive() && !mEmulator.isAlternateBufferActive()) {
            setTopRow(Math.min(0, Math.max(-mEmulator.getScreen().getActiveTranscriptRows(), mTopRow + rowsDown)));
            return "row " + mTopRow;
        }
        return mEmulator.isMouseTrackingActive() ? "wheel" : "keys";
    }
}
