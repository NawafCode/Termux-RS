//! Pseudoterminal primitives used to run shell sessions.
//!
//! This module is the safe Rust replacement for the former
//! `terminal-emulator/src/main/jni/termux.c`. It keeps the observable behavior
//! (PTY setup, `fork`/`execvp`, window size updates and wait status reporting)
//! without the manual memory management of the C implementation.
//!
//! # Fork safety
//!
//! `fork(2)` duplicates a process that, inside the Android app, is multi
//! threaded and hosts the ART runtime. Only async-signal-safe operations are
//! allowed between `fork` and `exec`, so the child path of [`spawn`]:
//!
//! * performs no heap allocation and takes no locks,
//! * never touches `JNIEnv` or any JNI object,
//! * only calls libc functions on memory prepared before the fork.

use std::ffi::{CStr, CString};
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::raw::{c_char, c_int};
use std::ptr;

#[cfg(not(unix))]
compile_error!("termux-core requires a Unix-like target");

/// Path of the PTY master multiplexer on Linux and Android.
const PTM_PATH: &CStr = c"/dev/ptmx";

/// Options for spawning a command attached to a new pseudoterminal.
///
/// The fields mirror the arguments of the original `JNI.createSubprocess`
/// method so the JNI layer stays a thin translation layer.
#[derive(Debug, Clone)]
pub struct SpawnOptions {
    /// The executable to run (looked up in `PATH` like `execvp(3)`).
    pub command: String,
    /// The initial working directory of the child.
    pub cwd: String,
    /// The argument vector. The first entry is the process name (`argv[0]`).
    pub args: Vec<String>,
    /// Environment entries in `KEY=VALUE` form.
    pub env: Vec<String>,
    /// Initial terminal rows.
    pub rows: u16,
    /// Initial terminal columns.
    pub cols: u16,
    /// Width of a character cell in pixels (stored in the PTY `winsize`).
    pub cell_width: u16,
    /// Height of a character cell in pixels (stored in the PTY `winsize`).
    pub cell_height: u16,
}

/// A running child process attached to a PTY master.
///
/// Dropping this value closes the master side of the PTY. Use
/// [`SpawnedPty::into_parts`] when ownership of the descriptor must be passed
/// to another layer (for example to the Java `TerminalSession`).
#[derive(Debug)]
pub struct SpawnedPty {
    master: OwnedFd,
    pid: libc::pid_t,
}

impl SpawnedPty {
    /// The PTY master file descriptor.
    pub fn master_fd(&self) -> RawFd {
        self.master.as_raw_fd()
    }

    /// The process id of the child shell.
    pub fn pid(&self) -> i32 {
        self.pid
    }

    /// Splits the value into the owned PTY master and the child process id.
    pub fn into_parts(self) -> (OwnedFd, i32) {
        let SpawnedPty { master, pid } = self;
        (master, pid)
    }
}

/// Spawns `options.command` with a new pseudoterminal as its controlling
/// terminal and standard input/output/error.
///
/// The child inherits the requested working directory and environment, and all
/// other file descriptors inherited from the parent are closed.
pub fn spawn(options: &SpawnOptions) -> io::Result<SpawnedPty> {
    let master = open_master(options)?;
    let slave_path = slave_name(master.as_raw_fd())?;

    let command = to_c_string(&options.command, "command")?;
    let cwd = to_c_string(&options.cwd, "cwd")?;
    let args = build_argv(options)?;
    let env = build_env(&options.env)?;

    // These vectors are only read after `fork`, and they live in the parent's
    // heap until then. The child must not allocate, so the pointers are fully
    // prepared up front.
    let argv_ptrs: Vec<*const c_char> = args
        .iter()
        .map(|value| value.as_ptr())
        .chain(std::iter::once(ptr::null()))
        .collect();
    let env_ptrs: Vec<*mut c_char> = env
        .iter()
        .map(|value| value.as_ptr() as *mut c_char)
        .chain(std::iter::once(ptr::null_mut()))
        .collect();

    // Collect the inherited descriptors before forking so the child can close
    // them with plain `close(2)` calls instead of scanning `/proc/self/fd`
    // (which allocates) after the fork.
    let inherited_fds = collect_open_fds()?;

    // SAFETY: the child branch below only performs async-signal-safe libc
    // calls on memory owned by this process at the time of the fork.
    let pid = unsafe { libc::fork() };
    if pid < 0 {
        return Err(io::Error::last_os_error());
    }

    if pid > 0 {
        return Ok(SpawnedPty { master, pid });
    }

    // SAFETY: this runs in the freshly created child. `exec_child` never
    // returns: it either execs the command or terminates with `_exit`.
    unsafe {
        exec_child(
            master.as_raw_fd(),
            slave_path.as_ptr(),
            command.as_ptr(),
            argv_ptrs.as_ptr(),
            env_ptrs.as_ptr(),
            cwd.as_ptr(),
            inherited_fds.as_ptr(),
            inherited_fds.len(),
        )
    }
}

/// Updates the window size of a PTY, which lets programs learn how large their
/// screen is.
pub fn resize(
    fd: RawFd,
    rows: u16,
    cols: u16,
    cell_width: u16,
    cell_height: u16,
) -> io::Result<()> {
    let size = libc::winsize {
        ws_row: rows,
        ws_col: cols,
        ws_xpixel: cols.wrapping_mul(cell_width),
        ws_ypixel: rows.wrapping_mul(cell_height),
    };

    // SAFETY: TIOCSWINSZ expects a pointer to a `struct winsize`.
    let result = unsafe { libc::ioctl(fd, libc::TIOCSWINSZ as _, &size) };
    if result < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// Enables UTF-8 input mode on an already open PTY, if it is not enabled yet.
pub fn set_utf8_mode(fd: RawFd) -> io::Result<()> {
    let mut termios: libc::termios = unsafe { std::mem::zeroed() };
    // SAFETY: tcgetattr/tcsetattr operate on a caller-provided PTY descriptor.
    if unsafe { libc::tcgetattr(fd, &mut termios) } != 0 {
        return Err(io::Error::last_os_error());
    }

    if termios.c_iflag & libc::IUTF8 == 0 {
        termios.c_iflag |= libc::IUTF8;
        if unsafe { libc::tcsetattr(fd, libc::TCSANOW, &termios) } != 0 {
            return Err(io::Error::last_os_error());
        }
    }

    Ok(())
}

/// Waits for `pid` to finish and returns its exit status.
///
/// A normal exit is reported as its exit code. A process killed by a signal is
/// reported as the negated signal number, and `0` is returned when the status
/// cannot be determined.
pub fn wait_for(pid: i32) -> i32 {
    let mut status: c_int = 0;

    loop {
        // SAFETY: waitpid is called with a valid pid and a pointer to a local
        // `c_int` status variable.
        let result = unsafe { libc::waitpid(pid, &mut status, 0) };
        if result >= 0 {
            break;
        }

        let error = io::Error::last_os_error();
        if error.kind() == io::ErrorKind::Interrupted {
            continue;
        }
        return 0;
    }

    if libc::WIFEXITED(status) {
        libc::WEXITSTATUS(status)
    } else if libc::WIFSIGNALED(status) {
        -libc::WTERMSIG(status)
    } else {
        0
    }
}

/// Closes a file descriptor, ignoring invalid descriptors.
pub fn close(fd: RawFd) {
    if fd >= 0 {
        // SAFETY: close(2) only invalidates the descriptor; callers must not
        // use it afterwards.
        unsafe {
            libc::close(fd);
        }
    }
}

/// Opens and configures the PTY master side.
fn open_master(options: &SpawnOptions) -> io::Result<OwnedFd> {
    // SAFETY: PTM_PATH is a valid NUL-terminated path and the returned
    // descriptor is checked before being wrapped in `OwnedFd`.
    let fd = unsafe { libc::open(PTM_PATH.as_ptr(), libc::O_RDWR | libc::O_CLOEXEC) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    let master = unsafe { OwnedFd::from_raw_fd(fd) };

    // SAFETY: grantpt/unlockpt operate on a valid PTY master descriptor.
    if unsafe { libc::grantpt(master.as_raw_fd()) } != 0
        || unsafe { libc::unlockpt(master.as_raw_fd()) } != 0
    {
        return Err(io::Error::last_os_error());
    }

    let mut termios: libc::termios = unsafe { std::mem::zeroed() };
    // SAFETY: tcgetattr/tcsetattr operate on the valid master descriptor.
    if unsafe { libc::tcgetattr(master.as_raw_fd(), &mut termios) } != 0 {
        return Err(io::Error::last_os_error());
    }

    // Enable UTF-8 mode and disable flow control so Ctrl+S does not lock up
    // the display, matching the original Termux PTY setup.
    termios.c_iflag |= libc::IUTF8;
    termios.c_iflag &= !(libc::IXON | libc::IXOFF);
    if unsafe { libc::tcsetattr(master.as_raw_fd(), libc::TCSANOW, &termios) } != 0 {
        return Err(io::Error::last_os_error());
    }

    resize(
        master.as_raw_fd(),
        options.rows,
        options.cols,
        options.cell_width,
        options.cell_height,
    )?;

    Ok(master)
}

/// Returns the path of the PTY slave device connected to `fd`.
fn slave_name(fd: RawFd) -> io::Result<CString> {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        let mut buffer = [0 as c_char; 128];
        // SAFETY: the buffer is valid and at least as large as the expected
        // `/dev/pts/<number>` path.
        let result = unsafe { libc::ptsname_r(fd, buffer.as_mut_ptr(), buffer.len()) };
        if result != 0 {
            return Err(io::Error::from_raw_os_error(result));
        }

        // SAFETY: ptsname_r wrote a NUL-terminated path into the buffer.
        Ok(unsafe { CStr::from_ptr(buffer.as_ptr()) }.to_owned())
    }

    #[cfg(target_os = "macos")]
    {
        // `ptsname` is not thread-safe, but this path only exists so the crate
        // can still be built on macOS; Termux itself always uses the Linux
        // branch above.
        // SAFETY: ptsname returns a pointer to a static string for the PTY.
        let device = unsafe { libc::ptsname(fd) };
        if device.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(unsafe { CStr::from_ptr(device) }.to_owned())
    }
}

/// Replaces the environment of the current process without allocating.
#[cfg(target_os = "macos")]
pub(crate) unsafe fn set_environment(env: *mut *mut c_char) {
    let environ = libc::_NSGetEnviron();
    if !environ.is_null() {
        *environ = env;
    }
}

/// Replaces the environment of the current process without allocating.
#[cfg(all(unix, not(target_os = "macos")))]
pub(crate) unsafe fn set_environment(env: *mut *mut c_char) {
    extern "C" {
        static mut environ: *mut *mut c_char;
    }

    environ = env;
}

/// Child-side of the fork: configures the slave PTY, closes inherited
/// descriptors, replaces the environment and execs the command.
///
/// # Safety
///
/// Must only be called in the child of a `fork` where every pointer argument
/// references memory that remains valid in the child address space, and where
/// the caller does not rely on any Drop implementation running afterwards.
#[allow(clippy::too_many_arguments)]
unsafe fn exec_child(
    master_fd: RawFd,
    slave_path: *const c_char,
    command: *const c_char,
    argv: *const *const c_char,
    env: *const *mut c_char,
    cwd: *const c_char,
    inherited_fds: *const RawFd,
    inherited_fd_count: usize,
) -> ! {
    // The JVM may have blocked signals in the spawning thread. The shell must
    // receive them normally.
    let mut all_signals: libc::sigset_t = std::mem::zeroed();
    libc::sigfillset(&mut all_signals);
    libc::sigprocmask(libc::SIG_UNBLOCK, &all_signals, ptr::null_mut());

    libc::close(master_fd);

    // Create a new session and make the slave PTY its controlling terminal.
    libc::setsid();

    let slave = libc::open(slave_path, libc::O_RDWR);
    if slave < 0 {
        let errno = last_os_error();
        write_literal(libc::STDERR_FILENO, b"open(pty slave) failed: errno=");
        write_errno(libc::STDERR_FILENO, errno);
        write_literal(libc::STDERR_FILENO, b" (");
        write_literal(libc::STDERR_FILENO, errno_description(errno));
        write_literal(libc::STDERR_FILENO, b")\n");
        libc::_exit(1);
    }

    libc::dup2(slave, libc::STDIN_FILENO);
    libc::dup2(slave, libc::STDOUT_FILENO);
    libc::dup2(slave, libc::STDERR_FILENO);
    if slave > 2 {
        libc::close(slave);
    }

    // Close descriptors inherited from the JVM so the shell does not keep
    // sockets, eventfds and other app resources alive. The list was collected
    // before the fork, so this loop neither allocates nor locks.
    for index in 0..inherited_fd_count {
        let fd = *inherited_fds.add(index);
        if fd > 2 {
            libc::close(fd);
        }
    }

    set_environment(env as *mut *mut c_char);

    if libc::chdir(cwd) != 0 {
        write_literal(libc::STDERR_FILENO, b"chdir(\"");
        write_c_string(libc::STDERR_FILENO, cwd);
        write_literal(libc::STDERR_FILENO, b"\") failed\n");
    }

    libc::execvp(command, argv);

    // execvp only returns when the command could not be run. Report the
    // failure and the errno on the terminal, like the C implementation did.
    let errno = last_os_error();
    write_literal(libc::STDERR_FILENO, b"exec(\"");
    write_c_string(libc::STDERR_FILENO, command);
    write_literal(libc::STDERR_FILENO, b"\") failed: errno=");
    write_errno(libc::STDERR_FILENO, errno);
    write_literal(libc::STDERR_FILENO, b" (");
    write_literal(libc::STDERR_FILENO, errno_description(errno));
    write_literal(libc::STDERR_FILENO, b")\n");

    // Java sets TERMUX_APP_EXEC_FALLBACK only for the default login shell.
    // When running it is refused (e.g. device SELinux policy blocks executing
    // files from the app data directory) or it does not exist, fall back to
    // the system shell so the terminal remains usable. Arbitrary commands are
    // never replaced: they simply fail with the diagnostic above.
    let fallback = find_env_value(env, b"TERMUX_APP_EXEC_FALLBACK");
    if !fallback.is_null()
        && *fallback != 0
        && (errno == libc::EACCES || errno == libc::ENOENT || errno == libc::ENOEXEC)
    {
        let fallback_argv = [fallback, ptr::null()];
        libc::execvp(fallback, fallback_argv.as_ptr());

        let fallback_errno = last_os_error();
        write_literal(libc::STDERR_FILENO, b"fallback exec(\"");
        write_c_string(libc::STDERR_FILENO, fallback);
        write_literal(libc::STDERR_FILENO, b"\") failed: errno=");
        write_errno(libc::STDERR_FILENO, fallback_errno);
        write_literal(libc::STDERR_FILENO, b" (");
        write_literal(libc::STDERR_FILENO, errno_description(fallback_errno));
        write_literal(libc::STDERR_FILENO, b")\n");
    }
    libc::_exit(1);
}

/// Async-signal-safe human-readable descriptions for common `open`/`exec`
/// errno values. Avoids `libc::strerror`, which is not async-signal-safe and
/// must not be called between `fork` and `exec` in a multithreaded process.
fn errno_description(errno: i32) -> &'static [u8] {
    match errno {
        libc::EPERM => b"Operation not permitted",
        libc::ENOENT => b"No such file or directory",
        libc::EIO => b"I/O error",
        libc::ENXIO => b"No such device or address",
        libc::E2BIG => b"Argument list too long",
        libc::ENOEXEC => b"Exec format error",
        libc::EBADF => b"Bad file descriptor",
        libc::ENOMEM => b"Out of memory",
        libc::EACCES => b"Permission denied",
        libc::EFAULT => b"Bad address",
        libc::ENOTDIR => b"Not a directory",
        libc::EISDIR => b"Is a directory",
        libc::EINVAL => b"Invalid argument",
        libc::ENFILE => b"File table overflow",
        libc::EMFILE => b"Too many open files",
        libc::ETXTBSY => b"Text file busy",
        libc::ENAMETOOLONG => b"File name too long",
        libc::ELOOP => b"Too many symbolic links",
        _ => b"OS error",
    }
}

/// Returns a pointer to the value of `name=` in the NUL-terminated `env`
/// pointer array, or null when there is no such entry. Allocation-free so it
/// is safe to call in the post-fork child.
///
/// # Safety
///
/// `env` must be null or point to a NUL-terminated array of NUL-terminated
/// strings, and `name` must be non-empty and contain no `=`.
unsafe fn find_env_value(env: *const *mut c_char, name: &[u8]) -> *const c_char {
    if env.is_null() {
        return ptr::null();
    }
    let mut index = 0usize;
    loop {
        let entry = *env.add(index);
        if entry.is_null() {
            return ptr::null();
        }
        let mut position = 0usize;
        let mut matches = true;
        while position < name.len() {
            let byte = *entry.add(position);
            if byte == 0 || byte != name[position] as c_char {
                matches = false;
                break;
            }
            position += 1;
        }
        if matches && *entry.add(position) == b'=' as c_char {
            return entry.add(position + 1);
        }
        index += 1;
    }
}

/// Reads the current errno without allocating, so it is safe to call in the
/// post-fork child where the Rust allocator may be in an inconsistent state.
pub(crate) fn last_os_error() -> i32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
}

/// Writes a decimal representation of `value` with plain `write(2)` calls.
///
/// # Safety
///
/// Only used in the post-fork child where no allocation is allowed.
unsafe fn write_errno(fd: c_int, mut value: i32) {
    let negative = value < 0;
    let mut digits = [0u8; 16];
    let mut count = 0usize;
    if value == 0 {
        write_literal(fd, b"0");
        return;
    }
    while value != 0 {
        digits[count] = b'0' + (value % 10).unsigned_abs() as u8;
        count += 1;
        value /= 10;
    }
    if negative {
        write_literal(fd, b"-");
    }
    while count > 0 {
        count -= 1;
        let _ = libc::write(fd, &digits[count] as *const u8 as *const libc::c_void, 1);
    }
}

/// Writes all bytes with `write(2)`, ignoring transient failures.
///
/// # Safety
///
/// `bytes` must point to a readable buffer of the given length.
unsafe fn write_literal(fd: c_int, bytes: &[u8]) {
    let mut written = 0usize;
    while written < bytes.len() {
        let result = libc::write(
            fd,
            bytes.as_ptr().add(written) as *const libc::c_void,
            bytes.len() - written,
        );
        if result <= 0 {
            break;
        }
        written += result as usize;
    }
}

/// Writes a NUL-terminated string with `write(2)`.
///
/// # Safety
///
/// `value` must be null or point to a NUL-terminated string.
unsafe fn write_c_string(fd: c_int, value: *const c_char) {
    if value.is_null() {
        return;
    }

    let length = libc::strlen(value);
    if length > 0 {
        write_literal(fd, std::slice::from_raw_parts(value as *const u8, length));
    }
}

/// Converts a string to a C string, reporting the offending field on failure.
fn to_c_string(value: &str, field: &str) -> io::Result<CString> {
    CString::new(value).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{field} contains an interior NUL byte"),
        )
    })
}

/// Builds the argument vector, defaulting `argv[0]` to the command itself.
fn build_argv(options: &SpawnOptions) -> io::Result<Vec<CString>> {
    if options.args.is_empty() {
        return Ok(vec![to_c_string(&options.command, "command")?]);
    }

    options
        .args
        .iter()
        .map(|argument| to_c_string(argument, "argument"))
        .collect()
}

/// Converts environment entries into C strings.
fn build_env(environment: &[String]) -> io::Result<Vec<CString>> {
    environment
        .iter()
        .map(|entry| to_c_string(entry, "environment entry"))
        .collect()
}

/// Lists the file descriptors currently open in this process.
pub(crate) fn collect_open_fds() -> io::Result<Vec<RawFd>> {
    let mut fds = Vec::new();

    for entry in std::fs::read_dir("/proc/self/fd")? {
        let entry = entry?;
        if let Ok(fd) = entry.file_name().to_string_lossy().parse::<RawFd>() {
            fds.push(fd);
        }
    }

    Ok(fds)
}
