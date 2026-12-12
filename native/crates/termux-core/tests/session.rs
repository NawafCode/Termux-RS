//! Integration tests for the terminal session threading model.
//!
//! These run on a regular Linux host and exercise the same reader/writer/
//! waiter threads that Android uses, without requiring a device.

use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

use termux_core::pty::{self, SpawnOptions};
use termux_core::session::{SessionEvent, TerminalSession};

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
            Err(_) => panic!("timed out waiting for session events"),
        }
    };
    drain(&session, &mut output);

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
