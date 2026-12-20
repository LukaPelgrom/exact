#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

use exact_plan::{Plan, Value};
use exact_windows::{Answer, AudioFile, AudioFiles, Calls, Sources};
use std::{collections::HashMap, path::PathBuf};

#[cfg(test)]
#[path = "../tests/player/app.rs"]
mod tests;

const MAX_TRACKS: usize = 32;
const MAX_BYTES: u64 = 64 << 20;

fn plan() -> Result<Plan, String> {
    Plan::decode(include_bytes!(concat!(env!("OUT_DIR"), "/player.plan")))
        .map_err(|e| format!("Cannot load Player: {e:?}"))
}

struct Playlist {
    files: AudioFiles,
    rows: Vec<(String, String, &'static str)>,
}

impl Playlist {
    fn open(paths: &[PathBuf]) -> Result<Self, String> {
        if !(1..=MAX_TRACKS).contains(&paths.len()) {
            return Err("Choose between 1 and 32 media files.".into());
        }
        let prefix = getrandom::u64().map_err(|e| e.to_string())?;
        let mut remaining = MAX_BYTES;
        let mut rows = Vec::new();
        let mut files = HashMap::new();
        for (i, path) in paths.iter().enumerate() {
            let ext = path.extension().unwrap_or_default();
            let (format, mime) = if ext.eq_ignore_ascii_case("wav") {
                ("WAV", "audio/wav")
            } else if ext.eq_ignore_ascii_case("mp3") {
                ("MP3", "audio/mpeg")
            } else if ext.eq_ignore_ascii_case("mp4") {
                ("MP4", "video/mp4")
            } else {
                return Err("Choose WAV, MP3 or MP4 files.".into());
            };
            let bytes =
                exact_windows::snapshot(path, remaining, "Choose at most 64 MiB of media.")?;
            remaining -= bytes.len() as u64;
            let title = path.file_stem().unwrap_or_default().to_string_lossy();
            let id = format!("{prefix:x}-{i}");
            files.insert(
                id.clone(),
                AudioFile {
                    mime,
                    bytes: bytes.into(),
                },
            );
            rows.push((id, title.into_owned(), format));
        }
        Ok(Self {
            files: files.into(),
            rows,
        })
    }
}

impl Sources for Playlist {
    const NAMES: &'static [&'static str] = &["playlist"];
    const MEDIA_KEYS: bool = true;
    const VIDEO: bool = true;
    const MEDIA_TIME: bool = true;
    const MEDIA_SEEK: bool = true;
    const SYSTEM_PLAYBACK: bool = true;

    fn audio(&self) -> Option<&AudioFiles> {
        Some(&self.files)
    }
}

impl Calls for Playlist {
    fn call(&mut self, _: &str, _: &[Value], answer: Answer) {
        let tracks = self
            .rows
            .iter()
            .map(|(id, title, format)| {
                Value::record(vec![Value::str(id), Value::str(title), Value::str(format)])
            })
            .collect();
        answer.give(Ok(Value::record(vec![Value::list(tracks)])));
    }
}

#[cfg(not(windows))]
fn main() -> Result<(), String> {
    Err("Run Player on Windows.".into())
}

#[cfg(windows)]
fn launch() -> Result<(), String> {
    let mut paths: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    if paths.is_empty() {
        paths = exact_windows::choose(
            "Open your playlist",
            Some(("Media files", "*.wav;*.mp3;*.mp4")),
        )
        .map_err(|e| e.to_string())?;
        if paths.is_empty() {
            return Ok(());
        }
    }
    exact_windows::run_with_calls(plan()?, Playlist::open(&paths)?)
}

#[cfg(windows)]
fn main() -> Result<(), String> {
    use windows::core::{w, HSTRING};
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR};
    launch().inspect_err(|error| unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(error.as_str()),
            w!("Player"),
            MB_ICONERROR,
        );
    })
}
