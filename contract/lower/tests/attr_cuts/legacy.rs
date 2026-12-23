use super::{compile, digest, lower, refused, sha, svg};
use exact_kernel_style::PropId;
use exact_plan::BindingKind;

#[test]
fn incompatible_replacements_keep_the_legacy_plan() {
    // These are the legacy digests for spellings whose semantics remain distinct.
    let legacy = [
        (
            "image \"/icon.png\" -exact-tint-color=\"red\"",
            "bb3ceab4cea96df4b0d70ea6c56460c7445219567f2d4f7d58eab1c9f148905d",
        ),
        (
            "image \"/icon.png\" accent-color=\"red\"",
            "c3ec34684b4b74ed64700e93c049fbf8ac8110c6cd51dd91fe696f10324e3ee0",
        ),
        (
            "image \"/icon.png\" accent-color=\"auto\"",
            "5a2875dab2a600da2805454921a6c084d812ad12e7ac8fd7eb126e0b633dfd13",
        ),
        (
            "image \"symbol:add\" -exact-tint-color=\"red\"",
            "042cdb086b8689a7e7c3f2c516fbb088fdeed4670752e6fb53e84ca07af22cd8",
        ),
        (
            "button \"OK\" -exact-tint-color=\"red\"",
            "f1e23d149dc440d89448ecd3892d58c82cdd81efe594a04e8cf38aa517177ab5",
        ),
        (
            "svg width=32 height=32 -exact-tint-color=\"red\"",
            "220127ee251cd0e1f25490cde56627ba497905c079365a3a784b90cc4b651308",
        ),
        (
            "button \"OK\" appearance=\"none\" -exact-press-opacity=0.5",
            "b8c3e7b2163036f7a280fea6bd824152ec656f565ee538dce4680bdea6031c02",
        ),
        (
            "video \"/clip.mp4\" preventsDisplaySleepDuringVideoPlayback=true",
            "5946e1f27ef22f0e8a3d0e4fe03065a566ec6e1fa673e498b3926043bb41b75e",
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
            "58e9ea557f869131ea626440452e6e803d003f89f8cf95b00cdd5823b3882890",
        );
    }
}

#[test]
fn svg_names_keep_their_legacy_rows_elsewhere() {
    let text = [
        (
            "feRadius",
            "3babedeb9b0c2e69b649a269b9bf87cf90660cdead5e03cc890bec725d42022f",
        ),
        (
            "feOrder",
            "af9eb21245973d331d87c4794f37e50214105d862fc3cc8e67cea46b81faaaae",
        ),
        (
            "textX",
            "07148f4e4440be7d55a52fa789d0b227e1b559313a097ea6828372beae66edee",
        ),
        (
            "textY",
            "2ab615c6c77f9ff3d02d61f3ca3cced4972e461d02b2e2323f3af840363b26a7",
        ),
        (
            "textDx",
            "46da3bdd519650c5440494ee0b820c470f5089d84789260b0173810fcf939e36",
        ),
        (
            "textDy",
            "2007add99178fd3dbbe7e68d5c157428b23fddd26200535f271c403010212a75",
        ),
    ];
    let lights = [
        (
            "lightX",
            "6b1788958dc4b99857c3c2150cab17ed3894021475e19afae40918de3b8b5555",
        ),
        (
            "lightY",
            "92b75631c2445dc32f7f9b2adae7341c432b0f6aebc78c11da9906fe43035e26",
        ),
        (
            "lightZ",
            "bcfcc343584b838f70304045c051d50f9bd9939b3ffda509d079a53a8df2c77d",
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
