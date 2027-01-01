//! Runs a command in a session, as the app does but without drawing, and reports how
//! long it took. Shows the speed of the PTY, the queue and the parser together.
//!
//! Compare it with kitty, which has to run in a window of the same size:
//!
//! ```sh
//! cargo run --release -p termux-core --example pty_speed -- kitten __benchmark__ -o termux.json
//! kitty -o remember_window_size=no -o initial_window_width=120c \
//!     -o initial_window_height=40c kitten __benchmark__ -o kitty.json
//! ```

use std::sync::{Arc, Mutex};
use std::time::Instant;

use termux_core::emulator::{BufferedOutput, NoopClient, TerminalEmulator, TerminalOutput};
use termux_core::fair_mutex::FairMutex;
use termux_core::pty::{self, SpawnOptions};
use termux_core::session::{AttachedEmulator, AttachedFeedResult, SessionEvent, TerminalSession};

const COLUMNS: u16 = 120;
const ROWS: u16 = 40;
/// Like `FEED_CHUNK_BYTES` of the app.
const CHUNK_BYTES: usize = 8 * 1024;

#[derive(Clone, Default)]
struct SharedOutput(Arc<Mutex<BufferedOutput>>);

impl TerminalOutput for SharedOutput {
    fn write(&mut self, data: &[u8]) {
        self.0.lock().unwrap().write(data);
    }
    fn title_changed(&mut self, _old_title: Option<String>, _new_title: Option<String>) {}
    fn on_copy_text_to_clipboard(&mut self, _text: String) {}
    fn on_paste_text_from_clipboard(&mut self) {}
    fn on_bell(&mut self) {}
    fn on_colors_changed(&mut self) {}
}

struct Screen {
    emulator: FairMutex<TerminalEmulator>,
    output: SharedOutput,
}

impl AttachedEmulator for Screen {
    fn feed(&self, bytes: &[u8], reply_out: &mut Vec<u8>) -> AttachedFeedResult {
        let mut result = AttachedFeedResult::default();
        for chunk in bytes.chunks(CHUNK_BYTES) {
            let mut emulator = self.emulator.lock().unwrap();
            emulator.append(chunk);
            result.synchronized_output = emulator.is_synchronized_output_active();
            result.sync_remaining = emulator.sync_output_remaining();
        }
        reply_out.extend_from_slice(&self.output.0.lock().unwrap().take_output());
        result
    }

    fn expire_synchronized_output(&self) -> bool {
        self.emulator
            .lock()
            .unwrap()
            .expire_synchronized_output_if_elapsed()
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(command) = args.first().cloned() else {
        eprintln!("usage: pty_speed COMMAND [ARGUMENT...]");
        std::process::exit(2);
    };
    let output = SharedOutput::default();
    let emulator = TerminalEmulator::new(
        Box::new(output.clone()),
        COLUMNS.into(),
        ROWS.into(),
        10,
        20,
        Some(2_000),
        Box::new(NoopClient),
    );
    let screen = Arc::new(Screen {
        emulator: FairMutex::new(emulator),
        output,
    });

    let started = Instant::now();
    let spawned = pty::spawn(&SpawnOptions {
        command,
        cwd: std::env::current_dir()
            .expect("a working directory")
            .to_string_lossy()
            .into_owned(),
        args,
        env: std::env::vars()
            .filter(|(name, _)| name != "TERM")
            .map(|(name, value)| format!("{name}={value}"))
            .chain(["TERM=xterm-256color".to_string()])
            .collect(),
        rows: ROWS,
        cols: COLUMNS,
        cell_width: 10,
        cell_height: 20,
    })
    .expect("start the command");
    let (master, pid) = spawned.into_parts();
    let session = TerminalSession::new(master, pid).expect("start the session");
    session.attach_emulator(screen.clone());
    let status = loop {
        match session.wait_event() {
            SessionEvent::Exited(status) => break status,
            SessionEvent::FrameReady => session.ack_frame(),
            _ => {}
        }
    };
    session.flush_attached();
    let elapsed = started.elapsed();
    session.shutdown();

    let emulator = screen.emulator.lock().unwrap();
    println!(
        "{}",
        emulator
            .get_screen()
            .get_transcript_text_without_joined_lines()
    );
    println!("status {status}, {:.3} s", elapsed.as_secs_f64());
}
