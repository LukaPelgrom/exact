use super::captured_inputs::CapturedInputs;
use super::SwiftFiles;
use exact_core_plan::open_url_required as uses_open_url;
use exact_plan::Plan;
use std::path::PathBuf;

pub(super) fn uses_share(plan: &Plan) -> bool {
    exact_core_plan::any_command(plan, |name, _| name == "share")
}

type Refusal = (&'static str, &'static str);

/// The build, iOS check and resident preflight share the limits of each session.
pub(crate) fn command_refusal(plan: &Plan, canvas: bool, origin: bool) -> Option<Refusal> {
    select(plan, canvas, origin, false).err()
}

pub(super) fn select(
    plan: &Plan,
    canvas: bool,
    origin: bool,
    reloadable: bool,
) -> Result<Commands, Refusal> {
    let limited = canvas || origin;
    let captured = reloadable && !limited;
    let [mut select_text, mut replace_text, mut range] = [captured; 3];
    let mut directed = false;
    let unsupported_reply = exact_core_plan::any_command(plan, |name, n| {
        select_text |= name == "selectText";
        replace_text |= name == "setRangeText";
        range |= name == "setSelectionRange" && n == 3;
        directed |= name == "setSelectionRange" && n == 4;
        name == "openURL" && n == 2
    });
    reject_if!(unsupported_reply => (
        "command.openURL.reply",
        "UIKit cannot report whether openURL(url, id) opened; call openURL(url)",
    ));
    reject_if!(directed => (
        "command.setSelectionRange.direction",
        "UIKit cannot set the selection direction. Call setSelectionRange(id, start, end).",
    ));
    let share = captured || uses_share(plan);
    let open_url = captured || uses_open_url(plan);
    let field = reloadable || crate::selection::native(plan, "Field");
    let field_drain = field && (reloadable || exact_core_link::plan_uses_field_commands(plan));
    reject_if!(limited && crate::selection::scroll_drag_start(plan) => (
        "handlers.event.scrolldragstart",
        "scrolldragstart requires the captured UIKit session",
    ));
    macro_rules! captured_only {
        ($name:literal) => {
            (
                concat!("command.", $name),
                concat!($name, " requires the captured UIKit session"),
            )
        };
    }
    for (used, refusal) in [
        (select_text, captured_only!("selectText")),
        (replace_text, captured_only!("setRangeText")),
        (range, captured_only!("setSelectionRange")),
    ] {
        reject_if!(used && limited => refusal);
        reject_if!(used && !field_drain => (
            refusal.0,
            "Add an input or textarea so UIKit can deliver editor commands to a field.",
        ));
    }
    reject_if!(limited && share && (canvas || plan.account_call().is_none()) =>
        captured_only!("share"));
    reject_if!(limited && open_url => captured_only!("openURL"));
    let mut editor_sources = Vec::new();
    if replace_text {
        editor_sources.push("apple/selection/TextReplacement.swift");
        editor_sources.push("apple/swift/ReplaceText.swift");
    }
    editor_sources.extend(select_text.then_some("apple/swift/SelectEditorText.swift"));
    editor_sources.extend(range.then_some("apple/swift/FieldRangeUIKit.swift"));
    Ok(Commands {
        field,
        field_drain,
        modal_blur: !limited && field_drain && (reloadable || modal_blur(plan)),
        editor_sources,
        share,
        open_url,
        ..Default::default()
    })
}

// An action prop can run another body in the same turn. Keep the handler
// when either command may cross that call. Core pairs the executed commands.
fn modal_blur(plan: &Plan) -> bool {
    use exact_plan::{bytecode::instructions_of, Opcode, StrId};
    let (mut prop, mut blur, mut modal) = (false, false, false);
    for action in plan.actions.iter() {
        let mut local_blur = false;
        for step in instructions_of(plan.code_at(action.body)).flatten() {
            match step.op {
                Opcode::CallActionProp => prop = true,
                Opcode::Command => match plan.str(StrId(step.args[0] as u32)) {
                    "blur" if step.args[1] == 0 => local_blur = true,
                    "showModal" if local_blur => return true,
                    "showModal" => modal = true,
                    _ => {}
                },
                _ => {}
            }
        }
        blur |= local_blur;
    }
    prop && blur && modal
}

pub(super) fn emit_drain(
    inputs: Option<CapturedInputs>,
    companion: bool,
    sources: &mut Vec<PathBuf>,
    header: &mut String,
    swift: &mut String,
) {
    // Command-only turns share the base session. Receipts belong to the publisher.
    let base = inputs.map_or("exact_session_", CapturedInputs::prefix);
    let publisher = inputs.map_or(base, |_| CapturedInputs::publisher(companion));
    emit_with_prefix(base, publisher, sources, header, swift);
}

fn emit_with_prefix(
    base: &str,
    publisher: &str,
    sources: &mut Vec<PathBuf>,
    header: &mut String,
    swift: &mut String,
) {
    sources.push(crate::root().join("apple/swift/FieldCommands.swift"));
    *header += &format!(
                "uint32_t {base}take_host_commands(void *, void *, void (*)(void *, uint32_t, uint32_t));\n\
                 uint32_t {publisher}acknowledge_host_commands(void *, const ExactSceneAcknowledgement *, void *, void (*)(void *, uint32_t, uint32_t));\n"
            );
    *swift += &format!(
        "let takeFieldCommands = {base}take_host_commands\n\
                 let acknowledgeFieldCommands = {publisher}acknowledge_host_commands\n"
    );
}

#[derive(Default)]
pub(super) struct Commands {
    pub origin: Option<&'static str>,
    pub companion: bool,
    pub field_drain: bool,
    pub modal_blur: bool,
    pub field: bool,
    pub editor_sources: Vec<&'static str>,
    pub share: bool,
    pub reveal: bool,
    pub scheme: bool,
    pub open_url: bool,
}

impl Commands {
    pub fn link_modal_blur(&self, dialogs: bool, sources: &mut Vec<PathBuf>) -> bool {
        let selected = dialogs && self.modal_blur;
        sources.swift(selected, "swift/ModalBlur");
        selected
    }
}

pub(super) fn emit(
    inputs: Option<CapturedInputs>,
    commands: Commands,
    sources: &mut Vec<PathBuf>,
    header: &mut String,
    swift: &mut String,
) {
    for path in commands.editor_sources {
        sources.push(crate::root().join(path));
    }
    if let Some(prefix) = commands
        .origin
        .filter(|_| commands.share || commands.reveal)
    {
        emit_with_prefix(prefix, prefix, sources, header, swift);
    } else if !commands.field_drain
        && (commands.share || commands.reveal || commands.scheme || commands.open_url)
    {
        emit_drain(inputs, commands.companion, sources, header, swift);
    }
    if commands.scheme {
        swift.push_str(
            r#"extension SessionView {
  func applyWindowScheme(_ argument: UInt32) {
    if let style = UIUserInterfaceStyle(rawValue: Int(argument)),
      let window, window.overrideUserInterfaceStyle != style
    {
      window.overrideUserInterfaceStyle = style
    }
  }
}
"#,
        );
    }
    sources.swift(commands.open_url, "swift/OpenURL");
    if commands.share {
        sources.push(crate::root().join("apple/swift/ShareRequest.swift"));
        sources.push(crate::root().join("apple/swift/Share.swift"));
    }
    sources.swift(commands.reveal, "swift/Reveal");
}

#[cfg(test)]
#[path = "open_url_tests.rs"]
mod open_url_tests;

#[cfg(test)]
#[path = "command_tests.rs"]
mod command_tests;
