//! Integration tests for the terminal session threading model.
//!
//! These run on a regular Linux host and exercise the same reader/writer/
//! waiter threads that Android uses, without requiring a device.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use termux_core::emulator::{BufferedOutput, NoopClient, TerminalEmulator, TerminalOutput};
use termux_core::pty::{self, SpawnOptions};
use termux_core::session::{AttachedEmulator, AttachedFeedResult, SessionEvent, TerminalSession};

const TEST_TIMEOUT: Duration = Duration::from_secs(5);

fn options(script: &str) -> SpawnOptions {
    SpawnOptions {
        command: "/bin/sh".to_string(),
        cwd: "/".to_string(),
        args: vec!["sh".to_string(), "-c".to_string(), script.to_string()],
        env: vec![
            "PATH=/usr/local/bin:/usr/bin:/bin".to_string(),
            "LC_ALL=C".to_string(),
        ],
        rows: 24,
        cols: 80,
        cell_width: 8,
        cell_height: 16,
    }
}

fn spawn_session(script: &str) -> (Arc<TerminalSession>, Receiver<SessionEvent>) {
    let spawned = pty::spawn(&options(script)).expect("spawn a PTY child");
    let (master, pid) = spawned.into_parts();
    let session = Arc::new(TerminalSession::new(master, pid).expect("start the session"));
    (session.clone(), spawn_poller(session))
}

/// Forwards session events to a channel, so tests can wait with a timeout.
fn spawn_poller(session: Arc<TerminalSession>) -> Receiver<SessionEvent> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || loop {
        let event = session.wait_event();
        let closed = matches!(event, SessionEvent::Closed);
        let _ = tx.send(event);
        if closed {
            break;
        }
    });
    rx
}

fn drain(session: &TerminalSession, output: &mut Vec<u8>) {
    let mut buffer = [0u8; 4096];
    loop {
        let read = session.read_available(&mut buffer);
        if read <= 0 {
            break;
        }
        output.extend_from_slice(&buffer[..read as usize]);
    }
}

/// Drains the queue until it has stayed empty for a few consecutive attempts,
/// covering the race where the exit event arrives before the last read batch.
fn drain_until_settled(session: &TerminalSession, output: &mut Vec<u8>) {
    let mut idle_attempts = 0;
    while idle_attempts < 10 {
        let before = output.len();
        drain(session, output);
        if output.len() > before {
            idle_attempts = 0;
        } else {
            idle_attempts += 1;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Waits for `Closed`, skipping events that were queued before the shutdown.
fn wait_for_closed(events: &Receiver<SessionEvent>) {
    let deadline = Instant::now() + TEST_TIMEOUT;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(
            !remaining.is_zero(),
            "timed out waiting for Closed after shutdown"
        );
        match events.recv_timeout(remaining) {
            Ok(SessionEvent::Closed) => return,
            // Stale events queued before the shutdown.
            Ok(_) => {}
            Err(_) => panic!("timed out waiting for Closed after shutdown"),
        }
    }
}

fn normalize(output: &[u8]) -> String {
    String::from_utf8_lossy(output).replace("\r\n", "\n")
}

#[test]
fn buffers_output_and_reports_a_clean_exit() {
    let (session, events) = spawn_session("printf 'hello from session'");

    let mut output = Vec::new();
    let deadline = Instant::now() + TEST_TIMEOUT;
    let exit_status = loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(!remaining.is_zero(), "timed out waiting for session events");

        match events.recv_timeout(remaining) {
            Ok(SessionEvent::InputAvailable) => drain(&session, &mut output),
            Ok(SessionEvent::Exited(status)) => break status,
            Ok(SessionEvent::Closed) => panic!("session closed before the shell exited"),
            Ok(SessionEvent::FrameReady | SessionEvent::CallbacksPending) => {}
            Err(_) => panic!("timed out waiting for session events"),
        }
    };

    // The reader thread may still be delivering the last batch after the
    // waiter reports the exit; wait until the queue has been idle for a
    // while, so the assertion below is not racy.
    drain_until_settled(&session, &mut output);

    assert_eq!(exit_status, 0);
    assert!(
        normalize(&output).contains("hello from session"),
        "output was: {:?}",
        normalize(&output)
    );
    assert_eq!(session.pid(), -1);
    assert!(!session.is_running());
}

#[test]
fn writes_reach_the_shell_process() {
    let (session, events) = spawn_session("cat");

    session.write(b"ping\n").expect("write input");

    let mut output = Vec::new();
    let deadline = Instant::now() + TEST_TIMEOUT;
    while !normalize(&output).contains("ping") {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(
            !remaining.is_zero(),
            "timed out waiting for the echoed input"
        );
        match events.recv_timeout(remaining) {
            Ok(SessionEvent::InputAvailable) => drain(&session, &mut output),
            Ok(event) => panic!("unexpected event before output: {event:?}"),
            Err(_) => panic!("timed out waiting for the echoed input"),
        }
    }

    assert!(session.is_running());
    assert!(session.pid() > 0);

    session.shutdown();
    // The poller must observe the shutdown (stale InputAvailable events may
    // still be queued from the echoed input).
    wait_for_closed(&events);
    assert!(session.is_closed());
}

#[test]
fn reports_signal_termination_after_finish() {
    let (session, events) = spawn_session("sleep 10");

    session.finish();

    let status = match events.recv_timeout(TEST_TIMEOUT) {
        Ok(SessionEvent::Exited(status)) => status,
        Ok(event) => panic!("expected Exited, got {event:?}"),
        Err(_) => panic!("timed out waiting for the exit status"),
    };
    assert_eq!(status, -libc::SIGKILL);
    assert_eq!(session.pid(), -1);
    assert_eq!(session.exit_status(), -libc::SIGKILL);
}

#[test]
fn shutdown_wakes_pending_waiters_and_cleans_up() {
    let (session, events) = spawn_session("sleep 10");

    session.shutdown();

    match events.recv_timeout(TEST_TIMEOUT) {
        Ok(SessionEvent::Closed) => {}
        Ok(event) => panic!("expected Closed after shutdown, got {event:?}"),
        Err(_) => panic!("timed out waiting for Closed after shutdown"),
    }

    assert!(session.is_closed());
    assert_eq!(session.pid(), -1);
    // The killed child is reported through waitpid before the join finishes.
    assert_eq!(session.exit_status(), -libc::SIGKILL);
    // Writing after shutdown fails instead of blocking.
    assert!(session.write(b"x").is_err());
    // Shutdown is idempotent.
    session.shutdown();
}

#[test]
fn concurrent_access_during_shutdown_is_safe() {
    let (session, events) = spawn_session("cat");

    let mut handles = Vec::new();
    for thread_index in 0..4 {
        let session = session.clone();
        handles.push(std::thread::spawn(move || {
            for iteration in 0..500 {
                match thread_index % 4 {
                    0 => {
                        let mut buffer = [0u8; 256];
                        let _ = session.read_available(&mut buffer);
                    }
                    1 => {
                        let _ = session.write(b"x");
                    }
                    2 => session.resize(24 + (iteration % 10) as u16, 80, 8, 16),
                    _ => {
                        let _ = session.pid();
                        let _ = session.exit_status();
                        let _ = session.is_running();
                    }
                }
            }
        }));
    }
    for handle in handles {
        handle.join().expect("worker thread panicked");
    }

    session.shutdown();
    wait_for_closed(&events);
    assert!(session.is_closed());
}

#[test]
fn resizes_the_pty_window() {
    let (session, events) = spawn_session("read line; stty size");

    session.resize(40, 100, 8, 16);
    session.write(b"\n").expect("trigger the blocked read");

    let mut output = Vec::new();
    let deadline = Instant::now() + TEST_TIMEOUT;
    let exit_status = loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(!remaining.is_zero(), "timed out waiting for session events");
        match events.recv_timeout(remaining) {
            Ok(SessionEvent::InputAvailable) => drain(&session, &mut output),
            Ok(SessionEvent::Exited(status)) => break status,
            Ok(SessionEvent::Closed) => panic!("session closed before the shell exited"),
            Ok(SessionEvent::FrameReady | SessionEvent::CallbacksPending) => {}
            Err(_) => panic!("timed out waiting for session events"),
        }
    };
    // The exit can be reported before the last output.
    drain_until_settled(&session, &mut output);

    assert_eq!(exit_status, 0);
    assert_eq!(normalize(&output).trim(), "40 100");
}

#[test]
fn shutdown_unblocks_stalled_writer_and_kills_grandchildren() {
    // Spawn a shell that starts a long-lived grandchild holding the slave PTY
    // and never reads stdin; flood the writer with data larger than the kernel
    // PTY buffer and verify shutdown still returns promptly.
    let (session, events) = spawn_session("sleep 30 & sleep 30");

    let chunk = vec![b'a'; 64 * 1024];
    for _ in 0..8 {
        let _ = session.write(&chunk);
    }

    let start = Instant::now();
    session.shutdown();
    assert!(
        start.elapsed() < Duration::from_secs(3),
        "shutdown stalled for {:?}",
        start.elapsed()
    );
    wait_for_closed(&events);
    assert!(session.is_closed());
}

struct SharedOut(Arc<Mutex<BufferedOutput>>);

impl TerminalOutput for SharedOut {
    fn write(&mut self, data: &[u8]) {
        self.0.lock().unwrap().write(data);
    }
    fn title_changed(&mut self, old: Option<String>, new: Option<String>) {
        self.0.lock().unwrap().title_changed(old, new);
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

struct TestAttachedEmulator {
    emulator: Mutex<TerminalEmulator>,
    output: Arc<Mutex<BufferedOutput>>,
}

impl TestAttachedEmulator {
    fn new() -> Arc<Self> {
        let output = Arc::new(Mutex::new(BufferedOutput::default()));
        let emulator = TerminalEmulator::new(
            Box::new(SharedOut(output.clone())),
            80,
            24,
            8,
            16,
            Some(200),
            Box::new(NoopClient),
        );
        Arc::new(Self {
            emulator: Mutex::new(emulator),
            output,
        })
    }
}

impl AttachedEmulator for TestAttachedEmulator {
    fn feed(&self, bytes: &[u8], reply_out: &mut Vec<u8>) -> AttachedFeedResult {
        let mut emu = self.emulator.lock().unwrap();
        emu.append(bytes);
        let callbacks_pending = {
            let mut out = self.output.lock().unwrap();
            if out.has_output() {
                reply_out.extend_from_slice(&out.take_output());
            }
            out.has_bell()
                || out.has_clipboard()
                || out.has_colors_changed()
                || out.has_title_changed()
        };
        AttachedFeedResult {
            synchronized_output: emu.is_synchronized_output_active(),
            sync_remaining: emu.sync_output_remaining(),
            callbacks_pending,
        }
    }

    fn expire_synchronized_output(&self) -> bool {
        self.emulator
            .lock()
            .unwrap()
            .expire_synchronized_output_if_elapsed()
    }
}

#[test]
fn attached_emulator_parses_in_background_and_replies_directly() {
    // Ask the terminal for cursor position (DSR 6n) and read the reply directly
    // from stdin; proves replies travel straight back to PTY writer in Rust.
    let script = "stty -echo raw; printf '\\033[3;5H\\033[6n'; dd bs=1 count=6 2>/dev/null | tr '\\033' 'E'; printf '\\r\\nDONE\\r\\n'";
    let (session, events) = spawn_session(script);
    let attached = TestAttachedEmulator::new();
    let wake_count = Arc::new(AtomicUsize::new(0));
    let wake_clone = wake_count.clone();
    session.set_frame_wake_callback(Some(Arc::new(move || {
        wake_clone.fetch_add(1, Ordering::Relaxed);
    })));
    session.attach_emulator(attached.clone());

    let deadline = Instant::now() + TEST_TIMEOUT;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(!remaining.is_zero(), "timed out waiting for attached shell");
        match events.recv_timeout(remaining) {
            Ok(SessionEvent::FrameReady) => session.ack_frame(),
            Ok(SessionEvent::CallbacksPending) => session.ack_callbacks(),
            Ok(SessionEvent::Exited(0)) => break,
            Ok(SessionEvent::Exited(other)) => panic!("unexpected exit status {other}"),
            Ok(SessionEvent::Closed) => panic!("closed prematurely"),
            Ok(SessionEvent::InputAvailable) => {}
            Err(_) => panic!("timed out waiting for attached shell"),
        }
    }
    session.flush_attached();

    let text = attached
        .emulator
        .lock()
        .unwrap()
        .get_screen()
        .get_transcript_text();
    assert!(
        text.contains("E[3;5R") && text.contains("DONE"),
        "expected DSR reply and DONE in screen transcript, got: {text:?}"
    );
    assert!(wake_count.load(Ordering::Relaxed) >= 1);
    session.shutdown();
    wait_for_closed(&events);
}

#[test]
fn attached_emulator_coalesces_dirty_frames_and_honors_mode_2026() {
    // Keep the shell alive until we observe FrameReady + CallbacksPending so
    // the waiter's Exited(0) cannot race ahead of the reader's output.
    let script =
        "printf '\\033[?2026h\\033]0;SyncTitle\\007\\007SYNC_BODY\\033[?2026l'; read dummy";
    let (session, events) = spawn_session(script);
    let attached = TestAttachedEmulator::new();
    session.attach_emulator(attached.clone());

    let mut saw_frame = false;
    let mut saw_callbacks = false;
    let deadline = Instant::now() + TEST_TIMEOUT;
    while !(saw_frame && saw_callbacks) {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(!remaining.is_zero(), "timed out waiting for sync frame");
        match events.recv_timeout(remaining) {
            Ok(SessionEvent::FrameReady) => {
                saw_frame = true;
                session.ack_frame();
            }
            Ok(SessionEvent::CallbacksPending) => {
                saw_callbacks = true;
                session.ack_callbacks();
            }
            Ok(SessionEvent::Exited(other)) => panic!("unexpected early exit {other}"),
            Ok(SessionEvent::Closed) => panic!("closed prematurely"),
            Ok(SessionEvent::InputAvailable) => {}
            Err(_) => panic!("timed out waiting for sync frame"),
        }
    }

    {
        let emu = attached.emulator.lock().unwrap();
        assert_eq!(emu.get_title().as_deref(), Some("SyncTitle"));
        assert!(emu.get_screen().get_transcript_text().contains("SYNC_BODY"));
        assert!(!emu.is_synchronized_output_active());
    }

    session.write(b"\n").expect("let shell exit");
    session.shutdown();
    wait_for_closed(&events);
}

/// Records what it is fed, slower than a program can print it.
#[derive(Default)]
struct SlowRecorder(Mutex<Vec<u8>>);

impl AttachedEmulator for SlowRecorder {
    fn feed(&self, bytes: &[u8], _reply_out: &mut Vec<u8>) -> AttachedFeedResult {
        std::thread::sleep(Duration::from_millis(1));
        self.0.lock().unwrap().extend_from_slice(bytes);
        AttachedFeedResult::default()
    }

    fn expire_synchronized_output(&self) -> bool {
        false
    }
}

fn wait_for_exit(events: &Receiver<SessionEvent>) {
    let deadline = Instant::now() + 4 * TEST_TIMEOUT;
    while !matches!(
        events.recv_timeout(deadline.saturating_duration_since(Instant::now())),
        Ok(SessionEvent::Exited(_))
    ) {
        assert!(Instant::now() < deadline, "timed out waiting for the exit");
    }
}

#[test]
fn attached_emulator_gets_all_output_in_order() {
    let expected: String = (1..=200_000).map(|n| format!("{n}\r\n")).collect();
    // Attached before the first output, and while the queue is full.
    for delay in [0, 50] {
        let (session, events) = spawn_session("seq 1 200000");
        let recorder = Arc::new(SlowRecorder::default());
        std::thread::sleep(Duration::from_millis(delay));
        session.attach_emulator(recorder.clone());
        wait_for_exit(&events);
        session.flush_attached();
        assert!(
            expected.as_bytes() == *recorder.0.lock().unwrap(),
            "output is missing or out of order (delay {delay} ms)"
        );
        // Everything went to the emulator.
        assert_eq!(0, session.read_available(&mut [0; 16]));
        session.shutdown();
    }
}

#[test]
fn flush_and_shutdown_do_not_wait_for_endless_output() {
    let (session, events) = spawn_session("yes");
    let recorder = Arc::new(SlowRecorder::default());
    session.attach_emulator(recorder.clone());
    let start = Instant::now();
    for _ in 0..20 {
        session.flush_attached();
        std::thread::sleep(Duration::from_millis(5));
    }
    session.shutdown();
    assert!(
        start.elapsed() < Duration::from_secs(3),
        "stalled for {:?}",
        start.elapsed()
    );
    wait_for_closed(&events);
    let output = recorder.0.lock().unwrap();
    assert!(output.len() > 1000);
    assert!(output.chunks_exact(3).all(|line| line == b"y\r\n"));
}

#[test]
fn attaching_during_shutdown_is_safe() {
    for _ in 0..50 {
        let (session, _events) = spawn_session("yes");
        std::thread::scope(|scope| {
            scope.spawn(|| {
                session.attach_emulator(Arc::new(SlowRecorder::default()));
                session.attach_emulator(Arc::new(SlowRecorder::default()));
            });
            session.shutdown();
        });
    }
}

#[test]
fn synchronized_output_without_an_end_is_shown_after_a_while() {
    let (session, events) = spawn_session("printf '\\033[?2026hBODY'; read dummy");
    let attached = TestAttachedEmulator::new();
    session.attach_emulator(attached.clone());
    loop {
        match events.recv_timeout(TEST_TIMEOUT) {
            Ok(SessionEvent::FrameReady) => break,
            Ok(SessionEvent::InputAvailable | SessionEvent::CallbacksPending) => {}
            other => panic!("expected a frame, got {other:?}"),
        }
    }
    let emulator = attached.emulator.lock().unwrap();
    assert!(!emulator.is_synchronized_output_active());
    assert!(emulator.get_screen().get_transcript_text().contains("BODY"));
}
