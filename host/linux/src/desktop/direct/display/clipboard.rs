//! The seat owns clipboard offers. An incoming transfer belongs to one
//! selection in one editor session, even when the same field regains focus.
use super::*;
use rustix::event::{PollFd, PollFlags};
use std::io::{ErrorKind, Read, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use wayland_client::{
    event_created_child,
    protocol::{wl_data_device, wl_data_device_manager, wl_data_offer, wl_data_source},
    Proxy,
};

const TEXT: [&str; 3] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"];
const LIMIT: usize = 8 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(3);

struct Intent {
    session: u64,
    sent: u64,
    selection: (usize, usize),
}

impl Intent {
    fn current(&self, session: u64, sent: u64, anchor: usize, cursor: usize) -> bool {
        self.session == session && self.sent == sent && self.selection == (anchor, cursor)
    }
}

fn line(data: &[u8], repeat: usize) -> Option<&str> {
    std::str::from_utf8(data)
        .ok()?
        .split(['\r', '\n'])
        .next()
        .filter(|s| !s.is_empty() && !s.contains('\0') && repeat <= LIMIT / s.len())
}

struct Paste {
    reader: UnixStream,
    text: Vec<u8>,
    repeat: usize,
    intent: Intent,
    value: String,
    until: Instant,
}

struct SendText {
    fd: std::fs::File,
    value: Arc<str>,
    start: usize,
    until: Instant,
}

pub(super) struct Clipboard {
    manager: wl_data_device_manager::WlDataDeviceManager,
    device: wl_data_device::WlDataDevice,
    offered: Option<(usize, String)>,
    offer: Option<wl_data_offer::WlDataOffer>,
    drag: Option<wl_data_offer::WlDataOffer>,
    mime: Option<String>,
    // A second key may arrive before the compositor echoes set_selection.
    pending: Option<Arc<str>>,
    paste: Option<Paste>,
    writes: Vec<SendText>,
}

impl Clipboard {
    pub fn bind(
        globals: &GlobalList,
        seat: &wl_seat::WlSeat,
        handle: &QueueHandle<Surface>,
    ) -> Option<Box<Self>> {
        let manager: wl_data_device_manager::WlDataDeviceManager =
            globals.bind(handle, 1..=3, ()).ok()?;
        Some(Box::new(Self {
            device: manager.get_data_device(seat, handle, ()),
            manager,
            offered: None,
            pending: None,
            offer: None,
            drag: None,
            mime: None,
            paste: None,
            writes: Vec::new(),
        }))
    }

    pub fn select(&mut self, offer: Option<wl_data_offer::WlDataOffer>, mime: Option<String>) {
        if let Some(old) = self.offer.take() {
            old.destroy();
        }
        self.offer = offer;
        self.mime = mime;
        self.pending = None;
        self.paste = None;
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.writes
            .iter()
            .map(|s| s.until)
            .chain(self.paste.as_ref().map(|p| p.until))
            .min()
    }

    pub(super) fn shortcut(
        &mut self,
        host: &mut Model,
        code: u32,
        serial: u32,
        handle: &QueueHandle<Surface>,
    ) -> bool {
        let Some(map) = &host.keyboard else {
            return false;
        };
        if !host.window_active || map.modifiers() != super::super::keyboard::CONTROL {
            return false;
        }
        let Some(e) = host.editor.as_mut().filter(|e| e.mark.is_none()) else {
            return false;
        };
        e.compose.cancel();
        match map.translate(code).symbol {
            symbol @ (67 | 99 | 88 | 120) => {
                let text = &e.value[e.anchor.min(e.cursor)..e.anchor.max(e.cursor)];
                if !text.is_empty() && text.len() <= LIMIT {
                    let copy = Arc::<str>::from(text);
                    let source = self.manager.create_data_source(handle, copy.clone());
                    for mime in TEXT {
                        source.offer(mime.into());
                    }
                    self.device.set_selection(Some(&source), serial);
                    self.select(None, None);
                    self.pending = Some(copy);
                    if matches!(symbol, 88 | 120) {
                        host.commit_text((0, 0), Some(""));
                    }
                }
            }
            86 | 118 => {
                if let Some(copy) = &self.pending {
                    host.commit_text((0, 0), Some(copy));
                } else if let (Some(offer), Some(mime)) = (&self.offer, &self.mime) {
                    if let Some(p) = self.paste.as_mut().filter(|p| {
                        p.intent.current(e.session, e.sent, e.anchor, e.cursor)
                            && p.value == e.value
                            && p.until > Instant::now()
                    }) {
                        p.repeat = p.repeat.saturating_add(1);
                        return true;
                    }
                    let Ok((reader, writer)) = UnixStream::pair() else {
                        return true;
                    };
                    if reader.set_nonblocking(true).is_ok() {
                        offer.receive(mime.clone(), writer.as_fd());
                        self.paste = Some(Paste {
                            reader,
                            text: Vec::new(),
                            repeat: 1,
                            intent: Intent {
                                session: e.session,
                                sent: e.sent,
                                selection: (e.anchor, e.cursor),
                            },
                            value: e.value.clone(),
                            until: Instant::now() + TIMEOUT,
                        });
                    }
                }
            }
            _ => return false,
        }
        true
    }

    pub fn pump(&mut self, host: &mut Model) {
        let now = Instant::now();
        self.writes.retain_mut(|s| {
            if now >= s.until {
                return false;
            }
            match s.fd.write(&s.value.as_bytes()[s.start..]) {
                Ok(n) => {
                    s.start += n;
                    n > 0 && s.start < s.value.len()
                }
                Err(e) => matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted),
            }
        });
        let Some(mut p) = self.paste.take() else {
            return;
        };
        let Some(e) = host.editor.as_ref() else {
            return;
        };
        if now >= p.until
            || !host.window_active
            || e.mark.is_some()
            || !p.intent.current(e.session, e.sent, e.anchor, e.cursor)
        {
            return;
        }
        let mut part = [0; 16384];
        match p.reader.read(&mut part) {
            Ok(0) => {
                if let Some(text) = line(&p.text, p.repeat).filter(|_| e.value == p.value) {
                    if p.repeat == 1 {
                        host.commit_text((0, 0), Some(text));
                    } else {
                        host.commit_text((0, 0), Some(&text.repeat(p.repeat)));
                    }
                }
                return;
            }
            Ok(n) if n + p.text.len() <= LIMIT => p.text.extend_from_slice(&part[..n]),
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {}
            _ => return,
        }
        self.paste = Some(p);
    }
}

impl Output {
    pub(super) fn transfers(&self) -> impl Iterator<Item = PollFd<'_>> {
        self.clipboard.iter().flat_map(|c| {
            c.writes
                .iter()
                .map(|s| PollFd::new(&s.fd, PollFlags::OUT))
                .chain(
                    c.paste
                        .iter()
                        .map(|p| PollFd::new(&p.reader, PollFlags::IN)),
                )
        })
    }
}

delegate_noop!(Surface: ignore wl_data_device_manager::WlDataDeviceManager);
impl Dispatch<wl_data_device::WlDataDevice, ()> for Surface {
    event_created_child!(Surface, wl_data_device::WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (wl_data_offer::WlDataOffer, ()),
    ]);
    fn event(
        state: &mut Self,
        _: &wl_data_device::WlDataDevice,
        event: wl_data_device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use wl_data_device::Event;
        let Some(c) = &mut state.output.clipboard else {
            return;
        };
        match event {
            Event::DataOffer { .. } => c.offered = None,
            Event::Selection { id } => state
                .input
                .push(Input::Selection(id, c.offered.take().map(|(_, mime)| mime))),
            Event::Enter { id, .. } => c.drag = id,
            Event::Leave | Event::Drop => {
                if let Some(old) = c.drag.take() {
                    old.destroy()
                }
            }
            _ => {}
        }
    }
}
dispatch!(wl_data_offer::WlDataOffer, (), |state, _, event, _| {
    if let wl_data_offer::Event::Offer { mime_type } = event {
        if let Some(i) = TEXT.iter().position(|t| t.eq_ignore_ascii_case(&mime_type)) {
            let c = state.output.clipboard.as_mut().unwrap();
            if c.offered.as_ref().is_none_or(|(rank, _)| i < *rank) {
                c.offered = Some((i, mime_type));
            }
        }
    }
});

dispatch!(
    wl_data_source::WlDataSource,
    Arc<str>,
    |state, source, event, _| {
        match event {
            wl_data_source::Event::Cancelled => source.destroy(),
            wl_data_source::Event::Send { mime_type, fd } if TEXT.contains(&mime_type.as_str()) => {
                let c = state.output.clipboard.as_mut().unwrap();
                if c.writes.len() < 8 && nonblocking(&fd).is_ok() {
                    c.writes.push(SendText {
                        fd: fd.into(),
                        value: source.data::<Arc<str>>().unwrap().clone(),
                        start: 0,
                        until: Instant::now() + TIMEOUT,
                    });
                }
            }
            _ => {}
        }
    }
);

fn nonblocking(fd: &OwnedFd) -> rustix::io::Result<()> {
    use rustix::fs::{fcntl_getfl, fcntl_setfl, OFlags};
    fcntl_setfl(fd, fcntl_getfl(fd)? | OFlags::NONBLOCK)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeded_clipboard_refuses_changed_fields_and_bad_text() {
        let intent = Intent {
            session: 1,
            sent: 2,
            selection: (5, 1),
        };
        assert!(intent.current(1, 2, 5, 1));
        assert!(!intent.current(3, 2, 5, 1));
        assert!(!intent.current(1, 3, 5, 1));
        assert!(!intent.current(1, 2, 0, 1));
        assert!(!intent.current(1, 2, 5, 2));
        assert_eq!(line("💡é\r\nmore".as_bytes(), 1), Some("💡é"));
        assert_eq!(line("é".as_bytes(), LIMIT / 2), Some("é"));
        assert_eq!(line("é".as_bytes(), LIMIT / 2 + 1), None);
        for bytes in [&b""[..], b"\xff", b"\r\n", b"a\0b"] {
            assert_eq!(line(bytes, 1), None);
        }
    }
}
