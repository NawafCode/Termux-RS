//! Terminal session — a PTY child process coupled to the Java main thread,
//! with the reader/writer/waiter threads moved to Rust. This is the port of
//! the threading model of `TerminalSession.java`.
//!
//! # Threads
//!
//! * **Reader**: polls the PTY master and a cancellation descriptor, and appends
//!   the received bytes to a [`ByteQueue`].
//! * **Parser**: started by [`TerminalSession::attach_emulator`]. It feeds the
//!   queued bytes to the emulator, so a program can go on printing meanwhile.
//! * **Writer**: receives bytes from [`TerminalSession::write`] and writes
//!   them to the PTY master.
//! * **Waiter**: blocks in `waitpid` and reports the exit status.
//!
//! # Without an attached emulator
//!
//! The reader signals `InputAvailable`, and the embedder pulls the queued bytes with
//! [`TerminalSession::read_available`].
//!
//! # Shutdown
//!
//! [`TerminalSession::shutdown`] signals the reader through the cancellation
//! descriptor, kills the child if it is still running, releases the writer
//! channel, joins all threads and closes the descriptors. It is
//! idempotent, so it can be called both from the exit handler and from the
//! destructor of the owning handle.

use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::byte_queue::ByteQueue;
use crate::fair_mutex::FairMutex;
use crate::pty;

/// The size of the queue buffering PTY output until it is parsed or the main thread
/// reads it.
const INPUT_QUEUE_SIZE: usize = 64 * 1024;

/// The maximum number of bytes that [`TerminalSession::flush_attached`] takes
/// from the PTY itself.
const MAX_FLUSH_SIZE: usize = 256 * 1024;

/// Result returned after feeding PTY output into an [`AttachedEmulator`].
#[derive(Debug, Default, Clone, Copy)]
pub struct AttachedFeedResult {
    /// Whether DEC Mode 2026 (synchronized output) is currently active.
    pub synchronized_output: bool,
    /// Remaining duration before the Mode 2026 safety timeout expires.
    pub sync_remaining: Option<Duration>,
    /// Whether UI callbacks (bell, clipboard, title, colors, cursor-enabled) are pending.
    pub callbacks_pending: bool,
}

/// Sink attached to a [`TerminalSession`] to parse PTY output on a
/// background thread instead of forwarding raw bytes to the UI thread.
pub trait AttachedEmulator: Send + Sync {
    /// Parses `bytes` into the emulator, appends any synchronous terminal
    /// response bytes (DA/DSR/CPR) into `reply_out`, and returns state flags.
    fn feed(&self, bytes: &[u8], reply_out: &mut Vec<u8>) -> AttachedFeedResult;

    /// Expires DEC Mode 2026 if its safety timeout has elapsed. Returns `true`
    /// if synchronized output was active and just expired.
    fn expire_synchronized_output(&self) -> bool;
}

/// Callback invoked directly from the background parser thread whenever an
/// attached emulator produces a dirty frame (used by the native GPU renderer).
pub type FrameWakeCallback = Arc<dyn Fn() + Send + Sync>;

/// Events delivered to the embedder through [`TerminalSession::wait_event`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionEvent {
    /// The reader thread appended bytes to the input queue (unattached mode).
    InputAvailable,
    /// The shell process exited with the given waitpid status.
    Exited(i32),
    /// The session was shut down; waiters should stop polling.
    Closed,
    /// The attached emulator parsed new PTY output and a frame is ready.
    FrameReady,
    /// The attached emulator produced UI callbacks (title, bell, clipboard, colors, cursor).
    CallbacksPending,
}

/// Shared state connecting the IO threads, attached emulator, and embedder.
struct AttachedState {
    sink: Mutex<Option<Arc<dyn AttachedEmulator>>>,
    /// Held from reading the PTY until the bytes are in the queue. To read the PTY
    /// elsewhere and keep the order, take this lock and then `feed_lock`. A program
    /// that prints without a pause must not keep others from it.
    read_lock: FairMutex<()>,
    /// Held from taking bytes out of the queue until the emulator has parsed them.
    feed_lock: Mutex<()>,
    frame_dirty: AtomicBool,
    callbacks_dirty: AtomicBool,
    frame_wake: Mutex<Option<FrameWakeCallback>>,
}

impl AttachedState {
    fn new() -> Self {
        Self {
            sink: Mutex::new(None),
            read_lock: FairMutex::new(()),
            feed_lock: Mutex::new(()),
            frame_dirty: AtomicBool::new(false),
            callbacks_dirty: AtomicBool::new(false),
            frame_wake: Mutex::new(None),
        }
    }

    fn notify_frame_ready(&self, events: &Sender<SessionEvent>) {
        if let Some(wake) = self.frame_wake.lock().unwrap().as_ref() {
            wake();
        }
        if !self.frame_dirty.swap(true, Ordering::AcqRel) {
            let _ = events.send(SessionEvent::FrameReady);
        }
    }

    fn notify_callbacks_pending(&self, events: &Sender<SessionEvent>) {
        if !self.callbacks_dirty.swap(true, Ordering::AcqRel) {
            let _ = events.send(SessionEvent::CallbacksPending);
        }
    }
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
    writer_tx: Arc<Mutex<Option<Sender<Vec<u8>>>>>,
    /// The child process id, or -1 once the waiter has reaped it.
    pid: Arc<AtomicI32>,
    /// The waitpid status, valid once the process has been reaped.
    exit_status: Arc<AtomicI32>,
    /// Bytes read from the PTY, waiting for the parser thread or the caller.
    input: Arc<ByteQueue>,
    /// Optional attached background-VT emulator and coalesced dirty flags.
    attached: Arc<AttachedState>,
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
        let (writer_tx_raw, writer_rx) = mpsc::channel::<Vec<u8>>();
        let writer_tx = Arc::new(Mutex::new(Some(writer_tx_raw)));
        let (events_tx, events_rx) = mpsc::channel();
        let pid = Arc::new(AtomicI32::new(pid));
        let exit_status = Arc::new(AtomicI32::new(0));
        let input = Arc::new(ByteQueue::new(INPUT_QUEUE_SIZE));
        let attached = Arc::new(AttachedState::new());
        let closed = Arc::new(AtomicBool::new(false));

        let threads = vec![
            start_reader(
                master_fd,
                cancel_raw,
                input.clone(),
                attached.clone(),
                events_tx.clone(),
            ),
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
            writer_tx,
            pid,
            exit_status,
            input,
            attached,
            events_tx,
            events_rx: Mutex::new(events_rx),
            closed,
            threads: Mutex::new(Some(threads)),
        })
    }

    /// Attaches an emulator sink and starts the thread that feeds it, so VT/ANSI bytes
    /// are parsed without routing output through the UI thread.
    ///
    /// Bytes that are still queued go to `sink` first.
    pub fn attach_emulator(&self, sink: Arc<dyn AttachedEmulator>) {
        // Not while a batch is parsed, so `sink` gets everything after that batch.
        let _guard = self.attached.feed_lock.lock().unwrap();
        let is_first = self.attached.sink.lock().unwrap().replace(sink).is_none();
        if let (true, Some(threads)) = (is_first, self.threads.lock().unwrap().as_mut()) {
            threads.push(start_parser(
                self.input.clone(),
                self.attached.clone(),
                self.writer_tx.clone(),
                self.events_tx.clone(),
            ));
        }
    }

    /// Registers (or clears) a direct native wakeup callback invoked when the
    /// attached emulator produces a dirty frame.
    pub fn set_frame_wake_callback(&self, callback: Option<FrameWakeCallback>) {
        *self.attached.frame_wake.lock().unwrap() = callback;
    }

    /// Clears the coalesced dirty-frame flag. Call before snapshotting/drawing
    /// so concurrent updates from the parser thread always trigger a new event.
    pub fn ack_frame(&self) {
        self.attached.frame_dirty.store(false, Ordering::Release);
    }

    /// Clears the coalesced pending-callbacks flag.
    pub fn ack_callbacks(&self) {
        self.attached
            .callbacks_dirty
            .store(false, Ordering::Release);
    }

    /// Drains any remaining buffered or non-blocking readable PTY bytes into
    /// the attached emulator before teardown (for example on process exit).
    pub fn flush_attached(&self) {
        let Some(sink) = self.attached.sink.lock().unwrap().clone() else {
            return;
        };
        // The reader may wait for space in the queue, so the parser has to go on until
        // the reader is done.
        let _reading = self.attached.read_lock.lock().unwrap();
        let _feeding = self.attached.feed_lock.lock().unwrap();

        let mut pending = Vec::new();
        drain_byte_queue(&self.input, &mut pending);

        if let Some(master) = self.master.lock().unwrap().as_ref() {
            let fd = master.as_raw_fd();
            let mut tmp = [0u8; 8192];
            while pending.len() < MAX_FLUSH_SIZE {
                let n = unsafe { libc::read(fd, tmp.as_mut_ptr().cast(), tmp.len()) };
                if n > 0 {
                    pending.extend_from_slice(&tmp[..n as usize]);
                } else {
                    break;
                }
            }
        }

        if !pending.is_empty() {
            let mut reply = Vec::new();
            let result = sink.feed(&pending, &mut reply);
            forward_replies(&self.writer_tx, reply);
            if result.callbacks_pending {
                self.attached.notify_callbacks_pending(&self.events_tx);
            }
            self.attached.notify_frame_ready(&self.events_tx);
        }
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
    /// number of bytes copied, or 0 if the queue is empty or belongs to an attached
    /// emulator. The caller keeps calling until it gets 0.
    pub fn read_available(&self, buffer: &mut [u8]) -> i32 {
        if self.attached.sink.lock().unwrap().is_some() {
            return 0;
        }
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

        // Close the input queue so the parser and a reader blocked on a full queue
        // (the main thread may be the one draining it, right now) wake up and exit.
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
        // Without holding the lock, which `attach_emulator` takes while the parser
        // thread waits for it.
        let threads = self.threads.lock().unwrap().take();
        for handle in threads.into_iter().flatten() {
            let _ = handle.join();
        }

        // Clear direct native callbacks and detach sink after joining threads.
        self.attached.frame_wake.lock().unwrap().take();
        self.attached.sink.lock().unwrap().take();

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

fn drain_byte_queue(queue: &ByteQueue, dst: &mut Vec<u8>) {
    let mut tmp = [0u8; 8192];
    loop {
        let n = queue.read(&mut tmp, false);
        if n <= 0 {
            break;
        }
        dst.extend_from_slice(&tmp[..n as usize]);
    }
}

fn forward_replies(writer_tx: &Arc<Mutex<Option<Sender<Vec<u8>>>>>, reply: Vec<u8>) {
    if reply.is_empty() {
        return;
    }
    let sender = writer_tx.lock().unwrap().clone();
    if let Some(sender) = sender {
        let _ = sender.send(reply);
    }
}

/// Spawns the reader thread, which appends output to `input`. Without an attached
/// emulator it also sends `SessionEvent::InputAvailable`.
fn start_reader(
    master_fd: RawFd,
    cancel_fd: RawFd,
    input: Arc<ByteQueue>,
    attached: Arc<AttachedState>,
    events: Sender<SessionEvent>,
) -> JoinHandle<()> {
    std::thread::spawn(move || {
        let mut buffer = vec![0u8; INPUT_QUEUE_SIZE];
        let mut is_open = true;
        while is_open {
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

            let _guard = attached.read_lock.lock().unwrap();
            // The kernel returns at most a page at a time.
            let mut length = 0;
            while length < buffer.len() {
                let free = &mut buffer[length..];
                match unsafe { libc::read(master_fd, free.as_mut_ptr().cast(), free.len()) } {
                    n if n > 0 => length += n as usize,
                    0 => {
                        is_open = false; // EOF: the child side closed.
                        break;
                    }
                    _ => match io::Error::last_os_error().kind() {
                        io::ErrorKind::Interrupted => {}
                        io::ErrorKind::WouldBlock => break,
                        _ => {
                            is_open = false;
                            break;
                        }
                    },
                }
            }
            if length == 0 {
                continue;
            }
            if !input.write(&buffer, 0, length) {
                break;
            }
            if attached.sink.lock().unwrap().is_none()
                && events.send(SessionEvent::InputAvailable).is_err()
            {
                break;
            }
        }
    })
}

/// Spawns the parser thread, which feeds `input` to the attached emulator, forwards
/// its responses straight to the PTY writer, honors DEC Mode 2026 synchronized output
/// (with safety timeout), and coalesces dirty-frame notifications.
fn start_parser(
    input: Arc<ByteQueue>,
    attached: Arc<AttachedState>,
    writer_tx: Arc<Mutex<Option<Sender<Vec<u8>>>>>,
    events: Sender<SessionEvent>,
) -> JoinHandle<()> {
    std::thread::spawn(move || {
        let mut batch = vec![0u8; INPUT_QUEUE_SIZE];
        // When to show synchronized output even though the program did not end it.
        let mut sync_deadline: Option<Instant> = None;
        loop {
            let timeout =
                sync_deadline.map(|deadline| deadline.saturating_duration_since(Instant::now()));
            let is_readable = input.wait_readable(timeout);

            let _guard = attached.feed_lock.lock().unwrap();
            let Some(sink) = attached.sink.lock().unwrap().clone() else {
                break;
            };
            if !is_readable {
                sync_deadline = None;
                sink.expire_synchronized_output();
                attached.notify_frame_ready(&events);
                continue;
            }
            let length = match input.read(&mut batch, false) {
                0 => continue, // Flushed meanwhile.
                n if n > 0 => n as usize,
                _ => break, // Shutdown requested.
            };

            let mut reply = Vec::new();
            let result = sink.feed(&batch[..length], &mut reply);
            forward_replies(&writer_tx, reply);
            if result.callbacks_pending {
                attached.notify_callbacks_pending(&events);
            }
            sync_deadline = if result.synchronized_output {
                let remaining = result.sync_remaining.unwrap_or(Duration::from_millis(1));
                Some(Instant::now() + remaining)
            } else {
                attached.notify_frame_ready(&events);
                None
            };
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
