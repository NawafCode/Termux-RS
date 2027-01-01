//! The fast paths of the parser need several bytes at once, so output that arrives byte by
//! byte takes the slow ones. Both have to lead to the same screen.

use termux_core::emulator::{BufferedOutput, NoopClient, TerminalEmulator, TerminalOutput};
use termux_core::wcwidth;

use std::sync::{Arc, Mutex};

/// A small generator of repeatable random numbers (xorshift).
struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as usize % limit
    }

    fn pick<'a, T: ?Sized>(&mut self, items: &[&'a T]) -> &'a T {
        items[self.below(items.len())]
    }
}

#[derive(Clone, Default)]
struct Output(Arc<Mutex<BufferedOutput>>);

impl TerminalOutput for Output {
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
    fn on_bell(&mut self) {}
    fn on_colors_changed(&mut self) {}
}

struct Terminal {
    emulator: TerminalEmulator,
    output: Output,
}

impl Terminal {
    fn new(columns: i32) -> Self {
        let output = Output::default();
        let emulator = TerminalEmulator::new(
            Box::new(output.clone()),
            columns,
            6,
            10,
            20,
            Some(100),
            Box::new(NoopClient),
        );
        Self { emulator, output }
    }

    /// Everything that the output can change.
    fn state(&self) -> String {
        use std::fmt::Write;
        let emulator = &self.emulator;
        let screen = emulator.get_screen();
        let mut state = format!(
            "cursor {} {} {} style {} {} {} alternate {} title {:?} output {:?}\n",
            emulator.get_cursor_row(),
            emulator.get_cursor_col(),
            emulator.should_cursor_be_visible(),
            emulator.fore_color(),
            emulator.back_color(),
            emulator.effect(),
            emulator.is_alternate_buffer_active(),
            emulator.get_title(),
            self.output.0.lock().unwrap().take_output(),
        );
        for row in -(screen.active_transcript_rows() as i32)..screen.screen_rows() as i32 {
            if let Some(row) = screen.row_at(screen.external_to_internal_row(row)) {
                let _ = writeln!(
                    state,
                    "{:?} {} {} {:x?}",
                    row.text().iter().collect::<String>(),
                    row.line_wrap(),
                    row.may_contain_bidi(),
                    row.styles()
                );
            }
        }
        state
    }
}

const TEXT: &[&str] = &[
    "a",
    "plain text",
    "a line that is longer than the screen is wide, so it wraps",
    "é",
    "é",
    "مرحبا",
    "سَلَامٌ",
    "漢字",
    "漢",
    "한국어",
    "🚀",
    "👩‍👩‍👧",
    "▀▄█",
    "─",
    "\u{301}",
    "\u{200D}",
    "\u{85}",
    "\u{378}",
    "\u{FFFD}",
    "x漢\u{301}y",
    "a\u{301}\u{302}\u{303}",
    "नमस्ते",
    " ",
    "   ",
    "\u{7FF}\u{800}\u{FFFF}\u{10000}",
    "\u{7F}",
];

const CONTROLS: &[&str] = &[
    "\r", "\n", "\r\n", "\t", "\x08", "\x0e", "\x0f", "\x1b(0", "\x1b(B", "\x1b)0", "\x1b7", "\x1b8",
    "\x1bM", "\x18", "\x1b[", "\x1b", "\x1b[3\x185", "\x1b[1\r2C", "\x1b[c", "\x1b[6n",
    "\x1b[4h", "\x1b[4l", "\x1b[?7l", "\x1b[?7h", "\x1b[?6h", "\x1b[?6l",
    "\x1b[s", "\x1b[u", "\x1b[2;5r", "\x1b[r", "\x1b[?1049h", "\x1b[?1049l", "\x1b[!p",
    "\x1b[38:2:1:2:3m", "\x1b[4:3m", "\x1b[4:0m", "\x1b[;m", "\x1b[m", "\x1b[1;;3m", "\x1b[38;5;200m",
    "\x1b[38;2;1;2;300m", "\x1b[48;2;9;8;7m", "\x1b[99999999999999m", "\x1b[38;5m", "\x1b[5b", "\x1b[~",
    "\x1b[1;2;3;4;5;6;7;8;9;10;11;12;13;14;15;16;17;18;19;20;21;22;23;24;25;26;27;28;29;30;31;32;33;34;35m",
    "\x1b[0 q", "\x1b[3'}", "\x1b]0;title\x07", "\x1b]2;a:b;c\x1b\\", "\x1b]8;;http://a.b/c\x1b\\",
    "\x1b]0;عنوان\x07", "\x1b];:x\x07", "\x1b]4;1;#123456\x07", "\x1b]52;c;aGVsbG8=\x07", "\x1b]0;a\rb\x1bc\x07",
    "\x1b]2;not finished", "\x07", "\x1b_Gabc\x1b\\", "\x1bP$qm\x1b\\",
];

/// Left and right margins. Wide characters next to them are not supported.
const MARGINS: &[&str] = &[
    "\x1b[?69h\x1b[2;4s",
    "\x1b[?69h\x1b[;3s",
    "\x1b[2;4s",
    "\x1b[?69l",
];

fn random_output(random: &mut Random, with_margins: bool) -> Vec<u8> {
    let mut bytes = Vec::new();
    let text: Vec<&str> = TEXT
        .iter()
        .filter(|text| !with_margins || text.chars().all(|c| wcwidth::width(c) < 2))
        .copied()
        .collect();
    let controls: Vec<&str> = match with_margins {
        true => [CONTROLS, MARGINS, MARGINS, MARGINS].concat(),
        false => CONTROLS.to_vec(),
    };
    for _ in 0..40 {
        match random.below(12) {
            0..=5 => bytes.extend_from_slice(random.pick(&text).as_bytes()),
            6..=7 => bytes.extend_from_slice(random.pick(&controls).as_bytes()),
            8..=10 => {
                let (a, b) = (random.below(14), random.below(14));
                let last = random.pick(&[
                    "H", "m", "K", "J", "C", "D", "A", "B", "G", "P", "@", "X", "L", "M", "d", "S",
                    "T",
                ]);
                bytes.extend_from_slice(format!("\x1b[{a};{b}{last}").as_bytes());
            }
            // Mostly not well-formed.
            _ => bytes.extend((0..1 + random.below(3)).map(|_| 0x80 | random.below(128) as u8)),
        }
    }
    bytes
}

#[test]
fn output_at_once_and_byte_by_byte_lead_to_the_same_screen() {
    // Some unusual combinations of margins and other sequences panic on either path.
    let mut unsupported = 0;
    for seed in 1..=20_000u64 {
        let mut random = Random(0x9E37_79B9_7F4A_7C15u64.wrapping_mul(seed));
        let columns = 4 + random.below(20) as i32;
        let (mut slow, mut whole, mut parts) = (
            Terminal::new(columns),
            Terminal::new(columns),
            Terminal::new(columns),
        );
        // The second output overwrites the first one.
        for _ in 0..2 {
            let bytes = random_output(&mut random, seed % 4 == 0);
            let is_supported = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                for &b in &bytes {
                    slow.emulator.append(&[b]);
                }
            }));
            if is_supported.is_err() {
                unsupported += 1;
                break;
            }
            whole.emulator.append(&bytes);
            let mut rest = &bytes[..];
            while !rest.is_empty() {
                let (part, next) = rest.split_at(1 + random.below(rest.len().min(30)));
                parts.emulator.append(part);
                rest = next;
            }
            let expected = slow.state();
            let shown = String::from_utf8_lossy(&bytes);
            assert_eq!(
                expected,
                whole.state(),
                "seed {seed}, columns {columns}, {shown:?}"
            );
            assert_eq!(expected, parts.state(), "in parts, seed {seed}, {shown:?}");
        }
    }
    assert!(unsupported < 20, "{unsupported} panics");
}

#[test]
fn long_strings_end_at_the_same_length() {
    for length in [16_370, 16_384, 16_385, 20_000] {
        for start in ["\x1b]2;", "\x1b]2;a:", "\x1b]52;c;:"] {
            let bytes = format!("{start}{}\x07after", "x".repeat(length));
            let (mut slow, mut fast) = (Terminal::new(20), Terminal::new(20));
            for &b in bytes.as_bytes() {
                slow.emulator.append(&[b]);
            }
            fast.emulator.append(bytes.as_bytes());
            assert_eq!(slow.state(), fast.state(), "{start:?} {length}");
        }
    }
}

/// Both paths repeat a character in the same way, so compare with writing it again.
#[test]
fn repeated_characters_are_like_written_ones() {
    for c in ["a", "é", "漢", "م", "\u{301}"] {
        for start in ["", "漢", "\x1b[?7l", "\x1b[4h", "\x1b[6;1H", "\x1b[3G"] {
            for count in [1, 3, 30, 200] {
                let (mut repeated, mut written) = (Terminal::new(11), Terminal::new(11));
                let first = format!("{start}x漢字y\r{c}");
                repeated
                    .emulator
                    .append(format!("{first}\x1b[{count}b").as_bytes());
                written.emulator.append(first.as_bytes());
                for _ in 0..count {
                    for &b in c.as_bytes() {
                        written.emulator.append(&[b]);
                    }
                }
                assert_eq!(written.state(), repeated.state(), "{c:?} {start:?} {count}");
            }
        }
    }
}
