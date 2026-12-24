use crate::{
    capsule::FrameData,
    cause,
    codec::{parts, Part, MAGIC, MAX_CAPSULE_BYTES},
    refusal, Capsule, Error,
};
use exact_game_core::Identity;
#[cfg(test)]
use exact_game_core::InputEvent;
use exact_game_data::{self as data, Data, Writer};

const NAMES: [&str; 13] = [
    "identity",
    "schema",
    "input-shapes",
    "rate",
    "seed",
    "chance",
    "arguments",
    "start",
    "through",
    "hash-every",
    "checkpoint-every",
    "starting-save",
    "chain-version",
];
fn utf8(e: std::str::Utf8Error) -> Error {
    refusal::text_cause(cause::utf8(e))
}
pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
pub(crate) fn unhex(s: &str) -> Result<Vec<u8>, Error> {
    if !s.len().is_multiple_of(2) {
        return Err(refusal::half_byte());
    }
    let (pairs, _) = s.as_bytes().as_chunks::<2>();
    let digit = |b: u8| char::from(b).to_digit(16);
    pairs
        .iter()
        .map(|&[high, low]| Some((digit(high)? << 4 | digit(low)?) as u8))
        .collect::<Option<_>>()
        .ok_or_else(|| refusal::text_cause(refusal::int_digit().0))
}
pub(crate) fn name(s: &str) -> String {
    if s.is_empty() {
        return "%".into();
    }
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"_-./".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02x}")
            }
        })
        .collect()
}
pub(crate) fn unname(s: &str) -> Result<String, Error> {
    if s == "%" {
        return Ok(String::new());
    }
    let mut out = vec![];
    let mut i = 0;
    while i < s.len() {
        if s.as_bytes()[i] == b'%' {
            let end = i + 3;
            out.extend(unhex(s.get(i + 1..end).ok_or_else(refusal::name_escape)?)?);
            i = end;
        } else {
            out.push(s.as_bytes()[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|e| utf8(e.utf8_error()))
}
fn parse<T: std::str::FromStr>(s: Option<&str>) -> Result<T, Error> {
    s.ok_or_else(refusal::text_field)?
        .parse()
        .map_err(|_| refusal::text_number())
}
fn malformed(e: data::DecodeError) -> Error {
    refusal::malformed(cause::decode(e))
}
/// The most bytes a capsule's text may hold: four times [`MAX_CAPSULE_BYTES`]. The text form
/// writes no part in more than four characters a byte: a hexadecimal payload in two, a
/// number of eight bytes in at most twenty digits beside a tick of as many, and an event's
/// values in fewer. A longer text is refused before any of it is parsed, and `to_text`
/// refuses to write one.
pub const MAX_CAPSULE_TEXT: usize = 4 * MAX_CAPSULE_BYTES;
/// Refuses a part that would carry the capsule `w` holds over its byte limit, before the
/// part is decoded: a part is its tag, its flag, its length and its payload.
fn room(w: &Writer, payload: usize) -> Result<(), Error> {
    let len = w.as_bytes().len() + 7 + payload;
    match len > MAX_CAPSULE_BYTES {
        true => Err(refusal::capsule_size(len, MAX_CAPSULE_BYTES)),
        false => Ok(()),
    }
}
/// A hexadecimal payload, refused before it is decoded where it would carry the capsule
/// over its byte limit.
fn payload(w: &Writer, hex: &str) -> Result<Vec<u8>, Error> {
    room(w, hex.len() / 2)?;
    unhex(hex)
}
/// A frame's payload, as the derived `FrameData` writes it: its ordinal, its count and its
/// events, each held to what is left of the budget before its values are decoded.
fn frame(w: &Writer, ordinal: u64, body: &str, shapes: &[u8]) -> Result<Vec<u8>, Error> {
    let mut frame = Writer::new();
    frame.u64(ordinal);
    if body.is_empty() {
        frame.len(0);
        return Ok(frame.into_bytes());
    }
    frame.len(body.matches(" ; ").count() + 1);
    for event in body.split(" ; ") {
        let used = w.as_bytes().len() + 7 + frame.as_bytes().len();
        crate::events::read(event, shapes, used)?.encode(&mut frame);
        room(w, frame.as_bytes().len())?;
    }
    Ok(frame.into_bytes())
}
impl Capsule {
    /// One line per tagged part. Events have names; only opaque payloads use hex. Refuses
    /// a capsule its reader refuses, one whose input holds no names (a delivery build's,
    /// which writes no text), and a text over [`MAX_CAPSULE_TEXT`].
    pub fn to_text(&self) -> Result<String, Error> {
        if data::shown("names").is_empty() {
            return Err(refusal::text_names());
        }
        let input_shapes = &self.header.input_shapes;
        #[cfg(test)]
        let current = crate::events::metadata(&InputEvent::shape());
        #[cfg(test)]
        let input_shapes = if crate::fault!(self, IgnoreNames) {
            &current
        } else {
            input_shapes
        };
        let mut out = String::from("exact3-capsule-4\n");
        let mut tick = 0;
        for p in parts(&self.encode())? {
            let b = &p.bytes;
            let scalar = || data::decode::<u64>(b).map_err(malformed);
            let line = match p.tag {
                1 => {
                    let id = data::decode::<Identity>(b).map_err(malformed)?;
                    format!("identity {} {}", id.logic, id.content)
                }
                2 | 3 | 7 | 12 => format!("{} {}", NAMES[p.tag as usize - 1], hex(b)),
                4 => format!("rate {}", data::decode::<u32>(b).map_err(malformed)?),
                5 | 6 | 8..=11 | 13 => format!("{} {}", NAMES[p.tag as usize - 1], scalar()?),
                20 => {
                    tick = scalar()?;
                    format!("{tick} tick")
                }
                21 | 22 | 256..=511 => {
                    let who = if p.tag == 21 {
                        "args".into()
                    } else if p.tag == 22 {
                        "messages".into()
                    } else {
                        format!("p{}", p.tag - 256)
                    };
                    let FrameData(ordinal, events) = data::decode(b).map_err(malformed)?;
                    let events = events
                        .iter()
                        .map(|e| crate::events::render(e, input_shapes))
                        .collect::<Result<Vec<_>, _>>()?;
                    format!("{tick} {who} #{ordinal} {}", events.join(" ; "))
                }
                23..=25 => format!(
                    "{tick} {} {}",
                    ["hash", "emitted", "chain"][(p.tag - 23) as usize],
                    scalar()?
                ),
                30 => format!("checkpoint {}", hex(b)),
                41 if !crate::fault!(self, CrashMarkerOptional) => "crashed".into(),
                255 => format!("end {}", scalar()?),
                _ => format!("optional {} {}", p.tag, hex(b)),
            };
            out.push_str(&line);
            out.push('\n');
            if out.len() > MAX_CAPSULE_TEXT {
                return Err(refusal::text_size(out.len(), MAX_CAPSULE_TEXT));
            }
        }
        Ok(out)
    }
    /// Reads the text `to_text` writes. Refuses a text over [`MAX_CAPSULE_TEXT`] before
    /// parsing any of it, a part that would carry the capsule over [`MAX_CAPSULE_BYTES`]
    /// before decoding it, and every text in a build that holds no names (a delivery).
    pub fn from_text(text: &str) -> Result<Self, Error> {
        if data::shown("names").is_empty() {
            return Err(refusal::text_names());
        }
        if text.len() > MAX_CAPSULE_TEXT {
            return Err(refusal::text_size(text.len(), MAX_CAPSULE_TEXT));
        }
        let mut lines = text.lines();
        if lines.next() != Some("exact3-capsule-4") {
            return Err(refusal::text_version());
        }
        let mut w = Writer::new();
        w.raw(MAGIC);
        let mut current = None;
        let mut shapes = vec![];
        for line in lines {
            let (key, rest) = line.split_once(' ').unwrap_or((line, ""));
            let (tag, required, bytes) = if let Ok(tick) = key.parse::<u64>() {
                let (kind, body) = rest.split_once(' ').unwrap_or((rest, ""));
                if kind != "tick" && current != Some(tick) {
                    return Err(refusal::text_tick_first());
                }
                match kind {
                    "tick" if body.is_empty() => {
                        current = Some(tick);
                        (20, true, data::encode(&tick))
                    }
                    "hash" | "emitted" | "chain" => (
                        match kind {
                            "hash" => 23,
                            "emitted" => 24,
                            _ => 25,
                        },
                        true,
                        data::encode(&parse::<u64>(Some(body))?),
                    ),
                    _ => {
                        let tag = if kind == "args" {
                            21
                        } else if kind == "messages" {
                            22
                        } else {
                            256 + u16::from(parse::<u8>(kind.strip_prefix('p'))?)
                        };
                        let (order, body) = body.split_once(' ').unwrap_or((body, ""));
                        let ordinal = parse::<u64>(order.strip_prefix('#'))?;
                        (tag, true, frame(&w, ordinal, body, &shapes)?)
                    }
                }
            } else {
                let tag = NAMES.iter().position(|n| *n == key).map(|i| i as u16 + 1);
                match tag {
                    Some(1) => {
                        let mut v = rest.split_whitespace();
                        let id = Identity {
                            logic: parse(v.next())?,
                            content: parse(v.next())?,
                        };
                        if v.next().is_some() {
                            return Err(refusal::identity_field());
                        }
                        (1, true, data::encode(&id))
                    }
                    Some(tag @ (2 | 3 | 7 | 12)) => (tag, true, payload(&w, rest)?),
                    Some(4) => (4, true, data::encode(&parse::<u32>(Some(rest))?)),
                    Some(tag) => (tag, true, data::encode(&parse::<u64>(Some(rest))?)),
                    None if key == "checkpoint" => (30, false, payload(&w, rest)?),
                    None if key == "crashed" && rest.is_empty() => (41, true, vec![]),
                    None if key == "end" => (255, true, data::encode(&parse::<u64>(Some(rest))?)),
                    None if key == "optional" => {
                        let (tag, bytes) =
                            rest.split_once(' ').ok_or_else(refusal::optional_payload)?;
                        (parse(Some(tag))?, false, payload(&w, bytes)?)
                    }
                    _ => return Err(refusal::text_part()),
                }
            };
            room(&w, bytes.len())?;
            if tag == 3 {
                shapes = bytes.clone();
            }
            Part {
                tag,
                required,
                bytes,
            }
            .write(&mut w);
        }
        Self::decode(w.as_bytes())
    }
}
