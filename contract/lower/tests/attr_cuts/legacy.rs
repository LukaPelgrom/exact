use super::{compile, digest, lower, refused, sha, svg};
use exact_kernel_style::PropId;
use exact_plan::BindingKind;

#[test]
fn incompatible_replacements_keep_the_legacy_plan() {
    // These are the legacy digests for spellings whose semantics remain distinct.
    let legacy = [
        (
            "image \"/icon.png\" -exact-tint-color=\"red\"",
            "8eb63937d73e313b887aa27427fbd4ff5cdd402f21995a68712b096a03f7cc37",
        ),
        (
            "image \"/icon.png\" accent-color=\"red\"",
            "bdcb197801cd0d873ee4df5b1bb6aec31abb7b278df5fa4fdc7ab2b6b362e8da",
        ),
        (
            "image \"/icon.png\" accent-color=\"auto\"",
            "b89e9685f4324dad980af0c7de1604452bdc9cd3e4ee0c0364e4f0b3bed27a9a",
        ),
        (
            "image \"symbol:add\" -exact-tint-color=\"red\"",
            "897a33646e2c72f04188a15acb18fc3326e1066f08deb3e25dab35d331c2b923",
        ),
        (
            "button \"OK\" -exact-tint-color=\"red\"",
            "7558b42533e4426ea593e7f902da16bfb4c5f4c0e8f9f86bcb2394c5fbe61064",
        ),
        (
            "svg width=32 height=32 -exact-tint-color=\"red\"",
            "9144d2d32f5529fda601ef595cd7a1e96b07af3fb0fe84100a6f31c6f74130cc",
        ),
        (
            "button \"OK\" appearance=\"none\" -exact-press-opacity=0.5",
            "77eacca6854d405ff73ee7b51acc35fc0a3633e00ab0cf18246cb92a3c0b31d1",
        ),
        (
            "video \"/clip.mp4\" preventsDisplaySleepDuringVideoPlayback=true",
            "550945b12a678d2c039703109b85175b34b357babdbbd6c49e15b9a94d132a4d",
        ),
    ];
    for mapped in [false, true] {
        let outcomes: Vec<_> = legacy
            .iter()
            .filter_map(|(view, expected)| match lower(view, mapped) {
                Ok(plan) if sha(&plan) == *expected => None,
                Ok(plan) => Some(format!("{view}: {} != {expected}", sha(&plan))),
                Err(errors) => Some(format!("{view}: {errors:?}")),
            })
            .collect();
        assert!(outcomes.is_empty(), "{}", outcomes.join("\n"));
        refused(
            "button \"OK\" -exact-press-opacity-to=0.5",
            "`:active`",
            mapped,
        );
    }
}

#[test]
fn grouped_list_requires_list_style_directly() {
    for style in ["inset-grouped", "grouped", "plain"] {
        let view = format!("list listStyle=\"{style}\"");
        for mapped in [false, true] {
            let plan = lower(&view, mapped).unwrap();
            let row = plan
                .nodes
                .iter()
                .flat_map(|node| node.bindings.iter())
                .map(|id| plan.binding(id))
                .find(|row| row.kind == BindingKind::Prop && row.id == PropId::ListStyle as u16)
                .unwrap();
            assert!(row.written, "{view}");
        }
    }
}

#[test]
fn proposed_replacements_select_different_bindings() {
    for (old, new) in [
        (
            "image \"/icon.png\" -exact-tint-color=\"red\"",
            "image \"/icon.png\" accent-color=\"red\"",
        ),
        (
            "image \"symbol:add\" -exact-tint-color=\"red\"",
            "image \"symbol:add\" color=\"red\"",
        ),
        (
            "button \"OK\" -exact-tint-color=\"red\"",
            "button \"OK\" accent-color=\"red\"",
        ),
        (
            "svg width=32 height=32 -exact-tint-color=\"red\"",
            "svg width=32 height=32 color=\"red\"",
        ),
        (
            "button \"OK\" appearance=\"none\" -exact-press-opacity=0.5",
            "button \"OK\" appearance=\"none\"\n      :active\n        opacity=0.5",
        ),
        (
            "video \"/clip.mp4\" preventsDisplaySleepDuringVideoPlayback=true",
            "video \"/clip.mp4\" wakelock=\"screen\"",
        ),
    ] {
        for mapped in [false, true] {
            assert_ne!(digest(old, mapped), digest(new, mapped), "{old}\n{new}");
        }
    }
}

#[test]
fn tint_keeps_motion_and_the_shared_and_disabled_values() {
    let source = r#"keyframes Tint
  from -exact-tint-color="red"
  to -exact-tint-color="blue"

style Ink
  -exact-tint-color="red"

component App
  state muted = true
  view
    image "/icon.png" class=Ink disabled=muted transition="-exact-tint-color 1s" animation="Tint 1s"
      :disabled
        -exact-tint-color="gray"
"#;
    for mapped in [false, true] {
        assert_eq!(
            sha(&compile(source, mapped).unwrap()),
            "5e15d613d33dd8f202b5b7a2c34f0fbfcf6b61aabc97b8b3b6c9dba750a66cd9",
        );
    }
}

#[test]
fn svg_names_keep_their_legacy_rows_elsewhere() {
    let text = [
        (
            "feRadius",
            "e6648f64749f53fa20c94476c882ae1f697451211035e11f859d2328ba5a285d",
        ),
        (
            "feOrder",
            "e55c2fb721403a5d8acbd4b3fccc5a6a73aeab0ae8f0517b3ecb34f20fcfcb0b",
        ),
        (
            "textX",
            "03d9058757638471fcb266d12e762735344fa49bda71530b3315e6b82a07d0ac",
        ),
        (
            "textY",
            "136fea8ce4e951d260684b3e2b9551d7c77595592f3a70db1634e32ca10f4504",
        ),
        (
            "textDx",
            "45e3d198a6c098e8c499aed1ab86fb24ac1fe02f8a5b6774bc4711ea00a5ff47",
        ),
        (
            "textDy",
            "ee9509ae14bce03e2c74d7a2ac897b0a2be70d00555082ce84364df2a64c5402",
        ),
    ];
    let lights = [
        (
            "lightX",
            "784aa19ce329b0af009a6af669a3d0768b7a009b7a7cf64b023e8a9b6edabc6b",
        ),
        (
            "lightY",
            "026f3ded876735703b75838a687edaa8c8eea803df1cbab26d1c3291762c14ae",
        ),
        (
            "lightZ",
            "5b3183fa80744eb57442ecedaddae8316bc139217f752140803dfc6dacf763c8",
        ),
    ];
    for mapped in [false, true] {
        for (old, prior) in text {
            assert_eq!(
                digest(&format!("text \"Words\" {old}=\"2\""), mapped),
                prior,
                "{old}"
            );
        }
        for (old, prior) in lights {
            assert_eq!(digest(&svg("feOffset", old, "2"), mapped), prior, "{old}");
        }
    }
}
