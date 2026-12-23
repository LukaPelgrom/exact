//! The app's `exact:http` requests reach the network through a host-registered sender,
//! URLSession on Apple: the system TLS stack and App Transport Security apply, and no TLS
//! crate is linked. The capability's grant and address checks run before the sender.
//!
//! Each hop goes through a loopback relay that connects once to the checked address.
//! SOCKS5 keeps the original URL for TLS. For destinations that bypass proxies,
//! the sender uses the relay port in the URL and the original authority in Host.
use exact_js_ibex::capsec_carriers::{
    CarrierError, HttpCalls, HttpEvent as Message, HttpRequest, HttpResponse, HttpTransport,
};
use std::ffi::c_void;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::os::{fd::AsRawFd, unix::net::UnixStream};
use std::sync::mpsc::{sync_channel, SyncSender};

/// Event 4 reserves the response head. Event 0 carries the status and header pairs,
/// 1 a body chunk, 2 the end and 3 a transport error. The sender reports 2 or 3 exactly once,
/// last. A chunk returns false once the carrier has dropped the body.
type Event = unsafe extern "C" fn(*const c_void, u8, u16, *const u8, usize) -> bool;
/// Prepare a suspended task, or return null after reporting event 3.
pub(crate) type Start =
    unsafe extern "C" fn(*const u8, usize, *const u8, usize, *const c_void, Event) -> *mut c_void;
/// Resume once under the ticket lock, then cancel and release on drop.
pub(crate) type Control = unsafe extern "C" fn(*mut c_void, bool);

#[derive(Clone)]
pub(crate) struct Sender<C> {
    pub(crate) owner: std::sync::Weak<HttpCalls<C>>,
    pub(crate) start: Start,
    pub(crate) control: Control,
}

unsafe extern "C" fn event(
    out: *const c_void,
    kind: u8,
    status: u16,
    data: *const u8,
    len: usize,
) -> bool {
    let bytes = if data.is_null() || len == 0 {
        &[][..]
    } else {
        std::slice::from_raw_parts(data, len)
    };
    let events = out.cast::<SyncSender<Message>>();
    // The delegate reserves the fields before encoding. Check the actual size
    // again before copying, excluding the line separators.
    let reserve = |total| {
        let (allow, answer) = sync_channel(0);
        (*events).send(Message::Reserve(total, allow)).is_ok() && answer.recv().is_ok()
    };
    let text = || String::from_utf8_lossy(bytes).into_owned();
    let message = match kind {
        4 => return reserve(len),
        0 if bytes.is_empty() => Message::Head(status, vec![]),
        0 => {
            let Ok(fields) = std::str::from_utf8(bytes) else {
                return false;
            };
            let mut lines = fields.split('\n');
            if !reserve(3 + lines.clone().map(str::len).sum::<usize>()) {
                return false;
            }
            let mut pairs = Vec::new();
            while let Some(name) = lines.next() {
                let Some(value) = lines.next() else {
                    return false;
                };
                pairs.push((name.to_owned(), value.to_owned()));
            }
            Message::Head(status, pairs)
        }
        // Foundation chooses the callback size. Bound the bytes in each of the four slots.
        1 => {
            return bytes
                .chunks(64 * 1024)
                .all(|chunk| (*events).send(Message::Chunk(chunk.to_vec())).is_ok())
        }
        2 => Message::End(Ok(())),
        _ => Message::End(Err(text())),
    };
    let sent = (*events).send(message).is_ok();
    if kind >= 2 {
        drop(Box::from_raw(events.cast_mut()));
    }
    sent
}

struct Task(*mut c_void, Control);

// The host supplies a thread-safe cancel and release callback.
unsafe impl Send for Task {}

impl Drop for Task {
    fn drop(&mut self) {
        unsafe { (self.1)(self.0, false) }
    }
}

impl<C: Send + 'static> HttpTransport for Sender<C> {
    fn resolve_ips(&self, host: &str) -> Result<Vec<IpAddr>, String> {
        let host = host.trim_start_matches('[').trim_end_matches(']');
        (host, 0)
            .to_socket_addrs()
            .map(|addrs| addrs.map(|a| a.ip()).collect())
            .map_err(|e| e.to_string())
    }

    fn send_hop(
        &self,
        req: &HttpRequest,
        ip: IpAddr,
        reserve: &mut dyn FnMut(usize) -> Result<(), CarrierError>,
    ) -> Result<HttpResponse<Box<dyn Read>>, CarrierError> {
        let error = |msg: &str| CarrierError::Transport(msg.into());
        let target = SocketAddr::new(ip, req.origin.port);
        let host = req.origin.host.trim_end_matches('.');
        let plain = req.origin.scheme == "http";
        if plain && !ip.is_loopback() {
            return Err(error("Use HTTPS outside loopback"));
        }
        if !plain && cfg!(target_os = "macos") && host == "localhost" {
            return Err(error(
                "For HTTPS to localhost on macOS, grant and use a loopback IP",
            ));
        }
        // URLSession bypasses proxies on loopback. For an HTTPS literal only the port
        // changes, preserving the certificate identity. Names use SOCKS to preserve SNI.
        let direct =
            plain || (ip.is_loopback() && host.trim_matches(['[', ']']).parse::<IpAddr>().is_ok());
        let io_error = |e: std::io::Error| CarrierError::Transport(e.to_string());
        let bind = if direct {
            ip
        } else {
            Ipv4Addr::LOCALHOST.into()
        };
        let listener = TcpListener::bind((bind, 0)).map_err(io_error)?;
        let address = listener.local_addr().map_err(io_error)?;
        let (cancel, stop) = UnixStream::pair().map_err(io_error)?;
        let method = req.method.as_str();
        let mut head = if direct {
            let (scheme, rest) = req
                .url
                .split_once("://")
                .ok_or_else(|| error("Invalid HTTP URL"))?;
            let (authority, path) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
            format!("{scheme}://{address}{path}\n{method}\n0\nHost\n{authority}")
        } else {
            format!("{}\n{method}\n{}", req.url, address.port())
        };
        // The carrier admits only header names and values without newlines.
        for (name, value) in &req.headers {
            use std::fmt::Write;
            write!(head, "\n{name}\n{value}").unwrap();
        }
        let (events, received) = sync_channel(4);
        let (data, len) = (req.body.as_ptr(), req.body.len());
        let task = HttpCalls::start(
            &self.owner,
            || {
                let out = Box::into_raw(Box::new(events)).cast::<c_void>();
                let task =
                    unsafe { (self.start)(head.as_ptr(), head.len(), data, len, out, event) };
                (Task(task, self.control), cancel)
            },
            |(task, _)| unsafe { (task.1)(task.0, true) },
        )
        .map_err(CarrierError::Transport)?;
        // Only a resumed task may open an upstream connection. A URLSession
        // retry after a lost reply (QA1941) finds no second accept.
        std::thread::Builder::new()
            .name("exact-http-relay".into())
            .spawn(move || forward(listener, target, direct, stop))
            .map_err(io_error)?;
        task.response(received, reserve)
    }
}

fn wait(socket: &impl AsRawFd, events: i16, stop: &UnixStream) -> std::io::Result<()> {
    let poll = |fd, events| libc::pollfd {
        fd,
        events,
        revents: 0,
    };
    let mut fds = [
        poll(socket.as_raw_fd(), events),
        poll(stop.as_raw_fd(), libc::POLLIN),
    ];
    // Both descriptors stay borrowed until poll returns. Cancellation wins a tie.
    let ready = unsafe { libc::poll(fds.as_mut_ptr(), 2, 30_000) };
    if ready > 0 && fds[1].revents == 0 {
        Ok(())
    } else {
        Err(std::io::Error::other("HTTP relay interrupted"))
    }
}

fn forward(
    listener: TcpListener,
    target: SocketAddr,
    direct: bool,
    stop: UnixStream,
) -> std::io::Result<()> {
    use socket2::{Domain, Socket, Type};
    listener.set_nonblocking(true)?;
    wait(&listener, libc::POLLIN, &stop)?;
    let (mut client, _) = listener.accept()?;
    drop(listener);
    client.set_nonblocking(false)?;
    if !direct {
        handshake(&mut client, &stop)?;
    }
    let socket = Socket::new(Domain::for_address(target), Type::STREAM, None)?;
    socket.set_nonblocking(true)?;
    if let Err(error) = socket.connect(&target.into()) {
        if error.raw_os_error() != Some(libc::EINPROGRESS) {
            return Err(error);
        }
        wait(&socket, libc::POLLOUT, &stop)?;
        if let Some(error) = socket.take_error()? {
            return Err(error);
        }
    }
    socket.set_nonblocking(false)?;
    let upstream: TcpStream = socket.into();
    if !direct {
        client.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0])?;
    }
    let (from, to) = (client.try_clone()?, upstream.try_clone()?);
    std::thread::Builder::new().spawn(move || copy_then_close(from, to))?;
    copy_then_close(upstream, client);
    Ok(())
}

// Consume the SOCKS5 destination (RFC 1928). Only the carrier chooses the peer.
fn handshake(client: &mut TcpStream, stop: &UnixStream) -> std::io::Result<()> {
    let byte = || {
        wait(client, libc::POLLIN, stop)?;
        let mut b = [0];
        (&*client).read_exact(&mut b)?;
        Ok::<_, std::io::Error>(b[0])
    };
    if byte()? != 5 {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    let mut anonymous = false;
    for _ in 0..byte()? {
        anonymous |= byte()? == 0;
    }
    if !anonymous {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    (&*client).write_all(&[5, 0])?;
    if [byte()?, byte()?, byte()?] != [5, 1, 0] {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    let address: usize = match byte()? {
        1 => 4,
        4 => 16,
        3 => byte()?.into(),
        _ => return Err(std::io::ErrorKind::InvalidData.into()),
    };
    for _ in 0..address + 2 {
        byte()?;
    }
    Ok(())
}

/// Either direction ending ends the hop: URLSession closes its side when the task ends.
fn copy_then_close(mut from: TcpStream, mut to: TcpStream) {
    let _ = std::io::copy(&mut from, &mut to);
    let _ = from.shutdown(Shutdown::Both);
    let _ = to.shutdown(Shutdown::Both);
}

#[cfg(test)]
#[path = "url_session_tests.rs"]
mod tests;
