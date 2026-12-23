use super::{compile, digest, lower, refused, sha, svg};
use exact_kernel_style::PropId;
use exact_plan::BindingKind;

#[test]
fn incompatible_replacements_keep_the_legacy_plan() {
    // These are the legacy digests for spellings whose semantics remain distinct.
    let legacy = [
        (
            "image \"/icon.png\" -exact-tint-color=\"red\"",
            "ee2070548e29930b90a5c7a7c1cbfab19dee29d269e0e32ec1222fce46860e97",
        ),
        (
            "image \"/icon.png\" accent-color=\"red\"",
            "d454d3e1efa40ea078e647d96a92974aaca8853f52661a90f1b3ecc88fd97509",
        ),
        (
            "image \"/icon.png\" accent-color=\"auto\"",
            "11439c9bc6052a1be7c18739dd6dc3c50660eccade9423969ced62bc8d264d99",
        ),
        (
            "image \"symbol:add\" -exact-tint-color=\"red\"",
            "47e34652950160929736a151270b69ec0ebef655d00da2c4dffccd4fba8217c0",
        ),
        (
            "button \"OK\" -exact-tint-color=\"red\"",
            "8f2de6b42eed1e7b8c4a66cf0b55a78ade82f366153e7cbe82d5c09b50ac1b97",
        ),
        (
            "svg width=32 height=32 -exact-tint-color=\"red\"",
            "06fca17eed0c57d2c2cf53d824abf7fbe99026b7daec18c773a2b268ccb6911c",
        ),
        (
            "button \"OK\" appearance=\"none\" -exact-press-opacity=0.5",
            "709dd3e2c0bf50833a88932176e8f0c6e9d2ae2c92133aec7475e7afedd07ca4",
        ),
        (
            "video \"/clip.mp4\" preventsDisplaySleepDuringVideoPlayback=true",
            "578b6d657ebb893bb0f7309def8776f2749dd091fa36139762f13b1cdbef40d4",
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
            "5ead824ae6bf49195aac3874b89134059b95fb3efb84d7c70539c9eae5179614",
        );
    }
}

#[test]
fn svg_names_keep_their_legacy_rows_elsewhere() {
    let text = [
        (
            "feRadius",
            "7fefe9584b227dd7c23826349a424561d26bd8349c62a2a2d6fb2f2b7e681741",
        ),
        (
            "feOrder",
            "d1904b7953ed5f503e28f01efd4eef50f9dcbe5cdec33c7b8c6be1a486f9415e",
        ),
        (
            "textX",
            "adbb399a8c8a88868709e093a38a8b53d9df3009ede130c8d1907f40a3a8a8fc",
        ),
        (
            "textY",
            "cedc3007f96289c18e99e2da840268c4475cc20ad5489efd165a06eaa5d41a2a",
        ),
        (
            "textDx",
            "111858e12f2337f4c26d3100ce48db5d4518ae5877ac470839fce504ee4e7904",
        ),
        (
            "textDy",
            "4fb181d03ca7bd195968469d1d0f7c24d30b7b2a38b4911bcf93dff8ff8030d2",
        ),
    ];
    let lights = [
        (
            "lightX",
            "8c6ec31356d187b6c3bb59d7a3225f5ebdf039e0ea5effeb35ee4f8ec9dd8fbe",
        ),
        (
            "lightY",
            "12872e4a978faf729f16d820976e31149948b3b7da212292e02d56748e0b6ab2",
        ),
        (
            "lightZ",
            "c519fc1d15fed943e85ae27542cb1d78316e0842317638f45de40bca1b5a55c8",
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
