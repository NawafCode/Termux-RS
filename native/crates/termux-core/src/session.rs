//! Terminal session — a PTY child process coupled to the Java main thread,
//! with the reader/writer/waiter threads moved to Rust. This is the port of
//! the threading model of `TerminalSession.java`.
//!
//! # Threads
//!
//! * **Reader**: polls the PTY master and a cancellation descriptor, appends
//!   the received bytes to a [`ByteQueue`] and signals `InputAvailable`.
//! * **Writer**: receives bytes from [`TerminalSession::write`] and writes
//!   them to the PTY master.
//! * **Waiter**: blocks in `waitpid` and reports the exit status.
//!
//! # Main thread contract
//!
//! Emulation still runs on the embedder's main thread, exactly like the Java
//! implementation: the embedder pulls the queued bytes with
//! [`TerminalSession::read_available`] and feeds them to its terminal
//! emulator, so all emulator callbacks stay on the main thread.
//!
//! # Shutdown
//!
//! [`TerminalSession::shutdown`] signals the reader through the cancellation
//! descriptor, kills the child if it is still running, releases the writer
//! channel, joins all three threads and closes the descriptors. It is
//! idempotent, so it can be called both from the exit handler and from the
//! destructor of the owning handle.

use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use crate::byte_queue::ByteQueue;
use crate::pty;

/// The size of the queue buffering PTY output until the main thread reads it.
const INPUT_QUEUE_SIZE: usize = 64 * 1024;

/// The maximum number of bytes read from the PTY per syscall. Matches the
/// input queue size so a single read can fill an empty queue.
const READ_BUFFER_SIZE: usize = INPUT_QUEUE_SIZE;

/// Events delivered to the embedder through [`TerminalSession::wait_event`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionEvent {
    /// The reader thread appended bytes to the input queue.
    InputAvailable,
    /// The shell process exited with the given waitpid status.
    Exited(i32),
    /// The session was shut down; waiters should stop polling.
    Closed,
}

/// A running terminal session. All fields use interior mutability so the
/// session can be shared as an `Arc` between the IO threads and the embedder.
pub struct TerminalSession {
    /// The PTY master descriptor; dropped (and closed) on shutdown.
    master: Mutex<Option<OwnedFd>>,
    /// The cancellation descriptor waking the reader and writer threads;
    /// dropped (and closed) on shutdown after joining the IO threads.
    cancel_fd: Mutex<Option<OwnedFd>>,
    /// The writer channel; released on shutdown so the writer thread exits.
    writer_tx: Mutex<Option<Sender<Vec<u8>>>>,
    /// The child process id, or -1 once the waiter has reaped it.
    pid: Arc<AtomicI32>,
    /// The waitpid status, valid once the process has been reaped.
    exit_status: Arc<AtomicI32>,
    /// Bytes read from the PTY, waiting to be processed on the main thread.
    input: Arc<ByteQueue>,
    /// Events for [`TerminalSession::wait_event`]. The receiver is shared
    /// behind a mutex only because `mpsc::Receiver` is not `Sync`; there is a
    /// single poller per session, and `shutdown` never takes this lock (it
    /// only uses the sender side).
    events_tx: Sender<SessionEvent>,
    events_rx: Mutex<Receiver<SessionEvent>>,
    /// Set on the first shutdown; makes it idempotent.
    closed: Arc<AtomicBool>,
    threads: Mutex<Option<Vec<JoinHandle<()>>>>,
}

impl TerminalSession {
    /// Takes ownership of the PTY master descriptor and starts the three IO
    /// threads. The given process id must belong to the PTY's child process.
    pub fn new(master: OwnedFd, pid: i32) -> io::Result<Self> {
        let master_fd = master.as_raw_fd();
        set_nonblocking(master_fd)?;
        let cancel_fd = create_cancel_descriptor()?;
        let cancel_raw = cancel_fd.as_raw_fd();
        let (writer_tx, writer_rx) = mpsc::channel::<Vec<u8>>();
        let (events_tx, events_rx) = mpsc::channel();
        let pid = Arc::new(AtomicI32::new(pid));
        let exit_status = Arc::new(AtomicI32::new(0));
        let input = Arc::new(ByteQueue::new(INPUT_QUEUE_SIZE));
        let closed = Arc::new(AtomicBool::new(false));

        let threads = vec![
            start_reader(master_fd, cancel_raw, input.clone(), events_tx.clone()),
            start_writer(master_fd, cancel_raw, writer_rx),
            start_waiter(
                pid.clone(),
                exit_status.clone(),
                closed.clone(),
                events_tx.clone(),
            ),
        ];

        Ok(Self {
            master: Mutex::new(Some(master)),
            cancel_fd: Mutex::new(Some(cancel_fd)),
            writer_tx: Mutex::new(Some(writer_tx)),
            pid,
            exit_status,
            input,
            events_tx,
            events_rx: Mutex::new(events_rx),
            closed,
            threads: Mutex::new(Some(threads)),
        })
    }

    /// The child process id, or -1 once it has been reaped.
    pub fn pid(&self) -> i32 {
        self.pid.load(Ordering::SeqCst)
    }

    /// Whether the shell process is still running.
    pub fn is_running(&self) -> bool {
        self.pid() > 0
    }

    /// The waitpid status of the finished process; only valid if not
    /// [`TerminalSession::is_running`].
    pub fn exit_status(&self) -> i32 {
        self.exit_status.load(Ordering::SeqCst)
    }

    /// Whether [`TerminalSession::shutdown`] has been called.
    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    /// Blocks until the next session event arrives, or returns `Closed` once
    /// the session is shut down. Designed to be called from a single dedicated
    /// poller thread.
    pub fn wait_event(&self) -> SessionEvent {
        match self.events_rx.lock().unwrap().recv() {
            Ok(event) => event,
            // All senders are gone: only happens after shutdown.
            Err(_) => SessionEvent::Closed,
        }
    }

    /// Copies queued PTY output into `buffer` without blocking. Returns the
    /// number of bytes copied, or 0 if the queue is empty. The caller keeps
    /// calling until it gets 0.
    pub fn read_available(&self, buffer: &mut [u8]) -> i32 {
        self.input.read(buffer, false)
    }

    /// Writes input bytes to the shell process through the PTY.
    pub fn write(&self, data: &[u8]) -> io::Result<()> {
        if self.is_closed() {
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "the session has been shut down",
            ));
        }
        let sender = self.writer_tx.lock().unwrap().clone();
        match sender {
            None => Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "the session writer is gone",
            )),
            Some(sender) => sender.send(data.to_vec()).map_err(|_| {
                io::Error::new(io::ErrorKind::BrokenPipe, "the session writer is gone")
            }),
        }
    }

    /// Updates the PTY window size (best effort, like the Java implementation).
    pub fn resize(&self, rows: u16, cols: u16, cell_width_pixels: u16, cell_height_pixels: u16) {
        if let Some(master) = self.master.lock().unwrap().as_ref() {
            let _ = pty::resize(
                master.as_raw_fd(),
                rows,
                cols,
                cell_width_pixels,
                cell_height_pixels,
            );
        }
    }

    /// Sends SIGKILL to the shell process group (and process) if it is still running.
    pub fn finish(&self) {
        let pid = self.pid.load(Ordering::SeqCst);
        if pid > 0 {
            kill_session_process(pid);
        }
    }

    /// Stops the IO threads and closes the descriptors. Idempotent: calling it
    /// again after the first time does nothing.
    pub fn shutdown(&self) {
        if self.closed.swap(true, Ordering::SeqCst) {
            return;
        }

        // Unblock any thread waiting in wait_event before killing the child so
        // Closed is not raced by a late Exited event.
        let _ = self.events_tx.send(SessionEvent::Closed);

        // Kill the child process group so the waiter unblocks and no grandchild
        // keeps the slave PTY open.
        let pid = self.pid.load(Ordering::SeqCst);
        if pid > 0 {
            kill_session_process(pid);
        }

        // Close the input queue so a reader blocked on a full queue (the main
        // thread may be the one draining it, right now) wakes up and exits.
        self.input.close();

        // Wake the reader and writer threads. Because eventfd stays readable
        // until read, both poll loops observe POLLIN and exit immediately.
        if let Some(cancel) = self.cancel_fd.lock().unwrap().as_ref() {
            let value: u64 = 1;
            let _ = unsafe {
                libc::write(
                    cancel.as_raw_fd(),
                    (&value as *const u64).cast(),
                    std::mem::size_of::<u64>(),
                )
            };
        }

        // Release the writer channel so the writer thread exits if idle.
        self.writer_tx.lock().unwrap().take();

        // Join all IO threads.
        if let Some(threads) = self.threads.lock().unwrap().take() {
            for handle in threads {
                let _ = handle.join();
            }
        }

        // Close the descriptors now that no IO thread references them.
        self.master.lock().unwrap().take();
        self.cancel_fd.lock().unwrap().take();
    }
}

impl Drop for TerminalSession {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Kills the child's process group (created by `setsid` in `pty::spawn`) as
/// well as the direct pid in case it has not entered the new session yet.
fn kill_session_process(pid: i32) {
    // SAFETY: `kill(2)` is safe for any positive pid / negated pgid.
    unsafe {
        let _ = libc::kill(-pid, libc::SIGKILL);
        let _ = libc::kill(pid, libc::SIGKILL);
    }
}

/// Enables `O_NONBLOCK` on the PTY master descriptor so `read`/`write` after
/// `poll` never block indefinitely (preventing ANR on shutdown). Does not
/// affect the child's slave descriptor.
fn set_nonblocking(fd: RawFd) -> io::Result<()> {
    // SAFETY: `fcntl(F_GETFL/F_SETFL)` operates on a valid descriptor owned by
    // the caller.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 {
        return Err(io::Error::last_os_error());
    }
    if unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Creates the cancellation descriptor (an eventfd) used to wake the reader
/// and writer threads.
fn create_cancel_descriptor() -> io::Result<OwnedFd> {
    let fd = unsafe { libc::eventfd(0, libc::EFD_CLOEXEC) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `eventfd` returned a fresh valid descriptor.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

/// Spawns the reader thread: PTY input into the queue, then an
/// `InputAvailable` event per read.
fn start_reader(
    master_fd: RawFd,
    cancel_fd: RawFd,
    input: Arc<ByteQueue>,
    events: Sender<SessionEvent>,
) -> JoinHandle<()> {
    std::thread::spawn(move || {
        let mut buffer = vec![0u8; READ_BUFFER_SIZE];
        loop {
            // Wait until the PTY or the cancellation descriptor is readable.
            let mut fds = [
                libc::pollfd {
                    fd: master_fd,
                    events: libc::POLLIN,
                    revents: 0,
                },
                libc::pollfd {
                    fd: cancel_fd,
                    events: libc::POLLIN,
                    revents: 0,
                },
            ];
            let result = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, -1) };
            if result < 0 {
                if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                break;
            }
            if (fds[1].revents & libc::POLLIN) != 0 {
                // Shutdown requested.
                break;
            }
            if (fds[0].revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR)) == 0 {
                continue;
            }

            let bytes_read =
                unsafe { libc::read(master_fd, buffer.as_mut_ptr().cast(), buffer.len()) };
            match bytes_read {
                0 => break, // EOF: the child side closed.
                n if n > 0 => {
                    let n = n as usize;
                    if !input.write(&buffer[..n], 0, n) {
                        break;
                    }
                    if events.send(SessionEvent::InputAvailable).is_err() {
                        break;
                    }
                }
                _ => {
                    let error = io::Error::last_os_error();
                    if matches!(
                        error.kind(),
                        io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock
                    ) {
                        continue;
                    }
                    break;
                }
            }
        }
    })
}

/// Spawns the writer thread: bytes from the channel are written to the PTY.
/// Polls `master_fd` together with `cancel_fd` so a stalled PTY write never
/// blocks `shutdown()`.
fn start_writer(
    master_fd: RawFd,
    cancel_fd: RawFd,
    writer_rx: Receiver<Vec<u8>>,
) -> JoinHandle<()> {
    std::thread::spawn(move || {
        'outer: while let Ok(data) = writer_rx.recv() {
            let mut written = 0;
            while written < data.len() {
                let mut fds = [
                    libc::pollfd {
                        fd: master_fd,
                        events: libc::POLLOUT,
                        revents: 0,
                    },
                    libc::pollfd {
                        fd: cancel_fd,
                        events: libc::POLLIN,
                        revents: 0,
                    },
                ];
                let poll_result =
                    unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, -1) };
                if poll_result < 0 {
                    if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                        continue;
                    }
                    break 'outer;
                }
                if (fds[1].revents & libc::POLLIN) != 0 {
                    // Shutdown requested.
                    break 'outer;
                }
                if (fds[0].revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL)) != 0 {
                    break 'outer;
                }
                if (fds[0].revents & libc::POLLOUT) == 0 {
                    continue;
                }

                let result = unsafe {
                    libc::write(
                        master_fd,
                        data[written..].as_ptr().cast(),
                        data.len() - written,
                    )
                };
                match result {
                    n if n > 0 => written += n as usize,
                    0 => break 'outer,
                    _ => {
                        let error = io::Error::last_os_error();
                        if matches!(
                            error.kind(),
                            io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock
                        ) {
                            continue;
                        }
                        break 'outer; // EIO (child gone) or a shutdown race.
                    }
                }
            }
        }
    })
}

/// Spawns the waiter thread: reports the exit status and marks the pid reaped.
fn start_waiter(
    pid: Arc<AtomicI32>,
    exit_status: Arc<AtomicI32>,
    closed: Arc<AtomicBool>,
    events: Sender<SessionEvent>,
) -> JoinHandle<()> {
    std::thread::spawn(move || {
        let original = pid.load(Ordering::SeqCst);
        if original > 0 {
            let status = pty::wait_for(original);
            exit_status.store(status, Ordering::SeqCst);
            pid.store(-1, Ordering::SeqCst);
            if !closed.load(Ordering::SeqCst) {
                let _ = events.send(SessionEvent::Exited(status));
            }
        }
    })
}
