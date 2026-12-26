//! Finds cells for touches and moves the ends of a text selection.
//!
//! Rows are external ones: the screen starts at 0 and the history is negative.
//! Columns are logical, also where Arabic or Hebrew text is shown right to left.

use termux_core::screen::{TerminalBuffer, TerminalRow};
use termux_core::wcwidth;

use crate::bidi::BidiLayout;

/// The size of the cells on the display, in pixels.
#[derive(Debug, Clone, Copy)]
pub struct CellMetrics {
    pub font_width: f32,
    pub line_spacing: i32,
    /// Where the first row starts.
    pub top: i32,
}

impl CellMetrics {
    /// The column and row in the view, before text of mixed direction is considered.
    pub fn cell_at(&self, x: f32, y: f32) -> (i32, i32) {
        let row = (y - self.top as f32) / self.line_spacing as f32;
        ((x / self.font_width) as i32, row as i32)
    }

    fn row_at(&self, y: i32) -> i32 {
        ((y - self.top) as f32 / self.line_spacing as f32).floor() as i32
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionEnd {
    Start,
    End,
}

/// A selection and the first row that the view shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Selection {
    pub x1: i32,
    pub y1: i32,
    pub x2: i32,
    pub y2: i32,
    pub top_row: i32,
}

/// The text on the screen and how it is displayed.
pub struct ScreenText<'a> {
    screen: &'a TerminalBuffer,
    bidi_enabled: bool,
}

impl<'a> ScreenText<'a> {
    pub fn new(screen: &'a TerminalBuffer, bidi_enabled: bool) -> Self {
        Self {
            screen,
            bidi_enabled,
        }
    }

    fn history(&self) -> i32 {
        self.screen.active_transcript_rows() as i32
    }

    fn last_row(&self) -> i32 {
        self.screen.screen_rows() as i32 - 1
    }

    fn last_column(&self) -> i32 {
        self.screen.columns() as i32 - 1
    }

    fn has_row(&self, row: i32) -> bool {
        (-self.history()..=self.last_row()).contains(&row)
    }

    /// `None` if the row does not exist or was never written.
    fn row(&self, row: i32) -> Option<&TerminalRow> {
        if !self.has_row(row) {
            return None;
        }
        self.screen
            .row_at(self.screen.external_to_internal_row(row))
    }

    /// `None` if the cells of the row are displayed in their logical order.
    fn layout(&self, row: i32) -> Option<BidiLayout> {
        if !self.bidi_enabled {
            return None;
        }
        let row = self.row(row)?;
        BidiLayout::compute(row.text(), row.styles(), self.screen.columns())
    }

    /// The logical column that is displayed at `column`.
    pub fn logical_column(&self, column: i32, row: i32) -> i32 {
        let column = match self.layout(row) {
            Some(layout) => layout.logical_column(column.max(0) as usize) as i32,
            None => column,
        };
        column.min(self.last_column()).max(0)
    }

    pub fn is_rtl_at(&self, column: i32, row: i32) -> bool {
        self.layout(row)
            .is_some_and(|layout| layout.is_rtl_at(column.max(0) as usize))
    }

    /// The first column and the width of the character that covers `column`.
    fn character_at(&self, column: i32, row: i32) -> (i32, i32) {
        let Some(row) = self.row(row) else {
            // Without text, no column starts after the one before it.
            return ((column - 1).max(0), 1);
        };
        let mut start = 0;
        for &c in row.text() {
            let width = wcwidth::width(c) as i32;
            if column < start + width {
                return (start, width);
            }
            start += width;
        }
        (column, 1)
    }

    /// Where a selection that starts or ends with the character at `column` has its
    /// edge, in pixels.
    pub fn edge_x(&self, column: i32, row: i32, end: SelectionEnd, font_width: f32) -> i32 {
        let is_end = end == SelectionEnd::End;
        let edge = if let Some(layout) = self.layout(row) {
            layout.selection_edge(column.max(0) as usize, is_end) as i32
        } else if self.has_row(row) {
            let column = column.min(self.last_column()).max(0);
            let (start, width) = self.character_at(column, row);
            start + if is_end { width } else { 0 }
        } else {
            column + i32::from(is_end)
        };
        round(edge as f32 * font_width)
    }

    /// The column whose edge is the closest one to `x`. `previous` wins a tie.
    pub fn column_at_edge(
        &self,
        x: f32,
        row: i32,
        end: SelectionEnd,
        previous: i32,
        font_width: f32,
    ) -> i32 {
        let is_end = end == SelectionEnd::End;
        match self.layout(row) {
            Some(layout) => {
                let previous = previous.max(0) as usize;
                layout.selection_column(x / font_width, is_end, previous) as i32
            }
            None => round(x / font_width) - i32::from(is_end),
        }
    }

    /// The first and last column of the word at `column`, or `column` for a space.
    pub fn word_at(&self, column: i32, row: i32) -> (i32, i32) {
        let text_at = |column| self.screen.get_selected_text(column, row, column, row);
        let (mut first, mut last) = (column, column);
        if text_at(column) != " " {
            while first > 0 && !text_at(first - 1).is_empty() {
                first -= 1;
            }
            while last < self.last_column() && !text_at(last + 1).is_empty() {
                last += 1;
            }
        }
        (first, last)
    }

    /// Moves one end of the selection to a point in the view. The ends do not pass
    /// each other. At the first or last row, the view scrolls by one row, unless
    /// `can_scroll` is false.
    pub fn drag(
        &self,
        selection: Selection,
        end: SelectionEnd,
        (x, y): (i32, i32),
        metrics: CellMetrics,
        can_scroll: bool,
    ) -> Selection {
        let mut moved = selection;
        let previous = match end {
            SelectionEnd::Start => selection.x1,
            SelectionEnd::End => selection.x2,
        };
        let row = metrics.row_at(y) + selection.top_row;
        let column = self
            .column_at_edge(x as f32, row, end, previous, metrics.font_width)
            .max(0);
        let row = row.min(self.last_row()).max(-self.history());

        let (column, row) = match end {
            SelectionEnd::Start if row >= selection.y2 => (column.min(selection.x2), selection.y2),
            SelectionEnd::End if row <= selection.y1 => (column.max(selection.x1), selection.y1),
            _ => (column, row),
        };

        if can_scroll {
            let first = selection.top_row;
            if row <= first {
                moved.top_row = (first - 1).max(-self.history());
            } else if row > first + self.last_row() {
                moved.top_row = (first + 1).min(0);
            }
        }

        let (column, _) = self.character_at(column.min(self.last_column()).max(0), row);
        match end {
            SelectionEnd::Start => (moved.x1, moved.y1) = (column, row),
            SelectionEnd::End => (moved.x2, moved.y2) = (column, row),
        }
        moved
    }
}

/// `Math.round(float)` of Java: a half is rounded up, also if it is negative.
fn round(value: f32) -> i32 {
    (f64::from(value) + 0.5).floor() as i32
}

#[cfg(test)]
mod tests {
    use super::*;
    use termux_core::screen::text_style;

    const METRICS: CellMetrics = CellMetrics {
        font_width: 10.0,
        line_spacing: 20,
        top: 5,
    };

    fn screen(lines: &[&str]) -> TerminalBuffer {
        let mut screen = TerminalBuffer::new(12, 20, 3);
        for (row, line) in lines.iter().enumerate() {
            let mut column = 0;
            for c in line.chars() {
                screen.set_char(column, row as i32, c, text_style::NORMAL);
                column += wcwidth::width(c);
            }
        }
        screen
    }

    #[test]
    fn a_touch_on_arabic_text_finds_the_letter_that_is_shown() {
        let screen = screen(&["سلام abc"]);
        let text = ScreenText::new(&screen, true);
        assert_eq!(text.logical_column(0, 0), 3);
        assert_eq!(text.logical_column(5, 0), 5);
        assert!(text.is_rtl_at(0, 0) && !text.is_rtl_at(5, 0));
        assert_eq!(text.edge_x(0, 0, SelectionEnd::Start, 10.0), 40);
        assert_eq!(ScreenText::new(&screen, false).logical_column(0, 0), 0);
    }

    #[test]
    fn a_word_ends_at_spaces() {
        let screen = screen(&["one two"]);
        let text = ScreenText::new(&screen, true);
        assert_eq!(text.word_at(5, 0), (4, 6));
    }

    #[test]
    fn a_wide_character_is_selected_as_a_whole() {
        let screen = screen(&["a界b"]);
        let text = ScreenText::new(&screen, true);
        assert_eq!(text.edge_x(2, 0, SelectionEnd::Start, 10.0), 10);
        assert_eq!(text.edge_x(2, 0, SelectionEnd::End, 10.0), 30);
    }

    #[test]
    fn the_ends_of_a_selection_do_not_pass_each_other() {
        let screen = screen(&["first row", "second row"]);
        let text = ScreenText::new(&screen, true);
        let selection = Selection {
            x1: 2,
            y1: 0,
            x2: 4,
            y2: 0,
            top_row: 0,
        };
        let moved = text.drag(selection, SelectionEnd::Start, (90, 50), METRICS, true);
        assert_eq!((moved.x1, moved.y1), (4, 0));
        let moved = text.drag(selection, SelectionEnd::End, (60, 30), METRICS, true);
        assert_eq!((moved.x2, moved.y2), (5, 1));
    }

    #[test]
    fn rounds_like_java() {
        assert_eq!((round(2.5), round(-2.5), round(-0.4)), (3, -2, 0));
    }
}
