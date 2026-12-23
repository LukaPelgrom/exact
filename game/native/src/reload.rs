//! Development-only `O14` whole-instance reload control loop over stdio JSONL
//! (`LLP 1183.009` O8–O15; `LLP 1229` D4 Slice 3).
//!
//! Compiled strictly under `#[cfg(debug_assertions)]` (`0 B` in release native binaries, `P9`)
//! with zero additional crate dependencies.

use crate::held::json_escape;
use crate::{Command, Display, Executor, Options, Session, VIEW};
use exact_game_core::{data, ForkBudget, Game, InputEvent, InputKind, Player};
use exact_game_session::{split_with_content, Origin};
use std::io::{self, BufRead, Write};
use std::time::Instant;

const MAX_LINE_BYTES: usize = 32 * 1024 * 1024;
const FORK_BUDGET: ForkBudget = ForkBudget {
    ticks: 4,
    bytes: 8 * 1024 * 1024,
};

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn decode_hex(s: &str) -> Result<Vec<u8>, String> {
    if !s.len().is_multiple_of(2) {
        return Err("odd-length hex string".into());
    }
    let mut out = Vec::with_capacity(s.len() / 2);
    let bytes = s.as_bytes();
    for pair in bytes.as_chunks::<2>().0 {
        let nibble = |c: u8| match c {
            b'0'..=b'9' => Ok(c - b'0'),
            b'a'..=b'f' => Ok(c - b'a' + 10),
            b'A'..=b'F' => Ok(c - b'A' + 10),
            _ => Err(format!("invalid hex byte: {c}")),
        };
        out.push((nibble(pair[0])? << 4) | nibble(pair[1])?);
    }
    Ok(out)
}

/// The text after the first occurrence of a field in a flat JSON line.
fn field<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let (_, rest) = line.split_once(&format!("\"{key}\""))?;
    Some(rest.trim_start().strip_prefix(':')?.trim_start())
}

fn json_str(line: &str, key: &str) -> Option<String> {
    let rest = field(line, key)?.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        if c == '"' {
            return Some(out);
        }
        if c == '\\' {
            match chars.next()? {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                other => out.push(other),
            }
        } else {
            out.push(c);
        }
    }
    None
}

fn json_bool(line: &str, key: &str) -> Option<bool> {
    let rest = field(line, key)?;
    if rest.starts_with("true") {
        Some(true)
    } else if rest.starts_with("false") {
        Some(false)
    } else {
        None
    }
}

fn json_u64(line: &str, key: &str) -> Option<u64> {
    let rest = field(line, key)?;
    let digits = rest.split(|c: char| !c.is_ascii_digit()).next()?;
    digits.parse().ok()
}

fn json_f32(line: &str, key: &str) -> Option<f32> {
    let rest = field(line, key)?;
    let token = rest
        .split(|c: char| !c.is_ascii_digit() && c != '.' && c != '-')
        .next()?;
    token.parse().ok()
}

fn parse_held_list(line: &str) -> Vec<(Player, String)> {
    let Some(raw) = json_str(line, "held") else {
        return Vec::new();
    };
    raw.split(',')
        .filter(|s| !s.is_empty())
        .filter_map(|item| {
            let (p, action) = item.split_once(':')?;
            Some((Player(p.parse().ok()?), action.to_string()))
        })
        .collect()
}

fn format_held_list(held: &[(Player, String)]) -> String {
    held.iter()
        .map(|(p, a)| format!("{}:{a}", p.0))
        .collect::<Vec<_>>()
        .join(",")
}

fn status(session: &mut Session, op: &str) -> Result<String, String> {
    let tick = session.next_tick().map_or(0, |t| t.0);
    let hash = data::hex16(session.hash()?);
    Ok(format!(
        r#"{{"ok":true,"op":"{op}","tick":{tick},"hash":"{hash}"}}"#
    ))
}

/// Runs the `O14` stdio JSONL reload loop on executor `E`.
pub(crate) fn run_stdio<E: Executor, G: Game<Args: Send>>(
    options: &Options<G>,
    command: &Command,
) -> Result<(), String> {
    run_stdio_io(
        options,
        command,
        |pixels| Ok(Box::new(E::offscreen(pixels)?) as Box<dyn Display>),
        io::stdin().lock(),
        io::stdout().lock(),
    )
}

#[cfg(all(any(target_os = "macos", target_os = "linux"), feature = "wgpu"))]
pub(crate) fn run_stdio_chosen<M: crate::chosen::Both, G: Game<Args: Send>>(
    system: &M,
    options: &Options<G>,
    command: &Command,
) -> Result<(), String> {
    let bundle = options.start.shared_bundle();
    run_stdio_io(
        options,
        command,
        |pixels| {
            let (made, _) = crate::chosen::choose(bundle.is_some(), || {
                #[cfg(target_os = "macos")]
                let (device, name) = crate::metal::admitted(system)?;
                #[cfg(target_os = "linux")]
                let (device, name) = crate::vulkan::admitted(system)?;
                let screen = system.screen(device, None, pixels);
                Ok((name, system.shows(screen.map_err(|(c, _)| c)?)))
            });
            match made {
                Some(display) => Ok(display),
                None => system.wgpu(pixels),
            }
        },
        io::stdin().lock(),
        io::stdout().lock(),
    )
}

/// Testable `O14` stdio JSONL driver over any reader/writer and offscreen display factory.
/// Never touches `DirectoryStore` during `warm`/`adopt`/`draw`/abort/replace and suppresses
/// stdout timing reports so stdout carries strictly JSONL replies.
pub fn run_stdio_io<G, F, R, W>(
    options: &Options<G>,
    command: &Command,
    mut make_display: F,
    mut reader: R,
    mut writer: W,
) -> Result<(), String>
where
    G: Game,
    F: FnMut([u32; 2]) -> Result<Box<dyn Display>, String>,
    R: BufRead,
    W: Write,
{
    let (identity, seed, producers) = options.start.parts();
    let mut session = Session::new(1, 0);
    let mut display: Option<Box<dyn Display>> = None;
    let mut size = command.size.unwrap_or(options.size);
    let mut scale = command.scale.unwrap_or(1.0);
    let mut held = true;
    let mut attached = false;
    let mut line = String::new();

    let make_origin = || {
        Ok(Origin::native::<G>(
            identity,
            options.start.args().clone(),
            seed,
            producers.clone(),
        ))
    };

    loop {
        line.clear();
        let n = reader.read_line(&mut line).map_err(|e| e.to_string())?;
        if n == 0 {
            return Ok(());
        }
        if line.len() > MAX_LINE_BYTES {
            let _ = writeln!(
                writer,
                "{{\"ok\":false,\"error\":\"line exceeds maximum reload payload size\"}}"
            );
            let _ = writer.flush();
            continue;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Some(op) = json_str(trimmed, "op") else {
            let _ = writeln!(writer, "{{\"ok\":false,\"error\":\"missing op field\"}}");
            let _ = writer.flush();
            continue;
        };

        let reply: Result<String, String> = (|| match op.as_str() {
            "warm" => {
                let t0 = Instant::now();
                let want_surface = json_bool(trimmed, "surface").unwrap_or(false);
                if let (Some(w), Some(h)) =
                    (json_f32(trimmed, "width"), json_f32(trimmed, "height"))
                {
                    size = [w, h];
                }
                if let Some(s) = json_f32(trimmed, "scale") {
                    scale = s;
                }
                if want_surface && display.is_none() {
                    let pixels = session.pixels(size, scale)?;
                    display = Some(make_display(pixels)?);
                }
                let warm_ms = t0.elapsed().as_secs_f64() * 1000.0;
                Ok(format!(
                    "{{\"ok\":true,\"op\":\"warm\",\"surface\":{},\"warm_ms\":{warm_ms:.2}}}",
                    display.is_some()
                ))
            }
            "start" => {
                session.make(make_origin)?;
                if display.is_some() && !attached {
                    session.attach(VIEW, size, scale)?;
                    attached = true;
                }
                held = false;
                status(&mut session, &op)
            }
            "hold" | "resume" => {
                held = op == "hold";
                status(&mut session, &op)
            }
            "carry" => {
                held = true;
                let save = session.save_whole()?;
                let held_actions = session.holding_actions()?;
                let tick = session.next_tick().map_or(0, |t| t.0);
                let hash = session.hash()?;
                Ok(format!(
                    "{{\"ok\":true,\"op\":\"carry\",\"tick\":{tick},\"hash\":\"{}\",\"save_hex\":\"{}\",\"held\":{}}}",
                    data::hex16(hash),
                    encode_hex(&save),
                    json_escape(&format_held_list(&held_actions))
                ))
            }
            "adopt" => {
                let save_hex = json_str(trimmed, "save_hex")
                    .ok_or_else(|| "adopt requires save_hex".to_string())?;
                let allow_restart = json_bool(trimmed, "allow_restart").unwrap_or(true);
                let still_held = parse_held_list(trimmed);
                let blob = decode_hex(&save_hex)?;
                let (bare_save, content) = split_with_content(&blob)?;
                let outcome = session.adopt_staged(
                    make_origin,
                    bare_save,
                    content.as_ref(),
                    allow_restart,
                )?;
                let probe = session.probe_fork(FORK_BUDGET)?;
                if display.is_some() && !attached {
                    session.attach(VIEW, size, scale)?;
                    attached = true;
                }
                session.reconcile_actions(&still_held)?;
                held = true;
                let tick = session.next_tick().map_or(0, |t| t.0);
                let hash = session.hash()?;
                let refusal_json = match outcome.refusal() {
                    Some(why) => json_escape(why),
                    None => "null".into(),
                };
                Ok(format!(
                    "{{\"ok\":true,\"op\":\"adopt\",\"outcome\":\"{}\",\"refusal\":{refusal_json},\"tick\":{tick},\"hash\":\"{}\",\"paused\":{},\"ticks_run\":{},\"fork_hash\":\"{}\"}}",
                    outcome.as_str(),
                    data::hex16(hash),
                    probe.paused,
                    probe.ticks_run,
                    data::hex16(probe.hash)
                ))
            }
            "draw" => {
                if let Some(disp) = display.as_mut() {
                    if !attached {
                        session.attach(VIEW, size, scale)?;
                        attached = true;
                    }
                    let (frame, _) = session.frame(VIEW, 1.0)?;
                    let encoded_len = exact_gpu_device::encode(&frame).len();
                    let _ = disp.acquire()?;
                    disp.show(frame, false)?;
                    Ok(format!(
                        "{{\"ok\":true,\"op\":\"draw\",\"drawn\":true,\"frame_bytes\":{encoded_len}}}"
                    ))
                } else {
                    Ok("{\"ok\":true,\"op\":\"draw\",\"drawn\":false,\"frame_bytes\":0}".into())
                }
            }
            "show" => {
                session.commit_staged()?;
                held = false;
                status(&mut session, &op)
            }
            "step" => {
                if held || session.is_staged() {
                    Err("cannot step while held or staged".into())
                } else {
                    let ticks = json_u64(trimmed, "ticks").unwrap_or(1);
                    session.advance(ticks)?;
                    status(&mut session, &op)
                }
            }
            "input" => {
                if held || session.is_staged() {
                    Err("cannot enqueue live input while held or staged".into())
                } else {
                    let action = json_str(trimmed, "action")
                        .ok_or_else(|| "input requires action".to_string())?;
                    let pressed = json_bool(trimmed, "pressed").unwrap_or(true);
                    let player = Player(json_u64(trimmed, "player").unwrap_or(0) as u8);
                    let at = session
                        .next_tick()
                        .ok_or_else(|| "session has no world".to_string())?;
                    let kind = if pressed {
                        InputKind::Pressed(action)
                    } else {
                        InputKind::Released(action)
                    };
                    session.input(InputEvent { at, player, kind })?;
                    Ok("{\"ok\":true,\"op\":\"input\"}".into())
                }
            }
            "forked" => {
                let save = session.take_fork_save()?;
                Ok(format!(
                    "{{\"ok\":true,\"op\":\"forked\",\"save_hex\":\"{}\"}}",
                    encode_hex(&save)
                ))
            }
            "end" => {
                let _ = writeln!(writer, "{{\"ok\":true,\"op\":\"end\"}}");
                let _ = writer.flush();
                Ok("__END__".into())
            }
            other => Err(format!("unknown O14 op: {other}")),
        })();

        match reply {
            Ok(out) if out == "__END__" => return Ok(()),
            Ok(out) => writeln!(writer, "{out}").map_err(|e| e.to_string())?,
            Err(err) => {
                writeln!(writer, "{{\"ok\":false,\"error\":{}}}", json_escape(&err))
                    .map_err(|e| e.to_string())?;
            }
        }
        writer.flush().map_err(|e| e.to_string())?;
    }
}
