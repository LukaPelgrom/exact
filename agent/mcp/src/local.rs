//! The app owns consent, storage and a fresh session for each connection (LLP 1213.002).
use crate::{McpSession, OperationHost};
use rustix::event::{poll, PollFd, PollFlags, Timespec};
use rustix::net::{self, AddressFamily, SocketAddrUnix, SocketType};
use std::fs::{self, File, TryLockError};
use std::io::{self, BufReader, BufWriter, ErrorKind, Read, Write};
use std::os::unix::{
    fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt},
    net::{UnixListener, UnixStream},
};
use std::path::{Path, PathBuf};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const FRAME_TIMEOUT: Duration = Duration::from_secs(300);

/// One local client at a time. Drop on the store worker to close the socket and join the session.
pub struct LocalMcp {
    stop: UnixStream,
    worker: Option<JoinHandle<()>>,
}

impl LocalMcp {
    /// Pass the library path from the Mac store's `open`. Return a new session only
    /// with the user's consent. The caller could be any process in this account.
    /// The callback runs on the listener thread. While awaiting consent, use its
    /// `cancelled(wait)` argument for bounded waits and return `None` on cancellation.
    /// This wakes on shutdown, disconnect or the 30-second consent deadline.
    /// Never block on the store worker, which joins this thread on drop.
    pub fn bind<H: OperationHost>(
        library: &Path,
        mut authorize: impl FnMut(&dyn Fn(Duration) -> bool) -> Option<McpSession<H>> + Send + 'static,
    ) -> io::Result<Self> {
        let endpoint = Endpoint::bind(library)?;
        let (stop, cancel) = UnixStream::pair()?;
        let worker = thread::Builder::new()
            .name("exact-mcp".into())
            .spawn(move || {
                while ready(&endpoint.listener, PollFlags::IN, &cancel, None).is_ok() {
                    let peer = match endpoint.listener.accept() {
                        Ok((peer, _)) => peer,
                        Err(e) if transient(e.kind()) => continue,
                        Err(e) => {
                            eprintln!("exact-mcp: accept failed: {e}");
                            break;
                        }
                    };
                    let end = Instant::now() + Duration::from_secs(30);
                    let input = Channel {
                        peer: &peer,
                        cancel: &cancel,
                        deadline: None,
                        frame_timeout: FRAME_TIMEOUT,
                    };
                    let cancelled = |wait| input.cancelled(end, wait);
                    if cancelled(Duration::ZERO) {
                        continue;
                    }
                    let Some(mut session) = authorize(&cancelled) else {
                        continue;
                    };
                    let Ok(writer) = input.grant(end) else {
                        continue;
                    };
                    let _ = session.serve_stdio(BufReader::new(input), writer);
                }
            })?;
        Ok(Self {
            stop,
            worker: Some(worker),
        })
    }
}

impl Drop for LocalMcp {
    fn drop(&mut self) {
        let _ = self.stop.shutdown(std::net::Shutdown::Both);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

struct Endpoint {
    listener: UnixListener,
    path: PathBuf,
    inode: u64,
    _lease: File,
}

impl Endpoint {
    fn bind(library: &Path) -> io::Result<Self> {
        if !library.is_absolute() || library.file_name().is_none() {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "pass the store's absolute library path",
            ));
        }
        let dir = library.with_file_name("mcp");
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&dir)?;
        let metadata = dir.symlink_metadata()?;
        if !metadata.is_dir()
            || metadata.mode() & 0o077 != 0
            || metadata.uid() != rustix::process::geteuid().as_raw()
        {
            return Err(io::Error::new(
                ErrorKind::PermissionDenied,
                "use a private mcp directory owned by this account",
            ));
        }
        // Only the lease holder may replace a socket left by a crashed app.
        let lease = File::open(&dir)?;
        lease.try_lock().map_err(|e| match e {
            TryLockError::WouldBlock => io::Error::new(
                ErrorKind::WouldBlock,
                "local MCP is already running. Reuse its handle or close the other app instance",
            ),
            TryLockError::Error(e) => e,
        })?;
        let path = dir.join("stdio");
        if let Ok(old) = path.symlink_metadata() {
            if !old.file_type().is_socket() {
                return Err(io::Error::new(
                    ErrorKind::AlreadyExists,
                    "move the file at mcp/stdio",
                ));
            }
            fs::remove_file(&path)?;
        }
        // Restrict the socket before the kernel can queue a connection.
        let fd = net::socket(AddressFamily::UNIX, SocketType::STREAM, None)?;
        rustix::io::ioctl_fioclex(&fd)?;
        net::bind(&fd, &SocketAddrUnix::new(&path)?)?;
        let listener = UnixListener::from(fd);
        let inode = path.symlink_metadata()?.ino();
        let endpoint = Self {
            listener,
            path,
            inode,
            _lease: lease,
        };
        fs::set_permissions(&endpoint.path, fs::Permissions::from_mode(0o600))?;
        endpoint.listener.set_nonblocking(true)?;
        net::listen(&endpoint.listener, 1)?;
        Ok(endpoint)
    }
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        if self
            .path
            .symlink_metadata()
            .is_ok_and(|m| m.ino() == self.inode)
        {
            let _ = fs::remove_file(&self.path);
        }
    }
}

fn transient(kind: ErrorKind) -> bool {
    matches!(
        kind,
        ErrorKind::Interrupted | ErrorKind::WouldBlock | ErrorKind::ConnectionAborted
    )
}

fn ready(
    fd: &impl std::os::fd::AsFd,
    events: PollFlags,
    cancel: &UnixStream,
    deadline: Option<Instant>,
) -> io::Result<()> {
    let mut fds = [PollFd::new(fd, events), PollFd::new(cancel, PollFlags::IN)];
    let count = rustix::io::retry_on_intr(|| {
        let timeout = deadline
            .map(|end| Timespec::try_from(end.saturating_duration_since(Instant::now())).unwrap());
        poll(&mut fds, timeout.as_ref())
    })?;
    if count == 0 {
        return Err(ErrorKind::TimedOut.into());
    }
    if !fds[1].revents().is_empty() || !fds[0].revents().intersects(events) {
        return Err(ErrorKind::ConnectionAborted.into());
    }
    Ok(())
}

struct Channel<'a> {
    peer: &'a UnixStream,
    cancel: &'a UnixStream,
    deadline: Option<Instant>,
    frame_timeout: Duration,
}

impl Channel<'_> {
    fn cancelled(&self, end: Instant, wait: Duration) -> bool {
        let now = Instant::now();
        let until = now + wait.min(end.saturating_duration_since(now));
        // Before the grant the helper never sends data. Readability means
        // it disconnected or the peer did not wait for the grant.
        let result = ready(self.peer, PollFlags::IN, self.cancel, Some(until));
        Instant::now() >= end || !result.is_err_and(|e| e.kind() == ErrorKind::TimedOut)
    }

    fn grant(&self, end: Instant) -> io::Result<BufWriter<Self>> {
        self.peer.set_nonblocking(true)?;
        // The helper waits for this empty line before forwarding any client data.
        let mut writer = BufWriter::new(Self {
            deadline: Some(end),
            ..*self
        });
        writer.write_all(b"\n")?;
        writer.flush()?;
        Ok(writer)
    }

    fn transfer(
        &self,
        events: PollFlags,
        mut action: impl FnMut(&UnixStream) -> io::Result<usize>,
    ) -> io::Result<usize> {
        loop {
            if self.deadline.is_some_and(|end| Instant::now() >= end) {
                return Err(ErrorKind::TimedOut.into());
            }
            ready(self.peer, events, self.cancel, self.deadline)?;
            match action(self.peer) {
                Err(e) if e.kind() == ErrorKind::WouldBlock => continue,
                result => return result,
            }
        }
    }
}

impl Read for Channel<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.transfer(PollFlags::IN, |mut peer| peer.read(buf))?;
        // A read can end with a partial frame after several complete ones.
        if n == 0 || buf[..n].ends_with(b"\n") {
            self.deadline = None;
        } else if self.deadline.is_none() || buf[..n].contains(&b'\n') {
            self.deadline = Some(Instant::now() + self.frame_timeout);
        }
        Ok(n)
    }
}

impl Write for Channel<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.deadline
            .get_or_insert_with(|| Instant::now() + self.frame_timeout);
        self.transfer(PollFlags::OUT, |mut peer| peer.write(buf))
    }

    fn flush(&mut self) -> io::Result<()> {
        self.deadline = None;
        Ok(())
    }
}

#[test]
fn seeded_only_an_unfinished_frame_times_out() {
    let (peer, mut client) = UnixStream::pair().unwrap();
    let (_stop, cancel) = UnixStream::pair().unwrap();
    let timeout = Duration::from_millis(25);
    let mut input = Channel {
        peer: &peer,
        cancel: &cancel,
        deadline: None,
        frame_timeout: timeout,
    };
    let mut output = input
        .grant(Instant::now() + Duration::from_secs(10))
        .unwrap();
    let mut line = [0; 5];
    client.read_exact(&mut line[..1]).unwrap();
    assert_eq!(line[0], b'\n');
    for call in [b"init\n", b"ping\n"] {
        // The client may wait before initialize and between calls.
        std::thread::sleep(timeout * 2);
        client.write_all(call).unwrap();
        input.read_exact(&mut line).unwrap();
        output.write_all(&line).unwrap();
        output.flush().unwrap();
        client.read_exact(&mut line).unwrap();
        assert_eq!(&line, call);
    }
    client.write_all(b"ping\npa").unwrap();
    input.read_exact(&mut [0; 7]).unwrap();
    let end = input.deadline.unwrap();
    output.write_all(b"pong\n").unwrap();
    output.flush().unwrap();
    client.write_all(b"rt").unwrap();
    input.read_exact(&mut [0; 2]).unwrap();
    assert_eq!(input.deadline, Some(end));
    assert_eq!(
        input.read(&mut line).unwrap_err().kind(),
        ErrorKind::TimedOut
    );
}
