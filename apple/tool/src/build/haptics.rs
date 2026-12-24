//! Compile an app's Apple cue bindings and stage just the referenced bundle resources.

use exact_apple_stamp::fs_confined;
use serde_json::Value;
use std::{collections::BTreeMap, fs, path::Path};

#[derive(Debug, Default)]
pub(crate) struct Patterns {
    cues: BTreeMap<String, String>,
    files: BTreeMap<String, Vec<u8>>,
    audio: bool,
}

pub(super) fn action_prefix(
    origin: Option<&super::origin::Origin>,
    inputs: Option<super::CapturedInputs>,
    worker: bool,
) -> &'static str {
    return_if!(worker => "exact_worker_");
    origin
        .map(super::origin::Origin::view_prefix)
        .or_else(|| inputs.map(super::CapturedInputs::prefix))
        .unwrap_or("exact_session_")
}

impl Patterns {
    pub(crate) fn for_plan(
        app: &Path,
        manifest: &Value,
        plan: &exact_plan::Plan,
    ) -> Result<Self, String> {
        let patterns = Self::read(app, manifest)?;
        reject_if!(!patterns.cues.is_empty()
            && !exact_core_plan::any_command(plan, |name, _| name == "haptic")
            && !crate::selection::press_haptics(plan)
            && !super::swift_hooks::needs_gesture_bridge(plan)
            && super::publication::worlds(manifest)?.is_empty() =>
            "apple.haptics needs a haptic action, press cue, gesture or game world to play its cues".into());
        Ok(patterns)
    }

    fn read(app: &Path, manifest: &Value) -> Result<Self, String> {
        let mut patterns = Self::default();
        let_or_return!(Some(bindings) = manifest.pointer("/apple/haptics") => Ok(patterns));
        for (kind, path) in bindings
            .as_object()
            .ok_or("apple.haptics must map cues to AHAP paths")?
        {
            reject_if!(!exact_plan::HAPTIC_KINDS.contains(&kind.as_str()) =>
                "apple.haptics.{kind}: choose a cue from {}",
                exact_plan::HAPTIC_KINDS.join(", "));
            let file = path
                .as_str()
                .filter(|p| p.ends_with(".ahap"))
                .ok_or_else(|| format!("apple.haptics.{kind}: use a .ahap file under haptics/"))?;
            let cue = if kind == "impact" {
                "impact-medium"
            } else {
                kind
            };
            reject_if!(patterns.cues.insert(cue.into(), file.into()).is_some() =>
                "apple.haptics: impact and impact-medium name the same cue; bind it once");
            let bytes = resource(app, file).map_err(|e| format!("apple.haptics.{kind}: {e}"))?;
            let validated = super::ahap::validate(&bytes)
                .map_err(|e| format!("apple.haptics.{kind} ({file}): {e}"))?;
            patterns.audio |= validated.audio;
            for audio in validated.waveforms {
                let data = resource(app, &audio)
                    .map_err(|e| format!("apple.haptics.{kind} ({file}) EventWaveformPath: {e}"))?;
                patterns.files.insert(audio, data);
            }
            patterns.files.insert(file.into(), bytes);
        }
        Ok(patterns)
    }

    pub(super) fn stage(&self, bundle: &Path) -> Result<(), String> {
        let dir = bundle.join("haptics");
        if dir.exists() {
            fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
        }
        for (name, bytes) in &self.files {
            fs_confined::write_file_mode(&bundle.join(name), bytes, false)
                .map_err(|e| format!("cannot stage {name}: {e}"))?;
        }
        Ok(())
    }
}

// Both paths are bundle-relative. A symlink at any depth could import undeclared files.
fn resource(app: &Path, name: &str) -> Result<Vec<u8>, String> {
    reject_if!(!name.starts_with("haptics/")
        || name.ends_with('/')
        || name.ends_with("/.")
        || name.contains(['\\', ':'])
        || name.chars().any(char::is_control) =>
        format!("use a relative path under haptics/ for {name:?}"));
    fs_confined::join_confined(app, Path::new(name))
        .and_then(|file| fs_confined::read_no_follow(&file))
        .map_err(|e| format!("check {name:?} under haptics/: {e}"))
}

pub(super) fn link_press(
    plan: &exact_plan::Plan,
    universal: bool,
    swift: &mut String,
    sources: &mut Vec<std::path::PathBuf>,
) -> bool {
    if universal || crate::selection::press_haptics(plan) {
        sources.push(crate::root().join("apple/haptics/PressFeedback.swift"));
        swift.push_str("@MainActor func bindPressFeedback(_ host: SessionView, _ id: UInt32) { host.syncPressFeedback(id) }\n");
        true
    } else {
        swift.push_str("@MainActor @inline(__always) func bindPressFeedback(_ host: SessionView, _ id: UInt32) {}\n");
        false
    }
}

impl Patterns {
    pub(super) fn link(
        &self,
        actions: Option<&str>,
        native_cues: bool,
        header: &mut String,
        swift: &mut String,
        sources: &mut Vec<std::path::PathBuf>,
    ) {
        use std::fmt::Write;
        return_if!(actions.is_none() && !native_cues);
        let dir = crate::root().join("apple/haptics");
        sources.push(dir.join("HapticFeedback.swift"));
        if let Some(prefix) = actions {
            sources.push(dir.join("HapticCommands.swift"));
            writeln!(
                header,
                "void {prefix}take_haptics(void *, void *, void (*)(void *, uint8_t));"
            )
            .unwrap();
            writeln!(swift, "let takeHapticCommands = {prefix}take_haptics").unwrap();
        }
        swift.push_str("enum HapticCue: UInt8 {\n");
        for kind in exact_plan::HAPTIC_KINDS {
            swift.push_str("  case ");
            write_swift_name(swift, kind);
            swift.push('\n');
        }
        swift.push_str("}\n@MainActor struct LinkedHapticPatterns {\n");
        if self.cues.is_empty() {
            swift.push_str("  var isSupported: Bool { false }\n  func stop() {}\n  func play(_ cue: HapticCue, fallback: () -> Void) { fallback() }\n}\n");
            return;
        }
        sources.push(dir.join("PatternPlayback.swift"));
        writeln!(
            swift,
            "  private let player = PatternPlayback(includesAudio: {})",
            self.audio
        )
        .unwrap();
        swift.push_str(
            r#"  var isSupported: Bool { player.isSupported }
  func stop() { player.stop() }
  func play(_ cue: HapticCue, fallback: @escaping @MainActor () -> Void) {
    switch cue {
"#,
        );
        for (kind, file) in &self.cues {
            swift.push_str("    case .");
            if kind == "impact-medium" {
                swift.push_str("impact, .impactMedium");
            } else {
                write_swift_name(swift, kind);
            }
            writeln!(swift, ": player.play({file:?}, fallback: fallback)").unwrap();
        }
        if self.cues.len() + 1 < exact_plan::HAPTIC_KINDS.len() {
            swift.push_str("    default: player.play(nil, fallback: fallback)\n");
        }
        swift.push_str("    }\n  }\n}\n");
    }
}

fn write_swift_name(out: &mut String, kind: &str) {
    let mut parts = kind.split('-');
    if let Some(first) = parts.next() {
        out.push_str(first);
    }
    for part in parts {
        if let Some(&head) = part.as_bytes().first() {
            out.push(head.to_ascii_uppercase() as char);
            out.push_str(&part[1..]);
        }
    }
}

#[cfg(test)]
#[path = "haptics_tests.rs"]
mod tests;
