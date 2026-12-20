use super::{compile, digest, lower, refused, sha, svg};
use exact_kernel_style::PropId;
use exact_plan::BindingKind;

#[test]
fn incompatible_replacements_keep_the_legacy_plan() {
    // These are the legacy digests for spellings whose semantics remain distinct.
    let legacy = [
        (
            "image \"/icon.png\" -exact-tint-color=\"red\"",
            "2188b5806e87d0610052cf548f7e8b4f8e15f55e716b17f043c98ade9e4af384",
        ),
        (
            "image \"/icon.png\" accent-color=\"red\"",
            "f545c7aef5f6c839fd94ae40a06bc55c0f7024984896793b290228242c36898c",
        ),
        (
            "image \"/icon.png\" accent-color=\"auto\"",
            "40739053b8a845935615cea834025472152309c9e4034c1da93272a3a95284c0",
        ),
        (
            "image \"symbol:add\" -exact-tint-color=\"red\"",
            "fcf49211d8a3f63744edb617442a36099a20d8917f7696f4f18acadac6ad1a53",
        ),
        (
            "button \"OK\" -exact-tint-color=\"red\"",
            "c1046fcfe8ade33a8e0a9e64b08b3de2ec512277e4ad79136522b25f07b22769",
        ),
        (
            "svg width=32 height=32 -exact-tint-color=\"red\"",
            "a32d0bbccc3653d046056224bb039b73e5ffd352e0e5e52ef071378c5842f446",
        ),
        (
            "button \"OK\" appearance=\"none\" -exact-press-opacity=0.5",
            "ba659f875dc50c92e16ca2e19607af00ffae8b7a55e59b21311518ff725e81e6",
        ),
        (
            "video \"/clip.mp4\" preventsDisplaySleepDuringVideoPlayback=true",
            "627bbeb19c6ace367fa6d4b0ab6f0d7759f5f40d22c612209fd347d9a02e4db0",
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
            "3a10f7531f5c04463e8676d62d8cbcd59c22535bd5390a41e1875a17553c0162",
        );
    }
}

#[test]
fn svg_names_keep_their_legacy_rows_elsewhere() {
    let text = [
        (
            "feRadius",
            "d004b6a42d083ba353e7432e9809191e0378937074db60f75a6cbb49c7b858d7",
        ),
        (
            "feOrder",
            "18efc4336f2553eee127357b51f6482019b8bb87f7728542779835ea3da37037",
        ),
        (
            "textX",
            "38946acc1eb726f4614d80dfa806eae6725826f9af8292dc7a5eaee683a0cf81",
        ),
        (
            "textY",
            "8ffb7c657bf4c66c5c546608a6a57ed759132f7c67ec68d0d4c7d9396b6a16dd",
        ),
        (
            "textDx",
            "122166a9cffefb1e686562b2397a0af59e3256586efc439701773f44f67190e7",
        ),
        (
            "textDy",
            "244bcb8639fdb2ff4f31fb54a175638ebd5bcb4597321685069ca23d66099979",
        ),
    ];
    let lights = [
        (
            "lightX",
            "1b06e9fbf8edaee46d62760a7025a85f93c917fc369146fca584237a0c0e0474",
        ),
        (
            "lightY",
            "20d30a17687583e825766b2def9be49e7f6c412fff5845b7d8719193c110498d",
        ),
        (
            "lightZ",
            "995ffc178a7264df819373fba0bd9be358972902f73d2061b16d7d635a5e8b10",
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
