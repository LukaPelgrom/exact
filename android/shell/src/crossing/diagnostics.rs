use super::MainHandle;
use nix::sys::signal::{SigSet, Signal};
use rustix::fs::{fcntl_getfl, OFlags};
use rustix::io::fcntl_dupfd_cloexec;
use rustix::net::{send, sockopt, SendFlags};
use rustix::pipe::fcntl_getpipe_size;
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd};
use std::os::unix::fs::OpenOptionsExt;
use std::sync::mpsc::{sync_channel, SyncSender};

const CAPACITY: usize = 1;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Diagnostic {
    WindowTimeout(u64),
    #[cfg(any(test, target_os = "android"))]
    ThermalUnregister(i32),
}

impl Diagnostic {
    fn line(self) -> String {
        match self {
            Self::WindowTimeout(sequence) => {
                format!("Android surfaceDestroyed timed out for window {sequence}\n")
            }
            #[cfg(any(test, target_os = "android"))]
            Self::ThermalUnregister(code) => {
                format!("Unregister the Android thermal listener: {code}\n")
            }
        }
    }
}

#[derive(Debug)]
pub(super) struct Worker {
    send: SyncSender<Diagnostic>,
    #[cfg(all(test, target_os = "linux"))]
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Worker {
    pub(super) fn stderr() -> Option<Self> {
        Self::start(|message| write_diagnostic(io::stderr().as_fd(), message, open_nonblocking))
    }

    fn start(write: impl FnMut(Diagnostic) + Send + 'static) -> Option<Self> {
        Self::with_capacity(CAPACITY, write)
    }

    fn with_capacity(
        capacity: usize,
        mut write: impl FnMut(Diagnostic) + Send + 'static,
    ) -> Option<Self> {
        let (send, receive) = sync_channel(capacity);
        #[cfg(all(test, target_os = "linux"))]
        tests::WORKER_STARTS.with(|count| count.set(count.get() + 1));
        let _thread = std::thread::Builder::new()
            .spawn(move || {
                let mut blocked = SigSet::empty();
                blocked.add(Signal::SIGPIPE);
                if blocked.thread_block().is_err() {
                    return;
                }
                for message in receive {
                    write(message);
                }
            })
            .ok()?;
        Some(Self {
            send,
            #[cfg(all(test, target_os = "linux"))]
            thread: Some(_thread),
        })
    }
}

fn write_diagnostic(
    sink: BorrowedFd<'_>,
    message: Diagnostic,
    reopen: impl FnOnce(BorrowedFd<'_>) -> io::Result<File>,
) {
    // Both probes stay in the kernel without asking the filesystem for metadata.
    if sockopt::socket_type(sink).is_ok() {
        let flags = SendFlags::DONTWAIT | SendFlags::NOSIGNAL;
        let _ = send(sink, message.line().as_bytes(), flags);
    } else if let Ok(pipe) = pin_pipe(sink, |fd| fcntl_dupfd_cloexec(fd, 0)) {
        let output = reopen(pipe.as_fd());
        drop(pipe);
        if let Ok(mut output) = output {
            let _ = output.write(message.line().as_bytes());
        }
    }
}

fn pin_pipe(
    sink: BorrowedFd<'_>,
    duplicate: impl FnOnce(BorrowedFd<'_>) -> rustix::io::Result<OwnedFd>,
) -> rustix::io::Result<OwnedFd> {
    fcntl_getpipe_size(sink)?;
    let pipe = duplicate(sink)?;
    // stderr can change between the first probe and the duplicate.
    fcntl_getpipe_size(&pipe)?;
    let access = fcntl_getfl(&pipe)? & OFlags::ACCMODE;
    if !matches!(access, OFlags::WRONLY | OFlags::RDWR) {
        return Err(rustix::io::Errno::BADF);
    }
    Ok(pipe)
}

fn open_nonblocking(pipe: BorrowedFd<'_>) -> io::Result<File> {
    // Reopening gives the pipe writer independent status flags.
    OpenOptions::new()
        .write(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(format!("/proc/self/fd/{}", pipe.as_raw_fd()))
}

impl<W: Send + 'static> MainHandle<W> {
    pub(crate) fn diagnostic(&self, message: Diagnostic) {
        if let Some(worker) = &self.0.diagnostics {
            let _ = worker.send.try_send(message);
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
#[allow(unsafe_code)]
mod tests;
