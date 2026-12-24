//! Pay-for-use HTML `<video>` / `<audio>` playback and gallery/route transition support.
//! Emits zero bytes on plans with no `NodeType::Video` nodes (`P9`, `P12`).
use crate::events::Template;
use crate::{
    expr::{lower, Scope},
    plan::Plan,
    projection::props,
};
use exact_kernel_style::{NodeType, PropId};
use exact_plan::{BindingKind, EventKind, NodesRow};

#[derive(Clone, Default)]
pub(crate) struct Media {
    pub(crate) enabled: bool,
    picture_events: bool,
}

impl Media {
    pub(crate) fn init(plan: &mut Plan, census: &mut crate::census::Census) {
        let mut media = Self::default();
        for (site, node) in plan.view_nodes() {
            media.enabled |= node.node_type == NodeType::Video as u8;
            for event in plan.events(&node) {
                if matches!(
                    event,
                    EventKind::Enterpictureinpicture
                        | EventKind::Leavepictureinpicture
                        | EventKind::Pictureinpictureerror
                ) {
                    if !url_video(plan, site, &node) {
                        census.refuse(
                            format!("node:{site}"),
                            format!("Use {} on a video with a URL source.", event.name()),
                        );
                    }
                    media.picture_events = true;
                }
            }
        }
        census.media = media.clone();
        plan.facts.media = media;
    }

    pub(crate) fn enabled(&self) -> bool {
        self.enabled
    }
}

pub(crate) fn url_video(plan: &Plan, site: usize, node: &NodesRow) -> bool {
    node.node_type == NodeType::Video as u8
        && props::has_prop(plan, site, PropId::Src)
        && props::direct(plan, site, PropId::SemanticTag) != Some("audio")
}

pub(crate) fn picture_target(
    plan: &Plan,
    from: Option<usize>,
    argument: &str,
) -> Result<(), String> {
    let literal = serde_json::from_str::<String>(argument).ok();
    if let Some(id) = &literal {
        crate::focus::validate(plan, from, id, "requestPictureInPicture")?;
    }
    if plan.view_nodes().any(|(site, node)| {
        url_video(plan, site, &node)
            && props::has_prop(plan, site, PropId::Id)
            && literal.as_ref().is_none_or(|id| {
                props::literal(plan, site, PropId::Id).is_none_or(|target| &target == id)
            })
    }) {
        Ok(())
    } else {
        Err("requestPictureInPicture needs a URL video. Pass the id of a video with a src.".into())
    }
}

/// Emit the `,media:{...}` live row field for a `NodeType::Video` (`<video>` / `<audio>`) node
/// so `mediaSync(node, row.media)` synchronizes controlled playback props and route/gallery
/// visibility state on every mount and commit.
pub(crate) fn row_field(plan: &Plan, node: &NodesRow, scope: &Scope) -> Result<String, String> {
    if !plan.facts.media.enabled() || node.node_type != NodeType::Video as u8 {
        return Ok(String::new());
    }
    let mut entries = Vec::new();
    for b in crate::plan::bindings(plan, node) {
        if b.kind != BindingKind::Prop {
            continue;
        }
        let Some(prop) = PropId::from_wire(b.id) else {
            continue;
        };
        let key = match prop {
            PropId::Src => "src",
            PropId::Muted => "muted",
            PropId::Paused => "paused",
            PropId::Volume => "volume",
            PropId::PlaybackRate => "playbackRate",
            PropId::CurrentTime => "currentTime",
            PropId::PreservesPitch => "preservesPitch",
            PropId::PlaybackVisibilityThreshold => "playbackVisibilityThreshold",
            PropId::Disablepictureinpicture => "disablepictureinpicture",
            PropId::AllowsPictureInPicturePlayback => "allowsPictureInPicturePlayback",
            _ => continue,
        };
        let value = lower(plan, b.expr, scope)?;
        let expr = if prop == PropId::Src {
            props::Printer::Media.live_text(plan, &value, crate::projection::nodes::HTML)?
        } else {
            value
        };
        entries.push(format!("{key}:{expr}"));
    }
    Ok(format!(",media:{{{}}}", entries.join(",")))
}

/// Inline media controller runtime emitted only when `plan.facts.media.enabled()`.
pub(crate) fn runtime(plan: &Plan) -> String {
    if !plan.facts.media.enabled() {
        return String::new();
    }
    let commands = crate::commands::selected(plan).picture;
    let picture = commands || plan.facts.media.picture_events;
    let source = crate::routes::select_template(include_str!("media.js"), "picture", picture);
    crate::events::compact_script(&crate::routes::select_template(
        &source,
        "picture-command",
        commands,
    ))
}

/// Wire `pagehide` teardown into the transactional runtime when media is active.
pub(crate) fn wire(plan: &Plan, mut runtime: String) -> Result<String, String> {
    if !plan.facts.media.enabled() {
        return Ok(runtime);
    }
    runtime.after(
        "addEventListener('pagehide',event=>{if(event.persisted)return;hidden=true;",
        "mediaDestroyAll();",
    )?;
    Ok(runtime)
}

/// Combine optional `mediaSyncAll()` with `routeSplitCommit()` and `documentHead()` after-patch hooks.
pub(crate) fn after_patch(head_nonempty: bool, split: bool, media: bool) -> &'static str {
    match (split, head_nonempty, media) {
        (true, false, false) => "if(parent===r)routeSplitCommit();",
        (true, true, false) => "if(parent===r){routeSplitCommit();documentHead();}",
        (true, false, true) => "if(parent===r){routeSplitCommit();mediaSyncAll();}",
        (true, true, true) => "if(parent===r){routeSplitCommit();mediaSyncAll();documentHead();}",
        (false, false, true) => "if(parent===r)mediaSyncAll();",
        (false, true, true) => "if(parent===r){mediaSyncAll();documentHead();}",
        (false, _, false) => "",
    }
}

fn push_surface_hooks(plan: &Plan, site: &mut String) {
    site.push_if(
        plan.facts.worlds.has_live_scale(),
        "if(row.worldScale!==undefined)gameScale(node,row.worldScale);",
    );
    site.push_if(
        plan.facts.worlds.enabled(),
        "if(row.world)worldMount(node,row.world);",
    );
    site.push_if(
        plan.facts.media.enabled(),
        "if(row.media)mediaSync(node,row.media);",
    );
}

/// Append adoption hooks for worlds, media, and app-owned native views.
pub(crate) fn push_adopt_hooks(plan: &Plan, adopt_site: &mut String) {
    push_surface_hooks(plan, adopt_site);
    adopt_site.push_if(
        plan.facts.modules.has_views(),
        "if(row.nativeView)$modMountView(node,row.nativeView);",
    );
}

/// Append per-row mount/update hooks for worlds, media, and app-owned native views.
pub(crate) fn push_row_hooks(plan: &Plan, row_hooks: &mut crate::control_emission::RowHooks) {
    push_surface_hooks(plan, &mut row_hooks.record);
    row_hooks.native_views = plan.facts.modules.has_views();
}

/// Collect surface retirement calls (`worldUnmount`, `mediaUnmount`, `$modUnmountView`) for removed rows.
pub(crate) fn retire_surface_hooks(plan: &Plan) -> String {
    let mut out = String::new();
    out.push_if(plan.facts.worlds.enabled(), "worldUnmount(node);");
    out.push_if(plan.facts.media.enabled(), "mediaUnmount(node);");
    out.push_if(plan.facts.modules.has_views(), "$modUnmountView(node);");
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn hello_emits_zero_media_runtime() {
        let html = crate::tests::app_index("hello");
        assert!(!html.contains("mediaSync"));
        assert!(!html.contains("mediaDestroyAll"));
    }

    #[test]
    fn video_hashes_local_assets_and_wires_controlled_playback_runtime() {
        let temp = tempfile::tempdir().unwrap();
        let app = temp.path().join("app");
        std::fs::create_dir_all(app.join("assets")).unwrap();
        std::fs::write(
            app.join("app.json"),
            r#"{"name":"Clip","app":{"id":"dev.exact.clip","name":"Clip"}}"#,
        )
        .unwrap();
        std::fs::write(app.join("assets/clip.mp4"), b"fake-mp4-bytes").unwrap();
        std::fs::write(
            app.join("assets/poster.svg"),
            b"<svg xmlns='http://www.w3.org/2000/svg' width='10' height='10'></svg>",
        )
        .unwrap();
        std::fs::write(
            app.join("app.contract"),
            r#"component App
  state paused = true
  state current = 0
  action toggle
    paused = !paused
  action onTime(t: number)
    current = t
  view
    column
      video src="assets/clip.mp4" poster="assets/poster.svg" muted=true playsinline=true loop=true paused=paused timeupdate=onTime testId="player" width=320 height=180
      button press=toggle testId="toggle"
        text (paused ? "Play" : "Pause")
"#,
        )
        .unwrap();
        let out = temp.path().join("site");
        let html = crate::tests::publish(&app, &out);
        assert!(html.contains("<video"), "{html}");
        assert!(!html.contains("requestPictureInPicture"));
        assert!(!html.contains("pictureInPictureElement"));
        assert!(html.contains("mediaSync("), "{html}");
        assert!(html.contains("mediaDestroyAll()"), "{html}");
        assert!(html.contains("mediaUnmount("), "{html}");
        assert!(html.contains("mediaSyncAll()"), "{html}");
        // Local video and poster assets are content-hashed and copied into out/assets/.
        let assets: Vec<_> = std::fs::read_dir(out.join("assets"))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            assets
                .iter()
                .any(|f| f.starts_with("clip.") && f.ends_with(".mp4")),
            "{assets:?}"
        );
        assert!(
            assets
                .iter()
                .any(|f| f.starts_with("poster.") && f.ends_with(".svg")),
            "{assets:?}"
        );
    }

    #[test]
    fn media_refuses_javascript_and_data_src_urls() {
        for bad in [
            "javascript:alert(1)",
            "data:video/mp4;base64,AAAA",
            "//evil.example/a.mp4",
        ] {
            assert!(
                crate::projection::props::media_url(bad).is_err(),
                "expected refusal for {bad}"
            );
        }
        assert!(crate::projection::props::media_url("https://example.com/a.mp4").is_ok());
        assert!(crate::projection::props::media_url("assets/a.mp4").is_ok());
    }

    #[test]
    #[ignore = "invoked by web/tests/media-native-views-browser.test.mjs"]
    fn export_site_for_browser_test() {
        let app = std::path::PathBuf::from(std::env::var("EXACT_BROWSER_APP").unwrap());
        let out = std::path::PathBuf::from(std::env::var("EXACT_BROWSER_OUT").unwrap());
        crate::tests::publish(&app, &out);
        if std::env::var("EXACT_BROWSER_EMBED").as_deref() == Ok("true") {
            let build = crate::tests::options(&app, &out.join("embed"));
            let result = crate::build_embed(&build, &Default::default());
            assert_eq!(result.exit_code, 0, "{:?}", result.findings);
        }
    }
}
