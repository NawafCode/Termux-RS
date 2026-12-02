//! Shared test harness for the emulator tests — port of
//! `TerminalTestCase.java` and its `MockTerminalOutput`.

#![allow(dead_code)]

use std::sync::{Arc, Mutex};

use termux_core::emulator::{NoopClient, TerminalEmulator, TerminalOutput};
use termux_core::screen::text_style;

pub const INITIAL_CELL_WIDTH_PIXELS: i32 = 13;
pub const INITIAL_CELL_HEIGHT_PIXELS: i32 = 15;

/// Port of `TerminalTestCase.MockTerminalOutput`.
#[derive(Default)]
pub struct MockTerminalOutput {
    pub output: Vec<u8>,
    pub title_changes: Vec<(Option<String>, Option<String>)>,
    pub clipboard_puts: Vec<String>,
    pub bells_rung: i32,
    pub colors_changed: i32,
}

impl MockTerminalOutput {
    pub fn output_and_clear(&mut self) -> String {
        let result = String::from_utf8_lossy(&self.output).into_owned();
        self.output.clear();
        result
    }
}

impl TerminalOutput for MockTerminalOutput {
    fn write(&mut self, data: &[u8]) {
        self.output.extend_from_slice(data);
    }

    fn title_changed(&mut self, old_title: Option<String>, new_title: Option<String>) {
        self.title_changes.push((old_title, new_title));
    }

    fn on_copy_text_to_clipboard(&mut self, text: String) {
        self.clipboard_puts.push(text);
    }

    fn on_paste_text_from_clipboard(&mut self) {}

    fn on_bell(&mut self) {
        self.bells_rung += 1;
    }

    fn on_colors_changed(&mut self) {
        self.colors_changed += 1;
    }
}

/// Forwards [`TerminalOutput`] calls to a shared [`MockTerminalOutput`].
struct SharedOutput(Arc<Mutex<MockTerminalOutput>>);

impl TerminalOutput for SharedOutput {
    fn write(&mut self, data: &[u8]) {
        self.0.lock().unwrap().write(data);
    }

    fn title_changed(&mut self, old_title: Option<String>, new_title: Option<String>) {
        self.0.lock().unwrap().title_changed(old_title, new_title);
    }

    fn on_copy_text_to_clipboard(&mut self, text: String) {
        self.0.lock().unwrap().on_copy_text_to_clipboard(text);
    }

    fn on_paste_text_from_clipboard(&mut self) {}

    fn on_bell(&mut self) {
        self.0.lock().unwrap().on_bell();
    }

    fn on_colors_changed(&mut self) {
        self.0.lock().unwrap().on_colors_changed();
    }
}

/// Port of `TerminalTestCase`.
pub struct TerminalTestCase {
    pub terminal: TerminalEmulator,
    pub output: Arc<Mutex<MockTerminalOutput>>,
}

impl TerminalTestCase {
    pub fn with_terminal_sized(columns: i32, rows: i32) -> Self {
        let output = Arc::new(Mutex::new(MockTerminalOutput::default()));
        let terminal = TerminalEmulator::new(
            Box::new(SharedOutput(output.clone())),
            columns,
            rows,
            INITIAL_CELL_WIDTH_PIXELS,
            INITIAL_CELL_HEIGHT_PIXELS,
            Some(rows * 2),
            Box::new(NoopClient),
        );
        Self { terminal, output }
    }

    pub fn enter_string(&mut self, s: &str) -> &mut Self {
        self.terminal.append(s.as_bytes());
        self
    }

    pub fn assert_entering_string_gives_response(&mut self, input: &str, expected_response: &str) {
        self.enter_string(input);
        let response = self.output.lock().unwrap().output_and_clear();
        assert_eq!(expected_response, response);
    }

    pub fn assert_history_starts_with(&self, rows: &[&str]) {
        assert!(
            self.terminal.get_screen().active_transcript_rows() >= rows.len(),
            "About to check {} lines, but only {} in history",
            rows.len(),
            self.terminal.get_screen().active_transcript_rows()
        );
        for (i, expected) in rows.iter().enumerate() {
            self.assert_line_is(-(i as i32) - 1, expected);
        }
    }

    pub fn assert_line_is(&self, line: i32, expected: &str) {
        let text = self.line_text(line);
        if text.len() != expected.len() {
            panic!(
                "Expected '{expected}' (len={}), was='{text}' (len={})",
                expected.len(),
                text.len()
            );
        }
        for (i, (actual, expected_char)) in text.chars().zip(expected.chars()).enumerate() {
            if expected_char != actual {
                panic!("Expected '{expected}', was='{text}' - first different at index={i}");
            }
        }
    }

    fn line_text(&self, line: i32) -> String {
        let screen = self.terminal.get_screen();
        let row_index = screen.external_to_internal_row(line);
        match screen.row_at(row_index) {
            Some(row) => row.text().iter().collect(),
            None => String::new(),
        }
    }

    pub fn assert_lines_are(&mut self, lines: &[&str]) -> &mut Self {
        assert_eq!(
            lines.len(),
            self.terminal.get_screen().screen_rows(),
            "The screen should have {} rows",
            lines.len()
        );
        for (i, expected) in lines.iter().enumerate() {
            self.assert_line_is(i as i32, expected);
        }
        self
    }

    pub fn resize(&mut self, cols: i32, rows: i32) -> &mut Self {
        self.terminal.resize(
            cols,
            rows,
            INITIAL_CELL_WIDTH_PIXELS,
            INITIAL_CELL_HEIGHT_PIXELS,
        );
        self
    }

    pub fn assert_line_wraps(&self, lines: &[bool]) {
        for (i, &expected) in lines.iter().enumerate() {
            assert_eq!(
                expected,
                self.terminal.get_screen().get_line_wrap(i as i32),
                "line={i}"
            );
        }
    }

    pub fn place_cursor_and_assert(&mut self, row: i32, col: i32) -> &mut Self {
        // +1 due to escape sequence being one based.
        self.enter_string(&format!("\u{001B}[{};{}H", row + 1, col + 1));
        self.assert_cursor_at(row, col);
        self
    }

    pub fn assert_cursor_at(&mut self, row: i32, col: i32) -> &mut Self {
        let actual_row = self.terminal.get_cursor_row();
        let actual_col = self.terminal.get_cursor_col();
        if !(row == actual_row && col == actual_col) {
            panic!(
                "Expected cursor at (row,col)=({row}, {col}) but was ({actual_row}, {actual_col})"
            );
        }
        self
    }

    /// For testing only. Encodes style according to [`termux_core::screen::text_style`].
    pub fn get_style_at(&mut self, external_row: i32, column: usize) -> u64 {
        self.terminal
            .get_screen_mut()
            .get_style_at(external_row, column)
    }

    pub fn assert_color(&mut self, index: i32, expected: i32) -> &mut Self {
        assert_eq!(
            expected, self.terminal.colors.current_colors[index as usize],
            "color index={index}"
        );
        self
    }

    /// Asserts that the first `expected.len()` indexed colors match.
    pub fn assert_index_colors_match(&self, expected: &[i32; 259]) {
        for i in 0..255 {
            assert_eq!(
                expected[i], self.terminal.colors.current_colors[i],
                "index={i}"
            );
        }
    }

    /// The style of the cell at the given external row and column (read-only).
    fn style_at(&self, external_row: i32, column: usize) -> u64 {
        let screen = self.terminal.get_screen();
        let row_index = screen.external_to_internal_row(external_row);
        screen
            .row_at(row_index)
            .map_or(0, |row| row.get_style(column))
    }

    pub fn assert_foreground_color_at(
        &mut self,
        external_row: i32,
        column: usize,
        color: i32,
    ) -> &mut Self {
        assert_eq!(
            color,
            text_style::decode_fore_color(self.style_at(external_row, column))
        );
        self
    }

    pub fn assert_background_color_at(
        &mut self,
        external_row: i32,
        column: usize,
        color: i32,
    ) -> &mut Self {
        assert_eq!(
            color,
            text_style::decode_back_color(self.style_at(external_row, column))
        );
        self
    }

    /// Asserts that the given effect bits are set in each cell — port of
    /// `TerminalTestCase.assertEffectAttributesSet`.
    pub fn assert_effect_attributes_set(&mut self, lines: &[&[i32]]) {
        assert_eq!(
            lines.len(),
            self.terminal.get_screen().screen_rows(),
            "The screen should have {} rows",
            lines.len()
        );
        for (i, line) in lines.iter().enumerate() {
            for (j, &attributes) in line.iter().enumerate() {
                let effects_at_cell = text_style::decode_effect(self.style_at(i as i32, j));
                if effects_at_cell & attributes != attributes {
                    panic!(
                        "Line={i}, column={j}, expected {attributes:#x} set, was {effects_at_cell:#x}"
                    );
                }
            }
        }
    }

    /// Asserts the foreground color index of each cell — port of
    /// `TerminalTestCase.assertForegroundIndices`.
    pub fn assert_foreground_indices(&mut self, lines: &[&[i32]]) {
        assert_eq!(
            lines.len(),
            self.terminal.get_screen().screen_rows(),
            "The screen should have {} rows",
            lines.len()
        );
        for (i, line) in lines.iter().enumerate() {
            for (j, &expected_color) in line.iter().enumerate() {
                let actual_color = text_style::decode_fore_color(self.style_at(i as i32, j));
                if actual_color != expected_color {
                    panic!(
                        "Line={i}, column={j}, expected color {expected_color:x} set, was {actual_color:x}"
                    );
                }
            }
        }
    }

    /// Asserts that the line starts with the given code points — port of
    /// `TerminalTestCase.assertLineStartsWith`.
    pub fn assert_line_starts_with(&self, line: i32, code_points: &[u32]) {
        let text = self.line_text(line);
        let chars: Vec<char> = text.chars().collect();
        for (i, &expected) in code_points.iter().enumerate() {
            assert_eq!(
                expected, chars[i] as u32,
                "Differing a code point index={i}"
            );
        }
    }
}
