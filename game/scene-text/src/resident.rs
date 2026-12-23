//! A resident checker (LLP 1183.012 V6): byte-counted UTF-8 requests, one JSON
//! answer each, in order. A malformed header is refused; a damaged frame ends the loop.
//! The description is read again only when its bytes change.

use crate::describe::describe;
use crate::{bake, check, rewrite, value_at, Desc, Diagnostic, Pos, Seed, Seeds};
use exact_game_core::data::{encode, Hasher};
use std::fmt::Write as _;
use std::io::{BufRead, Write};

/// A header is `verb description-bytes path-bytes value-bytes [name-bytes text-bytes]*`.
/// `-` denotes no value. Payloads follow without separators, then the end mark `\n.\n`.
struct Request {
    op: String,
    description: String,
    path: String,
    value: Option<String>,
    files: Vec<(String, String)>,
}

fn request(input: &mut impl BufRead, header: &[u8]) -> Result<Request, (&'static str, String)> {
    let bad = || {
        (
            "request",
            "use a verb and byte counts, then the counted UTF-8 bytes and end mark".to_string(),
        )
    };
    let line = std::str::from_utf8(header).map_err(|_| bad())?;
    if !line.ends_with('\n') {
        return Err(bad());
    }
    let words: Vec<_> = line.trim_end_matches('\n').split(' ').collect();
    if words.len() < 4 || words.len() % 2 != 0 {
        return Err(bad());
    }
    let mut counts = Vec::new();
    for (i, word) in words[1..].iter().enumerate() {
        if i == 2 && *word == "-" {
            counts.push(0);
            continue;
        }
        if word.is_empty() || !word.bytes().all(|b| b.is_ascii_digit()) {
            return Err(bad());
        }
        counts.push(word.parse::<usize>().map_err(|_| bad())?);
    }
    let total = counts
        .iter()
        .try_fold(0usize, |n, c| n.checked_add(*c))
        .ok_or_else(bad)?;
    if total > 64 * 1024 * 1024 {
        return Err((
            "request",
            "a request exceeds 64 MiB: split its files".into(),
        ));
    }
    let mut bytes = vec![0; total];
    input.read_exact(&mut bytes).map_err(|_| {
        (
            "frame",
            "the counted payload ended early: send every byte and restart the checker".to_string(),
        )
    })?;
    for expected in b"\n.\n" {
        let mut byte = [0];
        if input.read_exact(&mut byte).is_err() || byte[0] != *expected {
            return Err(("frame", "the frame end mark does not follow its counted bytes: correct the counts and restart the checker".into()));
        }
    }
    let mut texts = Vec::new();
    let mut at = 0;
    for count in counts {
        let text = std::str::from_utf8(&bytes[at..at + count]).map_err(|e| {
            (
                "request",
                format!(
                    "invalid UTF-8 at payload byte {}: encode the text as UTF-8",
                    at + e.valid_up_to()
                ),
            )
        })?;
        texts.push(text.to_string());
        at += count;
    }
    let (files, _) = texts[3..].as_chunks::<2>();
    Ok(Request {
        op: words[0].into(),
        description: texts[0].clone(),
        path: texts[1].clone(),
        value: (words[3] != "-").then(|| texts[2].clone()),
        files: files.iter().map(|p| (p[0].clone(), p[1].clone())).collect(),
    })
}

/// `s` as a JSON string.
pub(crate) fn q(s: impl AsRef<str>) -> String {
    let mut out = String::from("\"");
    for c in s.as_ref().chars() {
        match c {
            '"' | '\\' => (out.push('\\'), out.push(c)).0,
            c if (c as u32) < 0x20 => _ = write!(out, "\\u{:04x}", c as u32),
            c => out.push(c),
        }
    }
    out + "\""
}

pub(crate) fn opt(s: Option<&str>) -> String {
    s.map_or("null".into(), q)
}

/// An answer that refuses, with its code, its sentences and, where the
/// checker refused, its refusals.
pub(crate) fn no(code: &str, message: &str, refused: &[Diagnostic]) -> String {
    let (code, message, refused) = (q(code), q(message), diagnostics(refused));
    format!("{{\"ok\":false,\"refused\":{code},\"message\":{message},\"diagnostics\":{refused}}}")
}

fn diagnostics(ds: &[Diagnostic]) -> String {
    let one = |d: &Diagnostic| {
        let Pos { line, col } = d.pos;
        let [file, id, at, message, text] = [
            &d.file,
            d.fault.id,
            &d.fault.at,
            &d.fault.message,
            &d.to_string(),
        ]
        .map(q);
        format!("{{\"file\":{file},\"line\":{line},\"col\":{col},\"id\":{id},\"at\":{at},\"message\":{message},\"text\":{text}}}")
    };
    format!("[{}]", ds.iter().map(one).collect::<Vec<_>>().join(","))
}

/// Answers each request of `input` on `output` until the input ends.
pub fn resident(input: impl BufRead, output: impl Write) -> u8 {
    resident_with(input, output, Seeds::default())
}

/// [`resident`] with a seeded failure.
#[cfg(debug_assertions)]
#[doc(hidden)]
pub fn resident_seeded(input: impl BufRead, output: impl Write, seed: Seed) -> u8 {
    resident_with(input, output, Seeds(Some(seed)))
}

fn resident_with(mut input: impl BufRead, mut output: impl Write, seeds: Seeds) -> u8 {
    let mut held = None;
    loop {
        let mut header = Vec::new();
        match input.read_until(b'\n', &mut header) {
            Ok(0) => break,
            Err(_) => return 2,
            _ => {}
        }
        let (answer, terminal) = match request(&mut input, &header) {
            Ok(request) => (answer(request, &mut held, seeds), false),
            Err((code, message)) => (no(code, &message, &[]), code == "frame"),
        };
        if writeln!(output, "{answer}")
            .and_then(|()| output.flush())
            .is_err()
        {
            return 2;
        }
        if terminal {
            break;
        }
    }
    0
}

fn answer(request: Request, held: &mut Option<(Vec<u8>, Desc)>, seeds: Seeds) -> String {
    let path = request.description.as_str();
    let files = request.files;
    let supplied = path.strip_prefix("bytes:").map(|hex| {
        if hex.len() % 2 != 0 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(std::io::Error::other(
                "description bytes must be hexadecimal",
            ));
        }
        (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).map_err(std::io::Error::other))
            .collect::<Result<Vec<_>, _>>()
    });
    let bytes = match supplied.unwrap_or_else(|| std::fs::read(path)) {
        Ok(bytes) => bytes,
        Err(e) => return no("description", &format!("{path}: {e}"), &[]),
    };
    if held
        .as_ref()
        .is_none_or(|(b, _)| *b != bytes && !seeds.has(Seed::DescriptionHeld))
    {
        match Desc::read(&bytes) {
            Ok(desc) => *held = Some((bytes, desc)),
            Err(fault) => return no("description", &format!("{path}: {}", fault.message), &[]),
        }
    }
    let desc = &held.as_ref().expect("a description is held").1;
    let digest = format!("\"{:#018x}\"", desc.digest);
    let op = request.op.as_str();
    if op != "check" {
        if let Some(message) = crate::edit::ambiguous_blocks(desc, &files) {
            return no("path-ambiguous", &message, &[]);
        }
    }
    if op == "command" {
        return crate::development::command(
            desc,
            &request.path,
            request.value.as_deref().unwrap_or(""),
        );
    }
    if op == "edit" {
        return edit(
            desc,
            &files,
            &request.path,
            request.value.as_deref().unwrap_or(""),
        );
    }
    if op == "rewrite" || op == "splice" {
        let canonical = match crate::canonical_path(&request.path) {
            Ok(p) => p,
            Err(r) => return no(r.code(), &r.to_string(), &[]),
        };
        let at = canonical.as_str();
        let path = q(at);
        let done = match request.value.as_deref() {
            Some(value) => (if op == "splice" { crate::edit::splice(&files, at, value, Seeds::default()) } else { rewrite(desc, &files, at, value) }).map(|r| {
                let [file, text] = [&files[r.file].0, &r.text].map(q);
                let (was, (a, b)) = (opt(r.was.as_deref()), r.span);
                format!("{{\"ok\":true,\"path\":{path},\"file\":{file},\"text\":{text},\"span\":[{a},{b}],\"was\":{was}}}")
            }),
            None => value_at(&files, at).map(|(f, was)| {
                let (file, was) = (q(&files[f].0), opt(was.as_deref()));
                format!("{{\"ok\":true,\"path\":{path},\"file\":{file},\"was\":{was}}}")
            }),
        };
        return done.unwrap_or_else(|r| no(r.code(), &r.to_string(), &r.refusals));
    }
    let v = check(desc, &files);
    let (ok, refused) = (v.diagnostics.is_empty(), diagnostics(&v.diagnostics));
    match op {
        "inspect" => {
            let values = crate::inspect::values(desc, &files);
            format!("{{\"ok\":{ok},\"description\":{digest},\"values\":{values},\"diagnostics\":{refused}}}")
        }
        "check" => format!("{{\"ok\":{ok},\"description\":{digest},\"diagnostics\":{refused}}}"),
        "bake" if !ok => no("refused", "the texts do not check", &v.diagnostics),
        "bake" => match baked(desc, &v, &files) {
            Ok(fields) => format!("{{\"ok\":true,{fields}}}"),
            Err(why) => no("bake", &why, &[]),
        },
        "describe" => {
            let rows = describe(desc, &files).join(",");
            let commands = crate::development::describe(desc);
            format!("{{\"ok\":{ok},\"description\":{digest},\"rows\":[{rows}],\"commands\":{commands},\"diagnostics\":{refused}}}")
        }
        _ => no(
            "request",
            &format!("`{op}` is no operation: ask `check`, `bake`, `rewrite` or `describe`"),
            &[],
        ),
    }
}

#[derive(Default)]
struct Work {
    #[cfg(debug_assertions)]
    calls: [u32; 3],
}
impl Work {
    fn add(&mut self, at: usize) {
        #[cfg(debug_assertions)]
        {
            self.calls[at] += 1;
        }
        #[cfg(not(debug_assertions))]
        let _ = at;
    }
    fn json(&self) -> String {
        #[cfg(debug_assertions)]
        return format!(
            ",\"work\":{{\"rewrite\":{},\"check\":{},\"bake\":{}}}",
            self.calls[0], self.calls[1], self.calls[2]
        );
        #[cfg(not(debug_assertions))]
        String::new()
    }
}

fn edit(desc: &Desc, files: &[(String, String)], path: &str, value: &str) -> String {
    let path = match crate::canonical_path(path) {
        Ok(p) => p,
        Err(r) => return no(r.code(), &r.to_string(), &[]),
    };
    let mut work = Work::default();
    work.add(0);
    let done = match crate::edit::splice(files, &path, value, Seeds::default()) {
        Ok(r) => r,
        Err(r) => return no(r.code(), &r.to_string(), &r.refusals),
    };
    let mut next = files.to_vec();
    next[done.file].1 = done.text.clone();
    let path = q(path);
    if crate::inspect::same(desc, files, &next) {
        return format!(
            "{{\"ok\":true,\"path\":{path},\"unchanged\":true{}}}",
            work.json()
        );
    }
    work.add(1);
    let checked = check(desc, &next);
    if !checked.diagnostics.is_empty() {
        return no(
            "refused",
            "the rewritten texts do not check",
            &checked.diagnostics,
        );
    }
    work.add(2);
    let fields = match baked(desc, &checked, &next) {
        Ok(fields) => fields,
        Err(e) => return no("bake", &e, &[]),
    };
    format!(
        "{{\"ok\":true,\"path\":{path},\"file\":{},\"text\":{},{fields}{}}}",
        q(&files[done.file].0),
        q(done.text),
        work.json()
    )
}

/// Both edits and saves publish precisely the part this single bake writes.
fn baked(
    desc: &Desc,
    checked: &crate::Verdict,
    files: &[(String, String)],
) -> Result<String, String> {
    let (part, digest) = if checked
        .parts
        .iter()
        .any(|p| p.kind == crate::PartKind::Looks)
        || desc
            .description
            .tools
            .iter()
            .any(|t| t.role == exact_game_core::authoring::Role::LookKey)
    {
        let part = crate::look_part(desc, checked)?;
        (encode(&part), part.digest())
    } else {
        let part = encode(&bake(desc, checked)?);
        let mut h = Hasher::new();
        h.bytes(&part);
        (part, h.finish())
    };
    let hex: String = part.iter().map(|b| format!("{b:02x}")).collect();
    let values = crate::inspect::values(desc, files);
    Ok(format!("\"part\":\"{hex}\",\"digest\":\"{:#018x}\",\"description\":\"{:#018x}\",\"values\":{values}", digest, desc.digest))
}
