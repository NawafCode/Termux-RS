//! AF_UNIX stream socket primitives behind `LocalSocketManager`.
//!
//! Replaces `termux-shared/src/main/cpp/local-socket.cpp`. Descriptors are
//! owned by the Java layer, so the functions take and return raw descriptors.
//! Error messages are part of the Java API and are kept word for word.

use std::ffi::CStr;
use std::fs;
use std::io;
use std::mem;
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd, RawFd};
use std::os::raw::{c_char, c_int, c_void};
use std::time::{SystemTime, UNIX_EPOCH};

/// Size of `sockaddr_un.sun_path` on Linux (`UNIX_PATH_MAX`).
const UNIX_PATH_MAX: usize = 108;

/// A failed operation, as reported through the Java `JniResult`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SocketError {
    /// The `errno` of the failed call, or 0 when no system call failed.
    pub errno: i32,
    /// The description, including the `strerror(3)` text when `errno` is set.
    pub message: String,
}

impl SocketError {
    /// An error that was detected without a failing system call.
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            errno: 0,
            message: message.into(),
        }
    }

    fn os(errno: i32, message: impl AsRef<str>) -> Self {
        Self {
            errno,
            message: format!("{}: {}", message.as_ref(), strerror(errno)),
        }
    }
}

/// The identity of the process at the other end of a socket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerCredentials {
    pub pid: i32,
    pub uid: i32,
    pub gid: i32,
    /// Only known when `/proc/[pid]/cmdline` is readable and not empty.
    pub process: Option<PeerProcess>,
}

/// Process details taken from `/proc/[pid]/cmdline`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerProcess {
    pub name: String,
    pub cmdline: String,
}

fn last_errno() -> i32 {
    io::Error::last_os_error().raw_os_error().unwrap_or(0)
}

/// The plain `strerror(3)` text, without the suffix `io::Error` appends.
fn strerror(errno: i32) -> String {
    let mut buffer = [0 as c_char; 256];
    // SAFETY: the pointer and length describe a writable buffer.
    let status = unsafe { libc::strerror_r(errno, buffer.as_mut_ptr(), buffer.len()) };
    if status != 0 {
        return format!("Unknown error {errno}");
    }
    // SAFETY: on success `strerror_r` stored a NUL-terminated string.
    unsafe { CStr::from_ptr(buffer.as_ptr()) }
        .to_string_lossy()
        .into_owned()
}

fn check_fd(function: &str, fd: RawFd) -> Result<(), SocketError> {
    if fd < 0 {
        return Err(SocketError::new(format!(
            "{function}(): Invalid fd \"{fd}\" passed"
        )));
    }
    Ok(())
}

/// Fails once the wall clock is past `deadline` (Unix milliseconds). Values
/// that are not positive disable the check.
fn check_deadline(function: &str, deadline: i64) -> Result<(), SocketError> {
    if deadline <= 0 {
        return Ok(());
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis());
    if now > deadline as u128 {
        return Err(SocketError::new(format!(
            "{function}(): Deadline \"{deadline}\" timeout"
        )));
    }
    Ok(())
}

/// Creates a listening socket at `path` and returns its descriptor. A path
/// starting with a NUL byte names a socket in the abstract namespace.
pub fn create_server(path: Option<&[u8]>, backlog: i32) -> Result<RawFd, SocketError> {
    const NAME: &str = "createServerSocketNative";

    if !(1..=500).contains(&backlog) {
        return Err(SocketError::new(format!(
            "{NAME}(): Backlog \"{backlog}\" is not between 1-500"
        )));
    }

    // SAFETY: `socket` takes no pointers.
    let raw = unsafe { libc::socket(libc::AF_UNIX, libc::SOCK_STREAM, 0) };
    if raw == -1 {
        return Err(SocketError::os(
            last_errno(),
            format!("{NAME}(): Create local socket failed"),
        ));
    }
    // SAFETY: `raw` was just created and has no other owner. Dropping the
    // guard closes it on every error path below.
    let socket = unsafe { OwnedFd::from_raw_fd(raw) };

    let path = path.ok_or_else(|| SocketError::new(format!("{NAME}(): Path passed is null")))?;
    if path.len() >= UNIX_PATH_MAX {
        return Err(SocketError::new(format!(
            "{NAME}(): Path passed is too long"
        )));
    }

    // SAFETY: `sockaddr_un` is plain data for which all zeroes is valid.
    let mut address: libc::sockaddr_un = unsafe { mem::zeroed() };
    address.sun_family = libc::AF_UNIX as libc::sa_family_t;
    for (slot, byte) in address.sun_path.iter_mut().zip(path) {
        *slot = *byte as c_char;
    }

    // Errors name the path up to its first NUL, so abstract names are empty.
    let failure = |action: &str, errno: i32| {
        let shown = path.split(|byte| *byte == 0).next().unwrap_or_default();
        SocketError::os(
            errno,
            format!(
                "{NAME}(): {action} local socket at path \"{}\" with fd {raw} failed",
                String::from_utf8_lossy(shown)
            ),
        )
    };

    // SAFETY: the pointer and length describe the initialized `address`.
    let bound = unsafe {
        libc::bind(
            socket.as_raw_fd(),
            (&raw const address).cast::<libc::sockaddr>(),
            mem::size_of::<libc::sockaddr_un>() as libc::socklen_t,
        )
    };
    if bound == -1 {
        return Err(failure("Bind to", last_errno()));
    }

    // SAFETY: `listen` takes no pointers.
    if unsafe { libc::listen(socket.as_raw_fd(), backlog) } == -1 {
        return Err(failure("Listen on", last_errno()));
    }

    Ok(socket.into_raw_fd())
}

/// Closes a descriptor owned by the caller.
pub fn close(fd: RawFd) -> Result<(), SocketError> {
    check_fd("closeSocketNative", fd)?;
    // SAFETY: `close` takes no pointers; the caller gives up the descriptor.
    if unsafe { libc::close(fd) } == -1 {
        return Err(SocketError::os(
            last_errno(),
            format!("closeSocketNative(): Failed to close socket fd {fd}"),
        ));
    }
    Ok(())
}

/// Waits for a client and returns its descriptor.
pub fn accept(fd: RawFd) -> Result<RawFd, SocketError> {
    check_fd("acceptNative", fd)?;
    // SAFETY: null address pointers tell the kernel not to report the peer.
    let client = unsafe { libc::accept(fd, std::ptr::null_mut(), std::ptr::null_mut()) };
    if client == -1 {
        return Err(SocketError::os(
            last_errno(),
            format!("acceptNative(): Failed to accept client on fd {fd}"),
        ));
    }
    Ok(client)
}

/// Checks the descriptor given to [`read`] before a buffer is prepared.
pub fn check_read_fd(fd: RawFd) -> Result<(), SocketError> {
    check_fd("readNative", fd)
}

/// Checks the descriptor given to [`send`] before the data is copied.
pub fn check_send_fd(fd: RawFd) -> Result<(), SocketError> {
    check_fd("sendNative", fd)
}

/// Reads until `buffer` is full or the peer closes its writing end. `filled`
/// counts the bytes stored so far, also when an error is returned.
pub fn read(
    fd: RawFd,
    buffer: &mut [u8],
    deadline: i64,
    filled: &mut usize,
) -> Result<(), SocketError> {
    check_read_fd(fd)?;
    *filled = 0;
    while *filled < buffer.len() {
        check_deadline("readNative", deadline)?;
        let free = &mut buffer[*filled..];
        // SAFETY: the pointer and length describe the unfilled part of `buffer`.
        let count = unsafe { libc::read(fd, free.as_mut_ptr().cast::<c_void>(), free.len()) };
        match count {
            -1 => {
                return Err(SocketError::os(
                    last_errno(),
                    format!("readNative(): Failed to read on fd {fd}"),
                ));
            }
            0 => break,
            count => *filled += count as usize,
        }
    }
    Ok(())
}

/// Reads single bytes, but asks the system for many at once.
struct ByteReader {
    fd: RawFd,
    deadline: i64,
    buffer: [u8; TEXT_WINDOW],
    position: usize,
    length: usize,
}

impl ByteReader {
    /// Returns `None` at the end.
    fn next(&mut self) -> Result<Option<u8>, SocketError> {
        if self.position == self.length {
            check_deadline("readNative", self.deadline)?;
            self.position = 0;
            self.length = 0;
            // SAFETY: the pointer and length describe the buffer.
            let count = unsafe {
                libc::read(
                    self.fd,
                    self.buffer.as_mut_ptr().cast::<c_void>(),
                    self.buffer.len(),
                )
            };
            match count {
                -1 => {
                    return Err(SocketError::os(
                        last_errno(),
                        format!("readNative(): Failed to read on fd {}", self.fd),
                    ))
                }
                0 => return Ok(None),
                count => self.length = count as usize,
            }
        }
        self.position += 1;
        Ok(Some(self.buffer[self.position - 1]))
    }
}

/// How many bytes Java's `InputStreamReader` decodes at once.
const TEXT_WINDOW: usize = 8192;

/// Appends UTF-8 text to `text` until the peer closes its writing end or sends a NUL.
///
/// This gives the text that Java's `InputStreamReader` read from the stream of the socket:
/// a failure only counts if nothing arrived since the last window, and the byte 0xFF,
/// which is never part of UTF-8, ends a window or, at its start, the text.
pub fn read_text(fd: RawFd, deadline: i64, text: &mut String) -> Result<(), SocketError> {
    const END: u8 = 0xff;
    check_read_fd(fd)?;
    let mut reader = ByteReader {
        fd,
        deadline,
        buffer: [0; TEXT_WINDOW],
        position: 0,
        length: 0,
    };
    let mut window = Vec::new();
    loop {
        let known = window.len();
        while window.len() < TEXT_WINDOW {
            match reader.next() {
                Ok(Some(byte)) if byte != END => window.push(byte),
                Err(error) if window.len() == known => return Err(error),
                _ => break,
            }
        }
        let is_end = window.len() == known;
        let decoded = decode(&mut window, is_end);
        if let Some((before, _)) = decoded.split_once('\0') {
            text.push_str(before);
            return Ok(());
        }
        text.push_str(&decoded);
        // After an incomplete character, Java reads once more.
        if is_end && known == 0 {
            return Ok(());
        }
    }
}

/// Takes the text from `bytes`. Unless this is the end, an incomplete character stays.
fn decode(bytes: &mut Vec<u8>, is_end: bool) -> String {
    let incomplete = match bytes.utf8_chunks().last() {
        Some(chunk) if !is_end => match std::str::from_utf8(chunk.invalid()) {
            Err(error) if error.error_len().is_none() => chunk.invalid().len(),
            _ => 0,
        },
        _ => 0,
    };
    let rest = bytes.split_off(bytes.len() - incomplete);
    let text = String::from_utf8_lossy(bytes).into_owned();
    *bytes = rest;
    text
}

/// Sends all of `data`. A closed peer is reported as `EPIPE`, not `SIGPIPE`.
pub fn send(fd: RawFd, data: &[u8], deadline: i64) -> Result<(), SocketError> {
    check_send_fd(fd)?;
    let mut rest = data;
    while !rest.is_empty() {
        check_deadline("sendNative", deadline)?;
        // SAFETY: the pointer and length describe the initialized `rest`.
        let count = unsafe {
            libc::send(
                fd,
                rest.as_ptr().cast::<c_void>(),
                rest.len(),
                libc::MSG_NOSIGNAL,
            )
        };
        if count == -1 {
            return Err(SocketError::os(
                last_errno(),
                format!("sendNative(): Failed to send on fd {fd}"),
            ));
        }
        rest = &rest[count as usize..];
    }
    Ok(())
}

/// Returns the number of received bytes that have not been read yet.
pub fn available(fd: RawFd) -> Result<i32, SocketError> {
    check_fd("availableNative", fd)?;
    let mut count: c_int = 0;
    // SAFETY: FIONREAD (the same request as SIOCINQ) stores one `int`.
    if unsafe { libc::ioctl(fd, libc::FIONREAD as _, &raw mut count) } == -1 {
        return Err(SocketError::os(
            last_errno(),
            format!(
                "availableNative(): Failed to get number of unread bytes in the receive buffer of fd {fd}"
            ),
        ));
    }
    Ok(count)
}

fn set_timeout(fd: RawFd, option: c_int, milliseconds: i32) -> Result<(), i32> {
    let timeout = libc::timeval {
        tv_sec: (milliseconds / 1000) as _,
        tv_usec: ((milliseconds % 1000) * 1000) as _,
    };
    // SAFETY: the pointer and length describe the initialized `timeout`.
    let status = unsafe {
        libc::setsockopt(
            fd,
            libc::SOL_SOCKET,
            option,
            (&raw const timeout).cast::<c_void>(),
            mem::size_of::<libc::timeval>() as libc::socklen_t,
        )
    };
    if status == -1 {
        return Err(last_errno());
    }
    Ok(())
}

/// Limits how long a single read may block; 0 removes the limit.
pub fn set_read_timeout(fd: RawFd, milliseconds: i32) -> Result<(), SocketError> {
    check_fd("setSocketReadTimeoutNative", fd)?;
    set_timeout(fd, libc::SO_RCVTIMEO, milliseconds).map_err(|errno| {
        SocketError::os(
            errno,
            format!("setSocketReadTimeoutNative(): Failed to set socket receiving (SO_RCVTIMEO) timeout for fd {fd}"),
        )
    })
}

/// Limits how long a single send may block; 0 removes the limit.
pub fn set_send_timeout(fd: RawFd, milliseconds: i32) -> Result<(), SocketError> {
    check_fd("setSocketSendTimeoutNative", fd)?;
    set_timeout(fd, libc::SO_SNDTIMEO, milliseconds).map_err(|errno| {
        SocketError::os(
            errno,
            format!("setSocketSendTimeoutNative(): Failed to set socket sending (SO_SNDTIMEO) timeout for fd {fd}"),
        )
    })
}

/// Checks the descriptor given to [`peer_credentials`].
pub fn check_peer_fd(fd: RawFd) -> Result<(), SocketError> {
    check_fd("getPeerCredNative", fd)
}

/// Asks the kernel which process is connected to `fd`.
pub fn peer_credentials(fd: RawFd) -> Result<PeerCredentials, SocketError> {
    check_peer_fd(fd)?;

    // Start from -1 rather than 0, which is the uid of root.
    let mut cred = libc::ucred {
        pid: -1,
        uid: libc::uid_t::MAX,
        gid: libc::gid_t::MAX,
    };
    let mut length = mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: the pointers describe a writable `ucred` and its size.
    let status = unsafe {
        libc::getsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&raw mut cred).cast::<c_void>(),
            &raw mut length,
        )
    };
    if status == -1 {
        return Err(SocketError::os(
            last_errno(),
            format!("getPeerCredNative(): Failed to get peer credentials for fd {fd}"),
        ));
    }

    // Processes of other users are normally not readable; that is no error.
    let cmdline = fs::read(format!("/proc/{}/cmdline", cred.pid)).unwrap_or_default();
    Ok(PeerCredentials {
        pid: cred.pid,
        uid: cred.uid as i32,
        gid: cred.gid as i32,
        process: parse_cmdline(&cmdline),
    })
}

/// Splits the NUL-terminated arguments of `/proc/[pid]/cmdline`.
fn parse_cmdline(cmdline: &[u8]) -> Option<PeerProcess> {
    if cmdline.is_empty() {
        return None;
    }
    let text = String::from_utf8_lossy(cmdline);
    let arguments = text.strip_suffix('\0').unwrap_or(&text);
    Some(PeerProcess {
        name: arguments.split('\0').next().unwrap_or_default().to_owned(),
        cmdline: arguments.replace('\0', " "),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::Shutdown;
    use std::os::unix::net::UnixStream;
    use std::thread;
    use std::time::Duration;

    fn message<T: std::fmt::Debug>(result: Result<T, SocketError>) -> (i32, String) {
        let error = result.unwrap_err();
        (error.errno, error.message)
    }

    #[test]
    fn read_split_over_packets_stays_inside_the_buffer() {
        let (reader, mut writer) = UnixStream::pair().unwrap();
        let sent: Vec<u8> = (0..6000u32).map(|i| (i * 31 + (i >> 8)) as u8).collect();
        let chunks = sent.clone();
        let thread = thread::spawn(move || {
            for chunk in chunks.chunks(1000) {
                writer.write_all(chunk).unwrap();
                thread::sleep(Duration::from_millis(10));
            }
            writer
        });

        let mut first = [0u8; 4500];
        let mut filled = 0;
        read(reader.as_raw_fd(), &mut first, 0, &mut filled).unwrap();
        assert_eq!(filled, 4500);
        assert_eq!(first[..], sent[..4500]);

        let mut rest = [0u8; 1500];
        read(reader.as_raw_fd(), &mut rest, 0, &mut filled).unwrap();
        assert_eq!(filled, 1500);
        assert_eq!(rest[..], sent[4500..]);
        thread.join().unwrap();
    }

    #[test]
    fn read_stops_at_end_of_file() {
        let (reader, mut writer) = UnixStream::pair().unwrap();
        writer.write_all(b"hello").unwrap();
        writer.shutdown(Shutdown::Write).unwrap();
        assert_eq!(available(reader.as_raw_fd()), Ok(5));
        let mut buffer = [7u8; 8];
        let mut filled = 0;
        read(reader.as_raw_fd(), &mut buffer, 0, &mut filled).unwrap();
        assert_eq!((filled, &buffer), (5, b"hello\x07\x07\x07"));
        read(reader.as_raw_fd(), &mut buffer, 0, &mut filled).unwrap();
        assert_eq!(filled, 0);
    }

    #[test]
    fn text_ends_as_in_java() {
        let long = [vec![b'a'; TEXT_WINDOW - 1], "😀".into()].concat();
        let long_text = String::from_utf8(long.clone()).unwrap();
        for (sent, expected) in [
            (&b""[..], ""),
            ("نص 😀".as_bytes(), "نص 😀"),
            (b"a\0b", "a"),
            (b"a\xe2\x82", "a\u{fffd}"),
            (b"a\xffb", "ab"),
            (b"a\xff\xffb", "a"),
            (b"\xc3\xff\xa9", "é"),
            (b"\xf4\xff\xff\xffb", "\u{fffd}"),
            (b"\xf4\xff\xffb", "\u{fffd}b"),
            (&long, &long_text),
        ] {
            let (reader, mut writer) = UnixStream::pair().unwrap();
            writer.write_all(sent).unwrap();
            drop(writer);
            let mut text = String::new();
            read_text(reader.as_raw_fd(), 0, &mut text).unwrap();
            assert_eq!(text, expected, "{sent:?}");
        }
    }

    #[test]
    fn text_before_a_timeout_is_kept() {
        let (reader, mut writer) = UnixStream::pair().unwrap();
        set_read_timeout(reader.as_raw_fd(), 30).unwrap();
        writer.write_all(b"ab").unwrap();
        let mut text = String::new();
        let (errno, _) = message(read_text(reader.as_raw_fd(), 0, &mut text));
        assert_eq!((errno, text.as_str()), (libc::EAGAIN, "ab"));
    }

    #[test]
    fn read_timeout_keeps_the_partial_data() {
        let (reader, mut writer) = UnixStream::pair().unwrap();
        let fd = reader.as_raw_fd();
        set_read_timeout(fd, 30).unwrap();
        writer.write_all(b"ab").unwrap();
        let mut buffer = [0u8; 4];
        let mut filled = 0;
        let (errno, _) = message(read(fd, &mut buffer, 0, &mut filled));
        assert_eq!(errno, libc::EAGAIN);
        assert_eq!((filled, &buffer), (2, b"ab\0\0"));
    }

    #[test]
    fn deadline_is_checked_before_each_transfer() {
        let (reader, _writer) = UnixStream::pair().unwrap();
        let fd = reader.as_raw_fd();
        let mut filled = 0;
        assert_eq!(
            message(read(fd, &mut [0; 1], 1, &mut filled)),
            (0, "readNative(): Deadline \"1\" timeout".to_owned())
        );
        assert_eq!(
            message(send(fd, &[0; 1], 1)),
            (0, "sendNative(): Deadline \"1\" timeout".to_owned())
        );
        // Nothing to transfer, so the deadline is never looked at.
        assert_eq!(read(fd, &mut [], 1, &mut filled), Ok(()));
        assert_eq!(send(fd, &[], 1), Ok(()));
        assert_eq!(send(fd, &[0; 1], -5), Ok(()));
    }

    #[test]
    fn send_transfers_everything_and_reports_a_closed_peer() {
        let (sender, mut receiver) = UnixStream::pair().unwrap();
        let data: Vec<u8> = (0..700_000u32).map(|i| i as u8).collect();
        let expected = data.clone();
        let thread = thread::spawn(move || {
            let mut received = vec![0; expected.len()];
            receiver.read_exact(&mut received).unwrap();
            assert!(received == expected);
        });
        send(sender.as_raw_fd(), &data, 0).unwrap();
        thread.join().unwrap();
        let (errno, _) = message(send(sender.as_raw_fd(), &data, 0));
        assert_eq!(errno, libc::EPIPE);
    }

    #[test]
    fn server_accepts_clients_and_reports_a_path_in_use() {
        let directory = std::env::temp_dir().join(format!("termux-socket-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("عربي😀");
        let bytes = path.to_str().unwrap().as_bytes();

        let server = create_server(Some(bytes), 1).unwrap();
        let (errno, text) = message(create_server(Some(bytes), 1));
        assert_eq!(errno, libc::EADDRINUSE);
        assert!(text.contains(path.to_str().unwrap()), "{text}");
        assert!(text.ends_with(" failed: Address already in use"), "{text}");

        let _client = UnixStream::connect(&path).unwrap();
        let accepted = accept(server).unwrap();
        let peer = peer_credentials(accepted).unwrap();
        assert_eq!(peer.pid, std::process::id() as i32);
        assert!(peer.process.is_some());
        close(accepted).unwrap();
        close(server).unwrap();
        fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn invalid_arguments_are_described() {
        assert_eq!(
            message(create_server(Some(b"/x"), 501)).1,
            "createServerSocketNative(): Backlog \"501\" is not between 1-500"
        );
        assert_eq!(
            message(create_server(None, 1)).1,
            "createServerSocketNative(): Path passed is null"
        );
        assert_eq!(
            message(create_server(Some(&[b'x'; UNIX_PATH_MAX]), 1)).1,
            "createServerSocketNative(): Path passed is too long"
        );
        assert_eq!(
            message(close(-1)),
            (
                0,
                "closeSocketNative(): Invalid fd \"-1\" passed".to_owned()
            )
        );
        assert_eq!(
            message(accept(i32::MAX)),
            (
                libc::EBADF,
                format!(
                    "acceptNative(): Failed to accept client on fd {}: Bad file descriptor",
                    i32::MAX
                )
            )
        );
        let (socket, _peer) = UnixStream::pair().unwrap();
        assert_eq!(
            message(set_send_timeout(socket.as_raw_fd(), -1)).0,
            libc::EDOM
        );
    }

    #[test]
    fn cmdline_is_split_like_the_original() {
        let parse = |bytes: &[u8]| parse_cmdline(bytes).map(|p| (p.name, p.cmdline));
        let pair = |a: &str, b: &str| Some((a.to_owned(), b.to_owned()));
        assert_eq!(parse(b""), None);
        assert_eq!(parse(b"\0"), pair("", ""));
        assert_eq!(parse(b"am\0start\0"), pair("am", "am start"));
        assert_eq!(parse(b"am\0\0x"), pair("am", "am  x"));
        assert_eq!(parse(b"\0b"), pair("", " b"));
    }
}
