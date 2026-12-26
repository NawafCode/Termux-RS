//! A shell with the emulator and the text renderer of the app.

use std::cell::{Cell, RefCell};
use std::io;
use std::sync::{Arc, Mutex, MutexGuard};

use slint::platform::Key;
use slint::Image;
use termux_core::emulator::{BufferedOutput, NoopClient, TerminalEmulator, TerminalOutput};
use termux_core::pty::{self, SpawnOptions};
use termux_core::session::{
    AttachedEmulator, AttachedFeedResult, FrameWakeCallback, TerminalSession,
};
use termux_render::atlas::GlyphAtlas;
use termux_render::frame_builder::FrameBuilder;
use termux_render::gles::PreparedFrame;
use termux_render::shaper::RowShaper;
use termux_render::{CapturedScreen, FontCatalog, ViewState};

use crate::surface::Surface;

const COLUMNS: i32 = 80;
const ROWS: i32 = 24;

/// What the emulator sends back to the shell. The rest is ignored here.
struct Output(Arc<Mutex<BufferedOutput>>);

impl TerminalOutput for Output {
    fn write(&mut self, data: &[u8]) {
        self.0.lock().unwrap().write(data);
    }

    fn title_changed(&mut self, _old: Option<String>, _new: Option<String>) {}
    fn on_copy_text_to_clipboard(&mut self, _text: String) {}
    fn on_paste_text_from_clipboard(&mut self) {}
    fn on_bell(&mut self) {}
    fn on_colors_changed(&mut self) {}
}

struct Shared {
    emulator: Mutex<TerminalEmulator>,
    output: Arc<Mutex<BufferedOutput>>,
}

impl AttachedEmulator for Shared {
    fn feed(&self, bytes: &[u8], reply: &mut Vec<u8>) -> AttachedFeedResult {
        let mut emulator = self.emulator.lock().unwrap();
        emulator.append(bytes);
        reply.extend(self.output.lock().unwrap().take_output());
        AttachedFeedResult {
            synchronized_output: emulator.is_synchronized_output_active(),
            sync_remaining: emulator.sync_output_remaining(),
            callbacks_pending: false,
        }
    }

    fn expire_synchronized_output(&self) -> bool {
        let mut emulator = self.emulator.lock().unwrap();
        emulator.expire_synchronized_output_if_elapsed()
    }
}

struct Text {
    fonts: FontCatalog,
    atlas: GlyphAtlas,
    shaper: RowShaper,
    builder: FrameBuilder,
}

pub struct Terminal {
    shared: Arc<Shared>,
    session: TerminalSession,
    text: RefCell<Text>,
    top_row: Cell<i32>,
}

impl Terminal {
    pub fn start(home: &str, text_size: f32, wake: FrameWakeCallback) -> io::Result<Self> {
        let output = Arc::new(Mutex::new(BufferedOutput::default()));
        let emulator = TerminalEmulator::new(
            Box::new(Output(output.clone())),
            COLUMNS,
            ROWS,
            1,
            1,
            None,
            Box::new(NoopClient),
        );
        let shared = Arc::new(Shared {
            emulator: Mutex::new(emulator),
            output,
        });
        let (master, pid) = pty::spawn(&SpawnOptions {
            command: "/system/bin/sh".to_owned(),
            cwd: home.to_owned(),
            args: vec!["sh".to_owned()],
            env: vec![
                format!("HOME={home}"),
                "PATH=/system/bin".to_owned(),
                "TERM=xterm-256color".to_owned(),
            ],
            rows: ROWS as u16,
            cols: COLUMNS as u16,
            cell_width: 1,
            cell_height: 1,
        })?
        .into_parts();
        let session = TerminalSession::new(master, pid)?;
        session.set_frame_wake_callback(Some(wake));
        session.attach_emulator(shared.clone());
        Ok(Self {
            shared,
            session,
            text: RefCell::new(Text {
                fonts: FontCatalog::new(None, text_size),
                atlas: GlyphAtlas::new(),
                shaper: RowShaper::new(),
                builder: FrameBuilder::new(),
            }),
            top_row: Cell::new(0),
        })
    }

    fn emulator(&self) -> MutexGuard<'_, TerminalEmulator> {
        self.shared.emulator.lock().unwrap()
    }

    pub fn resize(&self, width: u32, height: u32) {
        let metrics = self.text.borrow().fonts.metrics();
        let columns = (width as f32 / metrics.cell_width) as i32;
        let rows = (height as i32 - metrics.line_spacing_and_ascent) / metrics.line_spacing;
        // The page of the settings hides the terminal
        if columns < 4 || rows < 4 {
            return;
        }
        let (cell_width, cell_height) = (metrics.cell_width as i32, metrics.line_spacing);
        self.emulator()
            .resize(columns, rows, cell_width, cell_height);
        self.session.resize(
            rows as u16,
            columns as u16,
            cell_width as u16,
            cell_height as u16,
        );
    }

    /// The textures with the glyphs are gone.
    pub fn forget_glyphs(&self) {
        let mut text = self.text.borrow_mut();
        text.atlas.clear_all();
        text.shaper.clear_cache();
        text.builder.clear_caches();
    }

    pub fn draw(&self, surface: &mut Surface, width: u32, height: u32) -> Option<Image> {
        self.session.ack_frame();
        let screen = CapturedScreen::capture_from_emulator(
            &self.emulator(),
            self.top_row.get(),
            surface.sixel_cache(),
        );
        let view = ViewState {
            top_row: self.top_row.get(),
            ..ViewState::default()
        };
        let text = &mut *self.text.borrow_mut();
        text.builder.build_frame(
            &screen,
            &view,
            width,
            height,
            &mut text.fonts,
            &mut text.atlas,
            &mut text.shaper,
        );
        let (mono_atlas_cleared, color_atlas_cleared, uploads) = text.atlas.take_uploads();
        Some(surface.draw(&PreparedFrame {
            viewport_width: width,
            viewport_height: height,
            clear_rgba: text.builder.clear_rgba,
            mono_atlas_cleared,
            color_atlas_cleared,
            atlas_uploads: &uploads,
            bitmaps_generation: screen.bitmaps_generation,
            new_sixel_images: &screen.new_sixel_images,
            bg_quads: &text.builder.bg_quads,
            sixel_draws: &text.builder.sixel_draws,
            glyph_instances: &text.builder.glyph_instances,
        }))
    }

    pub fn write(&self, bytes: &[u8]) {
        self.top_row.set(0);
        if let Err(error) = self.session.write(bytes) {
            eprintln!("cannot write to the shell: {error}");
        }
    }

    pub fn type_text(&self, text: &str, control: bool) {
        match text.as_bytes() {
            [byte] if control => self.write(&[byte & 0x1f]),
            _ => self.write(text.replace('\n', "\r").as_bytes()),
        }
    }

    /// Handles a key that is not text. Returns whether it was one.
    pub fn key(&self, key: &str, take_control: &dyn Fn() -> bool) -> bool {
        let is = |other: Key| key.chars().eq([char::from(other)]);
        let name = if is(Key::Return) {
            "ENTER"
        } else if is(Key::Backspace) {
            "BACKSPACE"
        } else if is(Key::Tab) {
            "TAB"
        } else if is(Key::Escape) {
            "ESC"
        } else if is(Key::UpArrow) {
            "UP"
        } else if is(Key::DownArrow) {
            "DOWN"
        } else if is(Key::LeftArrow) {
            "LEFT"
        } else if is(Key::RightArrow) {
            "RIGHT"
        } else {
            return false;
        };
        self.extra_key(name, take_control());
        true
    }

    pub fn extra_key(&self, name: &str, control: bool) {
        let application = self.emulator().is_cursor_keys_application_mode();
        let arrow = |letter: char| match (control, application) {
            (true, _) => format!("\x1b[1;5{letter}"),
            (false, true) => format!("\x1bO{letter}"),
            (false, false) => format!("\x1b[{letter}"),
        };
        let text = match name {
            "ESC" => "\x1b".to_owned(),
            "TAB" => "\t".to_owned(),
            "ENTER" => "\r".to_owned(),
            "BACKSPACE" => "\x7f".to_owned(),
            "UP" => arrow('A'),
            "DOWN" => arrow('B'),
            "RIGHT" => arrow('C'),
            "LEFT" => arrow('D'),
            other => return self.type_text(other, control),
        };
        self.write(text.as_bytes());
    }

    pub fn scroll(&self, rows: i32) {
        let history = self.emulator().get_screen().active_transcript_rows() as i32;
        self.top_row
            .set((self.top_row.get() - rows).clamp(-history, 0));
    }
}
