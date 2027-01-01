//! The time for a frame on the CPU: the copy of the screen, during which the parser has to
//! wait, and the list of what to draw. Nothing is sent to a GPU.

use std::hint::black_box;
use std::time::{Duration, Instant};

use termux_core::emulator::{BufferedOutput, NoopClient, TerminalEmulator};
use termux_render::atlas::GlyphAtlas;
use termux_render::fonts::FontCatalog;
use termux_render::frame_builder::{CapturedScreen, FrameBuilder};
use termux_render::shaper::RowShaper;
use termux_render::sixel_tex::SixelTextureCache;
use termux_render::types::ViewState;

const COLUMNS: i32 = 120;
const ROWS: i32 = 40;

/// What is printed before each frame.
const CHANGES: [(&str, &str); 4] = [
    ("nothing", ""),
    ("a typed letter", "x\x08"),
    ("a new line", "one more line at the bottom\r\n"),
    ("the whole screen", "\x1b[H"),
];

fn main() {
    let latin = "fn main() { println!(\"{}\", 42); } // some code ".repeat(3);
    let arabic = "مرحبا بالعالم 123 هذا سطر من النص العربي ".repeat(3);
    println!(
        "{:<8} {:<18} {:>12} {:>12}",
        "text", "changed", "copy µs", "build µs"
    );
    for (name, line) in [("latin", latin), ("arabic", arabic)] {
        let line: String = line.chars().take(COLUMNS as usize - 1).collect();
        let screen_text = vec![line.as_str(); ROWS as usize].join("\r\n");
        for (change_name, change) in CHANGES {
            let (copy, build) = measure(&screen_text, change);
            println!(
                "{name:<8} {change_name:<18} {:>12.2} {:>12.2}",
                copy.as_secs_f64() * 1e6,
                build.as_secs_f64() * 1e6
            );
        }
    }
}

/// The medians for one frame.
fn measure(screen_text: &str, change: &str) -> (Duration, Duration) {
    const FRAMES: usize = 2_000;
    let mut emulator = TerminalEmulator::new(
        Box::new(BufferedOutput::default()),
        COLUMNS,
        ROWS,
        10,
        20,
        Some(2_000),
        Box::new(NoopClient),
    );
    let images = SixelTextureCache::new();
    let mut fonts = FontCatalog::new(None, 20.0);
    let (mut atlas, mut shaper) = (GlyphAtlas::new(), RowShaper::new());
    let mut builder = FrameBuilder::new();
    let view = ViewState {
        bidi_enabled: true,
        ..ViewState::default()
    };
    emulator.append(screen_text.as_bytes());

    let (mut copies, mut builds) = (Vec::new(), Vec::new());
    for _ in 0..FRAMES {
        emulator.append(change.as_bytes());
        if change == "\x1b[H" {
            emulator.append(screen_text.as_bytes());
        }
        let started = Instant::now();
        let screen = CapturedScreen::capture_from_emulator(&emulator, 0, &images);
        copies.push(started.elapsed());
        let started = Instant::now();
        builder.build_frame(
            &screen,
            &view,
            1200,
            800,
            &mut fonts,
            &mut atlas,
            &mut shaper,
        );
        builds.push(started.elapsed());
        black_box((&builder.glyph_instances, atlas.take_uploads()));
    }
    let median = |times: &mut Vec<Duration>| {
        times.sort();
        times[times.len() / 2]
    };
    (median(&mut copies), median(&mut builds))
}
