use super::{compile, digest, lower, refused, sha, svg};
use exact_kernel_style::PropId;
use exact_plan::BindingKind;

#[test]
fn incompatible_replacements_keep_the_legacy_plan() {
    // These are the legacy digests for spellings whose semantics remain distinct.
    let legacy = [
        (
            "image \"/icon.png\" -exact-tint-color=\"red\"",
            "259e27de562252bf16e50ac1f85d9698aa94c7a70b39c93be8bd18bb5853647f",
        ),
        (
            "image \"/icon.png\" accent-color=\"red\"",
            "55e420e687723696637b35709828d4f59484eafb90907cd5257ae81a1aacca21",
        ),
        (
            "image \"/icon.png\" accent-color=\"auto\"",
            "2b9e091c5c50130a1565249f9b0f635736016e6d543f78c2b0e65997952abd6d",
        ),
        (
            "image \"symbol:add\" -exact-tint-color=\"red\"",
            "8f1d5702e7cb3d083abfb05edca076627e860bcb2b21e91f39141e7a338607c1",
        ),
        (
            "button \"OK\" -exact-tint-color=\"red\"",
            "bdaaf99318dfc5e7bfe4e234ba4162778a969e14e9e155915c7a21c0d795d3b5",
        ),
        (
            "svg width=32 height=32 -exact-tint-color=\"red\"",
            "d37088b588588fdd86c81eb556744f21cf179ebce35f37fe11fa89f3b6304636",
        ),
        (
            "button \"OK\" appearance=\"none\" -exact-press-opacity=0.5",
            "f1e92644591049afa24fe78e98ef1c90578c21c8e87692c9dc4fd779a06f7216",
        ),
        (
            "video \"/clip.mp4\" preventsDisplaySleepDuringVideoPlayback=true",
            "da65de8c0ba9cd15ed0da74907ce81889951dd73398c608a4b75318bd9e17674",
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
            "36a5efb8fa8c94d2037cb07b19efc38dc60dbe03eeed31e30067420e21fe1537",
        );
    }
}

#[test]
fn svg_names_keep_their_legacy_rows_elsewhere() {
    let text = [
        (
            "feRadius",
            "f7af0931c46ab09027edb6a2e4f69d54727226b3a0c839bd258e545524fb4e30",
        ),
        (
            "feOrder",
            "dfccc7b4fb2ec51db029aadb033fea9131f02c626f5747b5ffb7fa5e51393c8e",
        ),
        (
            "textX",
            "fb105a901044897b25fcb6b1bb76dff81c12586193a1f156d4f2b3d35f02f485",
        ),
        (
            "textY",
            "a014cb35994566d05f5cad2cd0775975a8ade233ff7c3aab339e290e6193df52",
        ),
        (
            "textDx",
            "12fe3fee82007f28c7474e35863b53c4ca69404e01bb10d7b7284d30343271de",
        ),
        (
            "textDy",
            "94db54ac21d7057d2d757b88e90a3a803895e07afa5cb9fd5a1a526be2e35c93",
        ),
    ];
    let lights = [
        (
            "lightX",
            "8c90b0c67f29264d8ae28e4d07352d71fc4059e71bedd9d559fa2b831f622f02",
        ),
        (
            "lightY",
            "235414fcfe494fa9c1959593837a14b661015e00c685dc63a329e28ac027003a",
        ),
        (
            "lightZ",
            "3905b2da60d2a29b051546499620f647b3fd6efcb5c7d2ca4b1d424d496a7978",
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
