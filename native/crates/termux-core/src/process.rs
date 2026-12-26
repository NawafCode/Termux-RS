//! Runs commands without a terminal and collects what they write.
//!
//! Replaces `Runtime.exec()` and the threads that read its streams. See the
//! notes on fork safety in [`crate::pty`], which apply here as well.

use std::ffi::{CString, OsStr};
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::raw::{c_char, c_int};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::ptr;

use crate::pty::{collect_open_fds, last_os_error, set_environment};

/// A running command. Dropping it closes the pipes but does not stop the command.
#[derive(Debug)]
pub struct Process {
    pub pid: i32,
    pub stdin: OwnedFd,
    pub stdout: OwnedFd,
    pub stderr: OwnedFd,
}

/// The stream that a line was read from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stream {
    Stdout,
    Stderr,
}

/// What [`collect`] reports while a command runs.
#[derive(Debug, PartialEq)]
pub enum Event<'a> {
    /// Complete lines, each with a `\n` at the end.
    Output(Stream, &'a str),
    /// The command ended. Its id is free for other processes once this is handled.
    Ended,
    /// The command ended with this code. Programs it started can still write.
    Exit(i32),
}

/// Starts `args[0]` in `cwd` with the variables in `env`, which are `NAME=value`.
///
/// A program without a slash is searched for in the `PATH` of this process. Fails with
/// the error of the child if the directory or the program cannot be used.
pub fn spawn(args: &[String], env: &[String], cwd: &str) -> io::Result<Process> {
    let programs = program_paths(args.first().map_or("", String::as_str));
    let programs = c_strings(programs)?;
    let args = c_strings(args.to_vec())?;
    let env = c_strings(env.to_vec())?;
    let cwd = CString::new(cwd)?;
    let programs = pointers(&programs);
    let args = pointers(&args);
    let mut env: Vec<*mut c_char> = pointers(&env)
        .iter()
        .map(|entry| entry.cast_mut())
        .collect();

    let (child_stdin, stdin) = pipe()?;
    let (stdout, child_stdout) = pipe()?;
    let (stderr, child_stderr) = pipe()?;
    // Closed when the program starts. Otherwise the child writes its error to it.
    let (failure, child_failure) = pipe()?;
    let child = Child {
        programs: programs.as_ptr(),
        args: args.as_ptr(),
        env: env.as_mut_ptr(),
        cwd: cwd.as_ptr(),
        streams: [
            child_stdin.as_raw_fd(),
            child_stdout.as_raw_fd(),
            child_stderr.as_raw_fd(),
        ],
        failure: child_failure.as_raw_fd(),
    };
    let open_fds = collect_open_fds()?;

    // SAFETY: the child only makes async-signal-safe calls on memory prepared above.
    let pid = unsafe { libc::fork() };
    if pid < 0 {
        return Err(io::Error::last_os_error());
    }
    if pid == 0 {
        // SAFETY: this is the child, and all pointers are valid in it.
        unsafe { child.run(&open_fds) }
    }

    drop((child_stdin, child_stdout, child_stderr, child_failure));
    let mut errno = [0; 4];
    if File::from(failure).read_exact(&mut errno).is_ok() {
        wait(pid);
        return Err(io::Error::from_raw_os_error(i32::from_ne_bytes(errno)));
    }
    Ok(Process {
        pid,
        stdin,
        stdout,
        stderr,
    })
}

/// The paths at which to look for a program.
fn program_paths(program: &str) -> Vec<Vec<u8>> {
    if program.contains('/') || program.is_empty() {
        return vec![program.as_bytes().to_vec()];
    }
    let path = std::env::var_os("PATH").unwrap_or_else(|| "/system/bin:/bin:/usr/bin".into());
    path.as_bytes()
        .split(|byte| *byte == b':')
        .map(|directory| {
            let directory = if directory.is_empty() {
                b"."
            } else {
                directory
            };
            let path = Path::new(OsStr::from_bytes(directory)).join(program);
            path.into_os_string().as_bytes().to_vec()
        })
        .collect()
}

fn c_strings<T: Into<Vec<u8>>>(texts: Vec<T>) -> io::Result<Vec<CString>> {
    Ok(texts
        .into_iter()
        .map(CString::new)
        .collect::<Result<_, _>>()?)
}

/// Pointers to the texts, with null at the end.
fn pointers(texts: &[CString]) -> Vec<*const c_char> {
    texts
        .iter()
        .map(|text| text.as_ptr())
        .chain([ptr::null()])
        .collect()
}

/// Creates a pipe that programs do not inherit. Returns the ends to read and to write.
fn pipe() -> io::Result<(OwnedFd, OwnedFd)> {
    let mut fds = [0; 2];
    // SAFETY: `fds` has room for the two descriptors, which nothing else owns.
    unsafe {
        if libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok((OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])))
    }
}

/// What the child needs between `fork` and `exec`.
struct Child {
    programs: *const *const c_char,
    args: *const *const c_char,
    env: *mut *mut c_char,
    cwd: *const c_char,
    streams: [RawFd; 3],
    failure: RawFd,
}

impl Child {
    /// Starts the program, or writes the error to `failure`.
    ///
    /// Unlike in a terminal, the program keeps the blocked and ignored signals of the
    /// thread, as programs started by Java do.
    ///
    /// # Safety
    ///
    /// Must be called in a new child process, with pointers that are valid there.
    unsafe fn run(&self, open_fds: &[RawFd]) -> ! {
        for (target, fd) in self.streams.iter().enumerate() {
            libc::dup2(*fd, target as RawFd);
        }
        for fd in open_fds {
            if *fd > libc::STDERR_FILENO && *fd != self.failure {
                libc::close(*fd);
            }
        }
        let mut errno = 0;
        if libc::chdir(self.cwd) != 0 {
            errno = last_os_error();
        } else {
            set_environment(self.env);
            let mut program = self.programs;
            while !(*program).is_null() {
                // Also runs scripts that do not name an interpreter.
                libc::execvp(*program, self.args);
                let error = last_os_error();
                // That a program may not be run matters more than that others are missing.
                if errno != libc::EACCES {
                    errno = error;
                }
                if !matches!(error, libc::EACCES | libc::ENOENT | libc::ENOTDIR) {
                    break;
                }
                program = program.add(1);
            }
        }
        let bytes = errno.to_ne_bytes();
        libc::write(self.failure, bytes.as_ptr().cast(), bytes.len());
        libc::_exit(127);
    }
}

/// Waits for a child and returns its exit code, or 128 and the signal that ended it.
fn wait(pid: i32) -> i32 {
    let mut status: c_int = 0;
    // SAFETY: `status` is valid for the call.
    while unsafe { libc::waitpid(pid, &mut status, 0) } < 0 {
        if io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            return 0;
        }
    }
    if libc::WIFSIGNALED(status) {
        128 + libc::WTERMSIG(status)
    } else {
        libc::WEXITSTATUS(status)
    }
}

/// A child that has to be waited for, so that it does not stay behind as a zombie.
struct Running {
    pid: i32,
}

impl Running {
    /// Frees the id of the child, which must have ended, and returns its exit code.
    fn reap(self) -> i32 {
        let pid = self.pid;
        std::mem::forget(self);
        wait(pid)
    }
}

impl Drop for Running {
    /// Nobody asks for the exit code any more, but the child may still run.
    fn drop(&mut self) {
        let pid = self.pid;
        let _ = std::thread::Builder::new()
            .name(format!("wait-{pid}"))
            .spawn(move || wait(pid));
    }
}

/// Waits until a child ended, but leaves its id in use.
fn wait_for_end(pid: i32) {
    // SAFETY: `siginfo_t` is plain data for which zeros are valid.
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    let options = libc::WEXITED | libc::WNOWAIT;
    // SAFETY: `info` is valid for the call.
    while unsafe { libc::waitid(libc::P_PID, pid as libc::id_t, &mut info, options) } < 0 {
        if io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            return;
        }
    }
}

/// Splits what a command writes into lines, as `BufferedReader.readLine()` does.
struct Lines {
    stream: Stream,
    pipe: Option<File>,
    /// The start of a line that has no end yet.
    rest: Vec<u8>,
    /// Whether the last byte was `\r`, so that a `\n` belongs to the same end of line.
    after_return: bool,
}

impl Lines {
    fn new(stream: Stream, pipe: OwnedFd) -> Self {
        Self {
            stream,
            pipe: Some(File::from(pipe)),
            rest: Vec::new(),
            after_return: false,
        }
    }

    /// Reads once and returns the lines that are complete. At the end the rest is a line.
    fn read(&mut self, buffer: &mut [u8]) -> String {
        let length = match &mut self.pipe {
            None => return String::new(),
            Some(pipe) => match pipe.read(buffer) {
                Err(error) if error.kind() == io::ErrorKind::Interrupted => return String::new(),
                result => result.unwrap_or(0),
            },
        };
        if length == 0 {
            self.pipe = None;
            if !self.rest.is_empty() {
                self.rest.push(b'\n');
            }
            return self.take(self.rest.len());
        }
        let mut end = 0;
        for byte in &buffer[..length] {
            let is_second = *byte == b'\n' && self.after_return;
            self.after_return = *byte == b'\r';
            if is_second {
                continue;
            }
            if matches!(byte, b'\n' | b'\r') {
                self.rest.push(b'\n');
                end = self.rest.len();
            } else {
                self.rest.push(*byte);
            }
        }
        self.take(end)
    }

    fn take(&mut self, length: usize) -> String {
        let lines: Vec<u8> = self.rest.drain(..length).collect();
        String::from_utf8(lines)
            .unwrap_or_else(|error| String::from_utf8_lossy(error.as_bytes()).into_owned())
    }
}

/// Input for a command, written while its output is read so that neither side waits.
struct Input {
    pipe: File,
    text: Vec<u8>,
    written: usize,
}

impl Input {
    fn new(pipe: OwnedFd, text: Vec<u8>) -> io::Result<Self> {
        // SAFETY: the calls only change the flags of an open descriptor.
        unsafe {
            let flags = libc::fcntl(pipe.as_raw_fd(), libc::F_GETFL);
            if flags < 0
                || libc::fcntl(pipe.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK) < 0
            {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(Self {
            pipe: File::from(pipe),
            text,
            written: 0,
        })
    }

    /// Writes what the pipe takes. Returns whether there is more to write.
    fn write(&mut self) -> bool {
        match self.pipe.write(&self.text[self.written..]) {
            Ok(length) => {
                self.written += length;
                self.written < self.text.len()
            }
            Err(error) => matches!(
                error.kind(),
                io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock
            ),
            // Any other error means that the command does not read its input, which is fine.
        }
    }
}

/// Writes `input` to a command and reads its output until it ended and closed its streams.
///
/// With `by_line`, every line is an event of its own. The caller has to close the input
/// if there is no `input` here. Stops early if `report` returns `None`.
pub fn collect(
    pid: i32,
    input: Option<(OwnedFd, Vec<u8>)>,
    stdout: OwnedFd,
    stderr: OwnedFd,
    by_line: bool,
    mut report: impl FnMut(Event) -> Option<()>,
) -> io::Result<()> {
    let mut running = Some(Running { pid });
    let mut input = input
        .map(|(pipe, text)| Input::new(pipe, text))
        .transpose()?;
    let mut outputs = [
        Lines::new(Stream::Stdout, stdout),
        Lines::new(Stream::Stderr, stderr),
    ];
    // Closed when the command ended.
    let (exit, exit_writer) = pipe()?;
    let mut exit = Some(exit);
    std::thread::Builder::new()
        .name(format!("wait-{pid}"))
        .spawn(move || {
            wait_for_end(pid);
            drop(exit_writer);
        })?;

    let mut buffer = vec![0; 64 * 1024];
    while exit.is_some() || outputs.iter().any(|output| output.pipe.is_some()) {
        fn fd(file: Option<&impl AsRawFd>) -> RawFd {
            file.map_or(-1, AsRawFd::as_raw_fd)
        }
        let poll = |fd, events| libc::pollfd {
            fd,
            events,
            revents: 0,
        };
        // A negative descriptor is skipped.
        let mut polled = [
            poll(fd(outputs[0].pipe.as_ref()), libc::POLLIN),
            poll(fd(outputs[1].pipe.as_ref()), libc::POLLIN),
            poll(fd(exit.as_ref()), libc::POLLIN),
            poll(fd(input.as_ref().map(|input| &input.pipe)), libc::POLLOUT),
        ];
        // SAFETY: `polled` is valid for the call and has the given length.
        if unsafe { libc::poll(polled.as_mut_ptr(), polled.len() as _, -1) } < 0 {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(error);
        }

        if polled[3].revents != 0 && !input.as_mut().is_some_and(Input::write) {
            // Tells the command that there is no more input.
            input = None;
        }
        for (output, polled) in outputs.iter_mut().zip(&polled) {
            if polled.revents == 0 {
                continue;
            }
            let lines = output.read(&mut buffer);
            let parts: Vec<&str> = match by_line {
                true => lines.split_inclusive('\n').collect(),
                false if lines.is_empty() => Vec::new(),
                false => vec![&lines],
            };
            for part in parts {
                if report(Event::Output(output.stream, part)).is_none() {
                    return Ok(());
                }
            }
        }
        if polled[2].revents != 0 {
            exit = None;
            input = None;
            // Must be known before the id is free, so that no signal goes to another process.
            if report(Event::Ended).is_none() {
                return Ok(());
            }
            let code = running.take().map_or(0, Running::reap);
            if report(Event::Exit(code)).is_none() {
                return Ok(());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs a script and returns the exit code and both outputs.
    fn run(script: &str, input: Option<Vec<u8>>) -> (i32, String, String) {
        let args = ["/bin/sh", "-c", script].map(str::to_owned);
        let process = spawn(&args, &["A=value".to_owned()], "/").unwrap();
        let (mut code, mut stdout, mut stderr) = (-1, String::new(), String::new());
        let input = input.map(|text| (process.stdin, text));
        let report = |event: Event| {
            match event {
                Event::Output(Stream::Stdout, text) => stdout += text,
                Event::Output(Stream::Stderr, text) => stderr += text,
                Event::Ended => {}
                Event::Exit(exit) => code = exit,
            }
            Some(())
        };
        collect(
            process.pid,
            input,
            process.stdout,
            process.stderr,
            false,
            report,
        )
        .unwrap();
        (code, stdout, stderr)
    }

    #[test]
    fn output_code_and_environment() {
        let (code, stdout, stderr) = run("echo $A; pwd; echo error >&2; exit 3", None);
        assert_eq!(
            (code, stdout.as_str(), stderr.as_str()),
            (3, "value\n/\n", "error\n")
        );
        assert_eq!(run("kill -9 $$", None).0, 137);
    }

    #[test]
    fn the_id_is_in_use_until_the_end_is_reported() {
        // What the command leaves behind keeps the output open after its end.
        let args = ["/bin/sh", "-c", "sleep 0.3 & exit 5"].map(str::to_owned);
        let process = spawn(&args, &[], "/").unwrap();
        let pid = process.pid;
        // SAFETY: signal 0 only checks whether the process exists.
        let exists = || unsafe { libc::kill(pid, 0) } == 0;
        let mut events = Vec::new();
        collect(pid, None, process.stdout, process.stderr, false, |event| {
            events.push(match event {
                Event::Output(..) => ("output", exists()),
                Event::Ended => ("ended", exists()),
                Event::Exit(code) => {
                    assert_eq!(code, 5);
                    ("exit", exists())
                }
            });
            Some(())
        })
        .unwrap();
        assert_eq!(events, [("ended", true), ("exit", false)]);
    }

    #[test]
    fn a_command_is_waited_for_if_nobody_listens() {
        let args = ["/bin/sh", "-c", "echo a; sleep 0.1"].map(str::to_owned);
        let process = spawn(&args, &[], "/").unwrap();
        let pid = process.pid;
        collect(pid, None, process.stdout, process.stderr, false, |_| None).unwrap();
        // SAFETY: signal 0 only checks whether the process exists.
        let exists = || unsafe { libc::kill(pid, 0) } == 0;
        let start = std::time::Instant::now();
        while exists() {
            assert!(start.elapsed().as_secs() < 10, "still a zombie");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    #[test]
    fn ends_of_lines_are_unified() {
        let (_, stdout, _) = run("printf 'a\\r\\nb\\rc\\n\\nd'", None);
        assert_eq!(stdout, "a\nb\nc\n\nd\n");
        let (_, stdout, _) = run("printf '\\377x\\303'", None);
        assert_eq!(stdout, "\u{fffd}x\u{fffd}\n");
    }

    #[test]
    fn large_input_and_output_do_not_block() {
        let input = b"0123456789abcde\n".repeat(64 * 1024);
        let (code, stdout, _) = run("cat", Some(input.clone()));
        assert_eq!((code, stdout.len()), (0, input.len()));
        // The command does not read its input.
        assert_eq!(run("exit 4", Some(input)).0, 4);
    }

    #[test]
    fn errors_of_the_child_are_returned() {
        let error = |program: &str, cwd| {
            let error = spawn(&[program.to_owned()], &[], cwd).unwrap_err();
            error.raw_os_error()
        };
        assert_eq!(error("/missing", "/"), Some(libc::ENOENT));
        assert_eq!(error("missing-program", "/"), Some(libc::ENOENT));
        assert_eq!(error("/bin/sh", "/missing"), Some(libc::ENOENT));
        assert_eq!(error("/etc/passwd", "/"), Some(libc::EACCES));
    }

    #[test]
    fn the_child_inherits_no_other_files() {
        let _open = File::open("/dev/null").unwrap();
        let (_, stdout, _) = run("ls /proc/$$/fd | tr '\\n' ' '", None);
        let fds: Vec<i32> = stdout
            .split_whitespace()
            .filter_map(|fd| fd.parse().ok())
            .collect();
        assert!(fds.iter().all(|fd| *fd <= 2 || *fd >= 10), "{fds:?}");
    }
}
