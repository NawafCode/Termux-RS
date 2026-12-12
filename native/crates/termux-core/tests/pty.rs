//! Integration tests for the PTY layer.
//!
//! These run on a regular Linux host and exercise the same `fork`/`exec` code
//! path that Android uses, without requiring a device.

use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::time::{Duration, Instant};

use termux_core::pty::{self, SpawnOptions};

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

fn spawn(script: &str) -> (File, i32) {
    let spawned = pty::spawn(&options(script)).expect("spawn a PTY child");
    let (master, pid) = spawned.into_parts();
    (File::from(master), pid)
}

fn spawn_with(options: SpawnOptions) -> (File, i32) {
    let spawned = pty::spawn(&options).expect("spawn a PTY child");
    let (master, pid) = spawned.into_parts();
    (File::from(master), pid)
}

/// Reads the PTY until the child closes it, failing the test on a hang.
fn read_until_eof(file: &mut File) -> Vec<u8> {
    let deadline = Instant::now() + TEST_TIMEOUT;
    let mut output = Vec::new();
    let mut buffer = [0u8; 4096];

    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(!remaining.is_zero(), "timed out waiting for PTY output");

        let mut poll_fd = libc::pollfd {
            fd: file.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        let timeout_ms = remaining.as_millis().min(i32::MAX as u128) as i32;

        // SAFETY: poll operates on a valid descriptor owned by `file`.
        let result = unsafe { libc::poll(&mut poll_fd, 1, timeout_ms) };
        if result < 0 {
            let error = std::io::Error::last_os_error();
            if error.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            panic!("poll() failed: {error}");
        }
        assert!(result > 0, "timed out waiting for PTY output");

        match file.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => output.extend_from_slice(&buffer[..read]),
            // Linux reports EIO on a PTY master once the last slave descriptor
            // is closed; that is the normal end-of-stream condition.
            Err(error) if error.raw_os_error() == Some(libc::EIO) => break,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => panic!("failed to read PTY output: {error}"),
        }
    }

    output
}

fn normalize(output: &[u8]) -> String {
    String::from_utf8_lossy(output).replace("\r\n", "\n")
}

#[test]
fn echoes_output_and_exits_cleanly() {
    let (mut master, pid) = spawn("printf 'hello from pty'");
    let output = read_until_eof(&mut master);

    assert_eq!(pty::wait_for(pid), 0);
    assert!(normalize(&output).contains("hello from pty"));
}

#[test]
fn reports_the_exit_status() {
    let (mut master, pid) = spawn("exit 7");
    let _ = read_until_eof(&mut master);

    assert_eq!(pty::wait_for(pid), 7);
}

#[test]
fn reports_signal_termination() {
    let (mut master, pid) = spawn("kill -TERM $$");
    let _ = read_until_eof(&mut master);

    assert_eq!(pty::wait_for(pid), -15);
}

#[test]
fn uses_the_requested_environment() {
    let mut options = options("printf '%s' \"$TERMUX_RUST_TEST\"");
    options.env = vec!["TERMUX_RUST_TEST=environment-ok".to_string()];

    let (mut master, pid) = spawn_with(options);
    let output = read_until_eof(&mut master);

    assert_eq!(pty::wait_for(pid), 0);
    assert!(normalize(&output).contains("environment-ok"));
}

#[test]
fn uses_the_requested_working_directory() {
    let mut options = options("pwd");
    options.cwd = "/tmp".to_string();

    let (mut master, pid) = spawn_with(options);
    let output = read_until_eof(&mut master);

    assert_eq!(pty::wait_for(pid), 0);
    assert_eq!(normalize(&output).trim(), "/tmp");
}

#[test]
fn applies_the_initial_window_size() {
    let (mut master, pid) = spawn("stty size");
    let output = read_until_eof(&mut master);

    assert_eq!(pty::wait_for(pid), 0);
    assert_eq!(normalize(&output).trim(), "24 80");
}

#[test]
fn resizes_a_running_pty() {
    let (mut master, pid) = spawn("read line; stty size");

    pty::resize(master.as_raw_fd(), 40, 100, 8, 16).expect("resize the PTY");
    master.write_all(b"\n").expect("trigger the blocked read");

    let output = read_until_eof(&mut master);
    assert_eq!(pty::wait_for(pid), 0);
    assert_eq!(normalize(&output).trim(), "40 100");
}

#[test]
fn reports_exec_failures() {
    let mut options = options("true");
    options.command = "/definitely/not/a/command".to_string();

    let (mut master, pid) = spawn_with(options);
    let output = read_until_eof(&mut master);

    assert_eq!(pty::wait_for(pid), 1);
    assert!(normalize(&output).contains("exec(\"/definitely/not/a/command\") failed"));
}

#[test]
fn reports_a_missing_working_directory_but_still_runs() {
    let mut options = options("pwd");
    options.cwd = "/definitely/not/a/directory".to_string();

    let (mut master, pid) = spawn_with(options);
    let output = read_until_eof(&mut master);

    assert_eq!(pty::wait_for(pid), 0);
    assert!(normalize(&output).contains("chdir(\"/definitely/not/a/directory\") failed"));
}

#[test]
fn falls_back_to_env_shell_when_command_is_missing() {
    let mut options = options("ignored");
    options.command = "/definitely/not/a/shell".to_string();
    options.args = vec!["-login".to_string()];
    options
        .env
        .push("TERMUX_APP_EXEC_FALLBACK=/bin/sh".to_string());

    let (mut master, pid) = spawn_with(options);
    master
        .write_all(b"echo fallback-active; exit 0\n")
        .expect("write to fallback shell");
    let output = read_until_eof(&mut master);

    assert_eq!(pty::wait_for(pid), 0);
    let text = normalize(&output);
    assert!(
        text.contains("exec(\"/definitely/not/a/shell\") failed: errno="),
        "missing exec diagnostic in output: {text:?}"
    );
    assert!(
        text.contains("fallback-active"),
        "fallback shell did not run; output: {text:?}"
    );
}

#[test]
fn ignores_empty_exec_fallback() {
    let mut options = options("ignored");
    options.command = "/definitely/not/a/shell".to_string();
    options.args = vec!["-login".to_string()];
    options.env.push("TERMUX_APP_EXEC_FALLBACK=".to_string());

    let (mut master, pid) = spawn_with(options);
    let output = read_until_eof(&mut master);

    assert_eq!(pty::wait_for(pid), 1);
    let text = normalize(&output);
    assert!(text.contains("exec(\"/definitely/not/a/shell\") failed: errno="));
    assert!(!text.contains("fallback exec"));
}
