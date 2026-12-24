use super::{compile, digest, lower, refused, sha, svg};
use exact_kernel_style::PropId;
use exact_plan::BindingKind;

#[test]
fn incompatible_replacements_keep_the_legacy_plan() {
    // These are the legacy digests for spellings whose semantics remain distinct.
    let legacy = [
        (
            "image \"/icon.png\" -exact-tint-color=\"red\"",
            "580d3d8a267c80d22997981b18af3a721a344e3a17546e08253c84f19a679cfa",
        ),
        (
            "image \"/icon.png\" accent-color=\"red\"",
            "6d48550f224195ea8c01dc88bd38592237a2b87198a3ae565851ccc4966d87c2",
        ),
        (
            "image \"/icon.png\" accent-color=\"auto\"",
            "45706d528f66591a383dba1a8837734cfad0d9be9473a4159cfefeaad3957611",
        ),
        (
            "image \"symbol:add\" -exact-tint-color=\"red\"",
            "df4e78d60f428cb0feaf9af7a5206528b0df400923579bcb8e3d0bf4c73c31e3",
        ),
        (
            "button \"OK\" -exact-tint-color=\"red\"",
            "0ffff20489751b1d2f15a71d0b8ab7ec74e96761d272d5ba17a993231bfca0a3",
        ),
        (
            "svg width=32 height=32 -exact-tint-color=\"red\"",
            "841e90ffc98da7f81bbbf5b748556c3bb9a2e1a410696ad5dc9f4a1b175efdff",
        ),
        (
            "button \"OK\" appearance=\"none\" -exact-press-opacity=0.5",
            "efbcd8d567737c260f01653e23c94dec16d57e421dca524b63d44641712fc33a",
        ),
        (
            "video \"/clip.mp4\" preventsDisplaySleepDuringVideoPlayback=true",
            "25c7a5adc22bf666f7447a15b6f5d0577e2901962a4c0daae8b091bf9c6d928a",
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
            "1d9674cc013e639c3157d62e57bdd9173646b72269bd2374f2e8b59edcaab5cb",
        );
    }
}

#[test]
fn svg_names_keep_their_legacy_rows_elsewhere() {
    let text = [
        (
            "feRadius",
            "1d69da6dccaaec77841a319c5a2c88e0ed01ee6d3170d4a1ecdaed8e71ba1620",
        ),
        (
            "feOrder",
            "4986ed76e5a300495543e3e9ca8e1e167e731ee60fa32039603cfc2547fcca2a",
        ),
        (
            "textX",
            "3802ca2f30c42c4e5a81d16bb4716ac95d27735bc81e9491cb0b7233f42c5a0d",
        ),
        (
            "textY",
            "68d54509dfb4bf7ff60572ca25579fd95a5dc8b2ebd69a0890a0b13438b857cd",
        ),
        (
            "textDx",
            "48c51c4e42405cf5b25b71f0a6ef6bb1b360656425666a360f02b9dd5b5e09a6",
        ),
        (
            "textDy",
            "799bd9b28c51e29ada90db4cddfb3a3c3076cea7d31cd37c6193a2081ee73984",
        ),
    ];
    let lights = [
        (
            "lightX",
            "b786a00fab4a9bd2fa82e6fb73a30f74037dcef69ea0ba558ce57d32df8ab815",
        ),
        (
            "lightY",
            "94fb7dbbf4784f627021bc44c64e017596912656582700b0c3a85353b38aef91",
        ),
        (
            "lightZ",
            "cd471b364eb23d80dddb500a94c05b6bdbadce655b353ac4a75964e2d32868c5",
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
