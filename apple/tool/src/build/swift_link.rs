//! Swift compiler invocation assembly, linker flags, and executable verification
//! helpers extracted from `build.rs`.
use super::*;

impl swift_hooks::SwiftHooks {
    pub(super) fn emit_media_hooks(&self, out: &mut String) {
        use std::fmt::Write;
        if self.video || self.audio {
            let kind = match (self.audio, self.video) {
                (true, true) => "view.audioType(id) ?? SceneVideoView.self",
                (true, false) => "SceneAudioView.self",
                _ => "SceneVideoView.self",
            };
            let on_audio = |body: &'static str| if self.audio { body } else { "" };
            let on_video = |body: &'static str| if self.video { body } else { "" };
            let sync = on_audio("view.syncAudio(id)\n");
            let stop = on_audio("(child as? SceneAudioView)?.stop()\n");
            let dispose = on_audio(
                "for case let audio as SceneAudioView in view.views.values { audio.stop() }\n",
            );
            writeln!(out, "@MainActor @inline(__always) func videoViewType(_ view: SessionView, _ id: UInt32) -> UIView.Type? {{ {kind} }}
@MainActor @inline(__always) func videoFace(_ view: SessionView, _ id: UInt32) {{ {sync}{} }}
@MainActor @inline(__always) func retireVideo(_ view: SessionView, _ child: UIView, keepingDisplay: Bool) {{ {stop}{} }}
@MainActor @inline(__always) func disposeVideoViews(_ view: SessionView) {{ {dispose}{} }}
@MainActor @inline(__always) func resetRecycledVideo(_ view: SessionView, _ child: UIView) {{ {stop}{} }}",
                on_video("view.syncVideoFace(id)"),
                on_video("view.retireVideoView(child, keepingDisplay: keepingDisplay)"),
                on_video("view.disposeAllVideoViews()"),
                on_video("view.resetRecycledVideoView(child)")).unwrap();
        }
        if self.video {
            out.push_str(
                "@MainActor @inline(__always) func clipVideoCornersHook(_ view: SessionView, _ id: UInt32, _ layer: CALayer?) { view.clipVideoCorners(id, layer) }\n\
                 @MainActor @inline(__always) func isVideoViewHook(_ view: SessionView, _ child: UIView) -> Bool { child is SceneVideoView }\n",
            );
        }
    }

    pub(super) fn emit_scroll_links(&self, out: &mut String) {
        out.push_str(if self.typography {
            "@inline(__always) func isScrollLabel(_ type: UIView.Type) -> Bool { type == PlatformLabel.self || type == PlainTypographyLabel.self }\n"
        } else {
            "@inline(__always) func isScrollLabel(_ type: UIView.Type) -> Bool { type == PlatformLabel.self }\n"
        });
        if self.owner.scroll_drag_start {
            out.push_str(
                r#"@MainActor func scrollDragStartHook(_ view: SessionView, _ id: UInt32) {
  guard let snapshot = view.snapshot, let row: ExactSceneScrollExtent = snapshot.row(id, .scrollextent),
    row.drag_start != 0, let target = snapshot.nativeTarget(id) else { return }
  view.nativeInput(target, .scrolldragstart)
}
"#,
            );
        }
        if self.scroll && self.native_hints {
            out.push_str(include_str!("../../../swift/ScrollPositionAxes.swift"));
            out.push_str(include_str!("../../../swift/ScrollPosition.swift"));
        } else {
            out.push_str(
                "struct ScrollPositionWrites {
  @inline(__always) init(_ revision: Revision, _ snapshot: Snapshot, replacing ids: [UInt32]) {}
  @inline(__always) func apply(to host: SessionView) {}
}
",
            );
        }
    }

    pub(super) fn select_foreground_blur(
        &self,
        plan: &exact_plan::Plan,
        universal: bool,
        out: &mut String,
        sources: &mut Vec<PathBuf>,
    ) {
        if universal || exact_core_link::plan_uses_foreground_blur(plan) {
            sources.push(root().join("apple/foreground/ForegroundBlur.swift"));
            if self.images {
                out.push_str("extension SceneImageView: ImageBlurSurface {}\n");
            }
            if self.tier2_text {
                sources.push(root().join("apple/foreground/BlurredGlyphTextView.swift"));
            } else {
                out.push_str("@MainActor @inline(__always) func foregroundGlyphType(_ base: UIView.Type) -> UIView.Type { base }\n");
            }
            out.push_str("@MainActor func foregroundTextType(_ host: SessionView, _ id: UInt32, _ base: UIView.Type) -> UIView.Type { host.blurLabelType(id, base) }\n@MainActor func applyForegroundBlur(_ host: SessionView, _ id: UInt32) { host.configureBlurLabel(id) }\n");
        } else {
            out.push_str("@MainActor @inline(__always) func foregroundTextType(_ host: SessionView, _ id: UInt32, _ base: UIView.Type) -> UIView.Type { base }\n@MainActor @inline(__always) func applyForegroundBlur(_ host: SessionView, _ id: UInt32) {}\n");
        }
    }
}

pub(super) fn select_system_bars(
    sources: &mut Vec<PathBuf>,
    plan: &exact_plan::Plan,
    reloadable: bool,
) {
    sources.swift(
        reloadable || exact_apple_stamp::classify::system_bars(plan),
        "system-bars/SystemBars",
    );
}

pub(super) fn text_sources(
    sources: &mut Vec<PathBuf>,
    text_styles: bool,
    typography: bool,
    plan: &exact_plan::Plan,
    reloadable: bool,
) -> bool {
    if text_styles {
        sources.extend(
            ["TextStyle", "TextMeasurement"]
                .map(|name| root().join(format!("apple/swift/{name}.swift"))),
        );
        let sizing = if typography {
            "TextMeasureTypography"
        } else {
            "TextMeasureLabel"
        };
        sources.push(root().join(format!("apple/swift/{sizing}.swift")));
    }
    if typography {
        sources.push(root().join("apple/swift/Typography.swift"));
        if reloadable || crate::selection::markdown_labels(plan) {
            sources.push(root().join("apple/scene/MarkdownWire.swift"));
            sources.push(root().join("apple/fonts/MarkdownText.swift"));
        }
        if reloadable
            || plan.bindings.iter().any(|b| {
                b.kind == exact_plan::BindingKind::Style
                    && b.id == exact_schema::StyleId::TextBoxTrim as u16
            })
        {
            sources.push(root().join("apple/swift/TextBox.swift"));
        }
    }
    let text = exact_schema::NodeType::Text as u8;
    let controls = reloadable
        || plan.nodes.iter().filter(|n| n.node_type == text).any(|n| {
            let href = crate::selection::has_prop(plan, &n, exact_schema::PropId::Href);
            let press = crate::selection::handles(plan, &n, exact_plan::EventKind::Press);
            (href || press)
                && exact_core_plan::ancestor_nodes(plan, n.parent, n.arm)
                    .iter()
                    .any(|&id| plan.node(id).node_type == text)
        });
    if controls {
        sources.push(root().join("apple/selection/InlineControls.swift"));
        let layout = root().join("apple/swift/TextSelectionLayout.swift");
        if !sources.contains(&layout) {
            sources.push(layout);
        }
    }
    controls
}

pub(super) const REFRESH_HOOKS: &str = "\
@MainActor @inline(__always) func refreshFaceHook(_ view: SessionView, _ id: UInt32) { view.syncRefresh(id) }
@MainActor @inline(__always) func flushPendingBeginRefreshingHook(_ view: SessionView) { view.flushPendingBeginRefreshing() }
@MainActor @inline(__always) func beginRefreshPostedTurnHook(_ view: SessionView) -> UInt64 { view.beginRefreshPostedTurn() }
@MainActor @inline(__always) func reconcileRefreshHost(_ view: SessionView, _ turn: UInt64) { view.reconcileRefresh(completedTurn: turn) }
@MainActor @inline(__always) func retireRefreshHook(_ view: SessionView, _ id: UInt32, _ child: UIView, _ keepingDisplay: Bool) { view.retireRefresh(id, child, keepingDisplay: keepingDisplay) }
@MainActor @inline(__always) func resetRecycledRefreshHook(_ view: SessionView, _ id: UInt32, _ child: UIView) { view.resetRecycledRefresh(id, child) }
@MainActor @inline(__always) func closeRefreshHost(_ view: SessionView) { view.detachRefreshHost() }
@MainActor @inline(__always) func isRefreshControlHook(_: SessionView, _ view: UIView) -> Bool { view is UIRefreshControl }
@MainActor @inline(__always) func hasRefreshControl(_: SessionView, _ scroll: UIScrollView) -> Bool { scroll.refreshControl != nil }
";

/// `Switch.swift`'s hooks. The nearest authored `accent-color` tints the on track, and
/// `auto` keeps the system's; a product without colour scopes reads none.
pub(super) fn switch_hooks(colour_scopes: bool) -> String {
    let accent = if colour_scopes {
        "var at = Int64(id); while at >= 0 { if let scope: ExactSceneColourScope = snapshot.row(UInt32(at), .colourscope), let accent = SceneScopeAccent(rawValue: scope.accent), accent != .inherit { return accent == .rgba ? packedControlColour(scope.light, scope.dark) : nil }; at = snapshot.parent(at) }; return nil"
    } else {
        "nil"
    };
    format!(
        "extension SessionView {{ func switchAccent(_ snapshot: Snapshot, _ id: UInt32) -> UIColor? {{ {accent} }} }}
"
    )
}

impl swift_hooks::SwiftHooks {
    pub(super) fn needs_shown_input(&self, dialogs: bool) -> bool {
        dialogs || self.native_views
    }
}

pub(super) fn select_opt_in_hosts(
    plan: &exact_plan::Plan,
    app_dir: &Path,
    canvas: bool,
    resident: bool,
    dynamic_core: bool,
    sources: &mut Vec<PathBuf>,
    own: &core_product::Selected,
) -> Result<swift_hooks::SwiftHooks> {
    sources.swift(own.config.audio, "video/Audio");
    let host = |used: bool, name: &str| -> Result<bool> {
        if canvas && used {
            return Err(format!(
                "plans combining Canvas and {name} are not yet supported on Apple"
            )
            .into());
        }
        Ok(!canvas && (resident || used))
    };
    let video = host(exact_core_link::plan_uses_video(plan), "<video>")?;
    if video {
        sources.push(root().join("apple/video/VideoView.swift"));
        sources.swift(
            resident || exact_core_link::plan_uses_video_controls(plan),
            "video/PlaybackControls",
        );
    }
    let reloadable = resident || dynamic_core;
    let app_accent = exact_core_link::app_accent(plan);
    let mut hooks = swift_hooks::SwiftHooks {
        video,
        app_accent,
        window_tint: reloadable || app_accent.is_some(),
        native_views: own.packages.views,
        hatches: own.packages.has_hatches(),
        select_control: crate::selection::select_control(plan, canvas, reloadable),
        slider: crate::selection::slider(plan, canvas, reloadable),
        switch_control: crate::selection::switch_control(plan, canvas, reloadable),
        file_picker: crate::selection::file_picker(plan, canvas, reloadable),
        date_picker: crate::selection::DatePickers::select(plan, canvas, reloadable),
        radio_segments: reloadable || crate::selection::radio_segments(plan),
        material: host(
            exact_core_link::plan_uses_material(plan),
            "native glass/materials",
        )?,
        uses_transform: crate::selection::uses_box_transforms(plan),
        ..Default::default()
    };
    sources.swift(hooks.radio_segments, "controls/RadioSegments");
    sources.swift(hooks.native_views, "native-views/NativeViewHost");
    sources.swift(hooks.hatches, "native-views/HatchHost");
    sources.swift(hooks.select_control, "swift/Select");
    sources.swift(hooks.slider, "swift/Slider");
    sources.swift(hooks.switch_control, "swift/Switch");
    sources.swift(
        hooks.file_picker || hooks.date_picker.day,
        "swift/PickerButton",
    );
    sources.swift(hooks.file_picker, "scene/PickedFiles");
    sources.swift(hooks.file_picker, "swift/FilePicker");
    sources.swift(hooks.date_picker.any(), "scene/PickerValue");
    sources.swift(hooks.date_picker.day, "swift/DatePicker");
    sources.swift(hooks.date_picker.time, "swift/TimePicker");
    sources.swift(
        hooks.material || (hooks.radio_segments && hooks.window_tint),
        "glass/ButtonConfiguration",
    );
    sources.swift(hooks.material, "glass/GlassHost");
    (hooks.box_shadow, hooks.transform, hooks.scroll_edge) =
        swift_hooks::window_hooks::attach_effect_hosts(
            plan,
            canvas,
            resident,
            dynamic_core,
            hooks.uses_transform,
            sources,
        );
    hooks.motion = super::motion::select(plan, canvas, resident, dynamic_core, sources)?;
    sources.swift(hooks.motion && hooks.box_shadow, "motion/ShadowExit");
    hooks.refresh = host(exact_core_link::plan_uses_refresh(plan), "pull-to-refresh")?
        || (!canvas && dynamic_core);
    hooks.native_tab_bar = host(
        exact_core_link::plan_uses_native_tab_bar(plan),
        "native UITabBarController",
    )?;
    hooks.app_fonts = exact_apple_stamp::plist::collect_bundled_fonts(app_dir, plan);
    let uses_custom_fonts = !hooks.app_fonts.is_empty()
        || exact_core_link::plan_uses_custom_fonts(plan)
        || exact_core_link::plan_uses_font_typography(plan);
    hooks.custom_fonts = reloadable || uses_custom_fonts;
    sources.swift(hooks.refresh, "refresh/RefreshHost");
    sources.swift(hooks.native_tab_bar, "tabs/TabBarHost");
    sources.swift(hooks.custom_fonts, "fonts/FontsHost");
    Ok(hooks)
}

/// Resident templates and the reference executable have no per-app deployment target.
pub(super) fn deployment_target(
    simulator: bool,
    app: Option<&contract::Manifest>,
) -> Result<(String, String)> {
    const FLOOR: &str = "16.0";
    let minimum_os = match app {
        Some(manifest) => exact_apple_stamp::plist::minimum_os(manifest, Some(FLOOR))
            .map_err(|error| error.to_string())?,
        None => FLOOR.into(),
    };
    let suffix = if simulator { "-simulator" } else { "" };
    Ok((format!("arm64-apple-ios{minimum_os}{suffix}"), minimum_os))
}

#[derive(Default)]
pub(super) struct SwiftFlags {
    pub scene_admission: bool,
    pub field_change: bool,
    pub accessibility_hidden: bool,
    pub field_policy: bool,
    pub field_input: bool,
    pub box_paint: bool,
    pub dialog_commands: bool,
    pub back_guards: bool,
    pub prompt_fields: bool,
    pub nav_chrome: bool,
    pub landmarks: bool,
    pub status_announcements: bool,
    pub authored_inert: bool,
    pub image_control_hit: bool,
    pub routed_paint: bool,
}

pub(super) struct SwiftLinkInputs<'a> {
    pub shared_host: bool,
    pub app: &'a str,
    pub app_dir: &'a Path,
    pub manifest: &'a contract::Manifest,
    pub out: &'a Path,
    pub bundle: &'a Path,
    pub executable: &'a Path,
    pub names: &'a publication::ProductNames,
    pub identifier: &'a str,
    pub versions: Option<(String, String)>,
    pub sdk_name: &'a str,
    pub sdk: &'a str,
    pub triple: &'a str,
    pub minimum_os: &'a str,
    pub swift_cache_root: &'a Path,
    pub archive_root: &'a Path,
    pub options: Options,
    pub platform: &'a str,
    pub flavor: &'a str,
    pub compile_only: bool,
    pub unused: bool,
    pub observed: bool,
    pub launch_marks: bool,
    pub launch_link: bool,
    pub multiple_scenes: bool,
    pub resident: Option<(&'a str, &'a Path, ResidentKind)>,
    pub canvas_product: Option<&'a canvas::CanvasProduct>,
    pub origin: Option<&'a origin::Origin>,
    pub probe: Option<origin_product::Probe<'a>>,
    pub selected_inputs: Option<captured_inputs::CapturedInputs>,
    pub app_worlds: &'a BTreeMap<String, String>,
    pub two_contacts: bool,
    pub delivery_json: Option<&'a [u8]>,
    pub auth: Option<&'a str>,
    pub own: &'a core_product::Selected,
    pub flags: SwiftFlags,
    pub hooks: swift_hooks::SwiftHooks,
    pub keyboard_host: bool,
    pub session_archive: Option<SessionArchive>,
    pub catalogue: &'a str,
    pub piece: &'static str,
}

pub(super) fn optimized_module(name: &str, version: &str, sdk: &str, triple: &str) -> Vec<String> {
    module_command(name, version, sdk, triple, [SWIFT_OPTIMIZATION.into()])
}

pub(super) fn module_command(
    name: &str,
    version: &str,
    sdk: &str,
    triple: &str,
    flags: impl IntoIterator<Item = String>,
) -> Vec<String> {
    let mut args = strings(&["swiftc", "-parse-as-library"]);
    args.extend(flags);
    args.extend(strings(&[
        "-whole-module-optimization",
        "-swift-version",
        version,
        "-module-name",
        name,
        "-sdk",
        sdk,
        "-target",
        triple,
    ]));
    args
}

pub(super) fn emit_module(args: &mut Vec<String>, directory: &Path, name: &str) {
    args.extend(["-emit-module".into(), "-emit-module-path".into()]);
    let path = directory.join(format!("{name}.swiftmodule"));
    args.push(path.display().to_string());
}

pub(super) fn emit_interface(args: &mut Vec<String>, directory: &Path, name: &str) {
    args.push("-emit-module-interface-path".into());
    let path = directory.join(format!("{name}.swiftinterface"));
    args.push(path.display().to_string());
}

pub(super) fn compile_and_link(
    ctx: &SwiftLinkInputs<'_>,
    mut sources: Vec<PathBuf>,
    action: BuildAction<'_>,
) -> Result<Option<Product>> {
    let Options {
        simulator,
        development,
        reference,
    } = ctx.options;
    let bridge = if reference {
        "#include \"Clock.h\"\n"
    } else {
        "#include \"Session.h\"\n#include \"Links.h\"\n#include \"Clock.h\"\n"
    };
    let mut bridge = if ctx.resident.is_some() {
        format!(
            "{bridge}#include \"{}\"\n",
            root().join("apple/development/Host.h").display()
        )
    } else {
        bridge.into()
    };
    if ctx.own.packages.calls {
        bridge.push_str(native_views::calls::HEADER);
        if ctx.hooks.ibex_carrier {
            bridge.push_str(native_views::calls::WORKER);
            sources.push(root().join("apple/native-views/ModuleCarrier.swift"));
        }
    }
    if ctx.resident.is_some_and(|(_, _, kind)| kind.calls()) {
        sources.push(root().join("apple/development/AppCalls.swift"));
        bridge += &format!(
            "#include \"{}\"\n",
            root().join("apple/development/AppCalls.h").display()
        );
    }
    if let Some(canvas) = ctx.canvas_product {
        bridge += "#include \"Canvas.h\"\n";
        bridge += &canvas::header();
        if canvas.configuration.images {
            bridge += "bool exact_canvas_waiting_on_mount(const void *);\n";
            bridge += "bool exact_canvas_image_sizes(void *, const void *, const ExactSceneNaturalImageSize *, size_t, const uint8_t *, size_t);\n";
        }
        sources.extend(
            ["CanvasPublication", "CanvasView", "ResidentCanvas"]
                .map(|name| root().join(format!("apple/canvas/swift/{name}.swift"))),
        );
    }
    world::attach(
        &root(),
        ctx.app_worlds,
        ctx.selected_inputs.is_some(),
        ctx.two_contacts,
        &mut bridge,
        &mut sources,
    );
    sdui::attach(&root(), ctx.hooks.sdui, &mut bridge, &mut sources);
    fs::write(ctx.out.join("Bridge.h"), bridge).map_err(|e| e.to_string())?;
    let names = ctx
        .names
        .with_resolved_module(|name| ctx.own.packages.has_module(name));
    let mut args = strings(&["--sdk", ctx.sdk_name]);
    args.extend(optimized_module(&names.module, "5", ctx.sdk, ctx.triple));
    args.push("-import-objc-header".into());
    args.push(ctx.out.join("Bridge.h").display().to_string());
    let separate = (development || ctx.own.module_host)
        && !ctx.compile_only
        && !ctx.hooks.sdui
        && ctx.resident.is_none()
        && ctx.canvas_product.is_none()
        && ctx.own.packages.can_reuse_host();
    source_paths(&mut args, ctx.out, ctx.sdk);
    let mut link = Vec::new();
    if separate {
        link.extend(strings(&[
            "--sdk",
            ctx.sdk_name,
            "swiftc",
            "-sdk",
            ctx.sdk,
            "-target",
            ctx.triple,
        ]));
        paths::link_paths(&mut link);
    } else {
        paths::link_paths(&mut args);
        if simulator && ctx.own.is_core() && !ctx.compile_only {
            args.extend(native_views::reuse::cache_flags(ctx.out)?);
        }
    }
    if ctx.own.config.clipboard_writer {
        super::clipboard::attach(
            ctx.out,
            ctx.sdk,
            ctx.triple,
            ctx.swift_cache_root,
            &mut args,
            separate.then_some(&mut link),
        )?;
    }
    if ctx.own.background_tasks {
        sources.push(root().join("apple/background/BackgroundHost.swift"));
        sources.swift(
            ctx.own.packages.background_calls,
            "background/BackgroundModules",
        );
        super::swift_hooks::background::attach(
            ctx.out,
            ctx.sdk,
            ctx.triple,
            ctx.swift_cache_root,
            ctx.own.config.clipboard_writer,
            &mut args,
            separate.then_some(&mut link),
        )?;
    }
    let package_build = native_views::local::Build {
        out: ctx.out,
        cache: ctx.swift_cache_root,
        resources: ctx.bundle,
        sdk: ctx.sdk,
        sdk_name: ctx.sdk_name,
        triple: ctx.triple,
        has_exact_modules: ctx.own.config.clipboard_writer || ctx.own.background_tasks,
    };
    if separate {
        link.extend(
            ctx.own
                .packages
                .attach_development(&package_build, &mut sources)?,
        );
    } else {
        args.extend(ctx.own.packages.attach(&package_build, &mut sources)?);
    }
    for directory in [ctx.out.to_path_buf(), root().join("apple/include")] {
        args.extend(["-I".into(), directory.display().to_string()]);
    }
    let ordinary_resident = ctx.resident.filter(|(_, _, kind)| !kind.draws());
    if let Some((_, _, kind)) = ordinary_resident {
        args.extend(prebuilt::Recipe::new(kind).ordinary_swift_flags());
    }
    if let Some(canvas) = ctx.canvas_product {
        args.extend(canvas.configuration.swift_input_flags());
        if simulator && canvas.fixture {
            args.extend(strings(&["-D", "CANVAS_ACCEPTANCE"]));
            sources.push(root().join("apple/tool/tests/canvas/ResidentPixels.swift"));
        }
        args.extend(strings(&["-D", "CANVAS"]));
        if development {
            args.extend(strings(&["-D", "CANVAS_DEVELOPMENT"]));
        }
    }
    let per_app = ordinary_resident.is_none();
    if ctx.hooks.images && per_app {
        args.extend(strings(SWIFT_IMAGES));
    }
    if ctx.hooks.vectors && per_app {
        args.extend(strings(SWIFT_VECTORS));
    }
    if ctx.hooks.vectors || ctx.hooks.sdui {
        let archive = vectors::swift(
            ctx.out,
            ctx.sdk,
            ctx.triple,
            development,
            ctx.swift_cache_root,
            separate.then_some(&mut args),
        )?;
        if !ctx.compile_only {
            let linker = if separate { &mut link } else { &mut args };
            linker.push(archive.display().to_string());
        }
        args.extend(["-I".into(), ctx.out.display().to_string()]);
    }
    if ctx.hooks.native_hints && per_app {
        args.extend(strings(SWIFT_NATIVE_HINTS));
    }
    if ctx.flags.scene_admission && per_app {
        args.extend(strings(SWIFT_SCENE_ADMISSION));
    }
    if ctx.flags.field_change && per_app {
        args.extend(strings(&["-D", "FIELD_CHANGE"]));
    }
    if !development {
        args.extend(strings(&["-Xfrontend", "-disable-reflection-metadata"]));
        if !ctx.compile_only {
            args.extend(strings(&["-Xlinker", "-no_function_starts"]));
        }
    }
    if let Some((_, _, kind)) = ctx.resident.filter(|(_, _, kind)| kind.draws()) {
        args.extend(
            ctx.canvas_product
                .expect("resident Canvas product")
                .configuration
                .resident_swift_defines(kind),
        );
    } else if per_app {
        args.extend(swift_defines([
            (ctx.hooks.scroll, "SCROLL"),
            (ctx.flags.accessibility_hidden, "ACCESSIBILITY_HIDDEN"),
            (ctx.hooks.row_recycle, "REPORTS"),
            (ctx.piece == "image_reports", "IMAGE_REPORTS"),
            (ctx.hooks.clock, "CLOCK"),
            (
                sources.iter().any(|p| p.ends_with("TransportHost.swift")),
                "TRANSPORT",
            ),
            (ctx.hooks.heading, "HEADING"),
            (ctx.hooks.button, "BUTTON"),
            (ctx.hooks.select_control, "SELECT_CONTROL"),
            (ctx.hooks.field, "FIELD"),
            (ctx.flags.field_policy, "FIELD_POLICY"),
            (ctx.flags.field_input, "FIELD_INPUT"),
            (ctx.hooks.field_keys, "FIELD_KEYS"),
            (ctx.hooks.hover, "HOVER"),
            (ctx.hooks.appearance, "APPEARANCE"),
            (ctx.flags.box_paint, "BOX_PAINT"),
            (ctx.hooks.text_styles, "TEXT_STYLES"),
            (ctx.hooks.typography, "TYPOGRAPHY"),
            (ctx.hooks.native_hints, "NATIVE_HINTS"),
            (ctx.hooks.alerts, "ALERTS"),
            (ctx.flags.dialog_commands, "DIALOG_COMMANDS"),
            (ctx.flags.back_guards, "BACK_GUARDS"),
            (ctx.flags.prompt_fields, "PROMPT_FIELDS"),
            (ctx.hooks.visual_effects, "VISUAL_STYLE"),
            (ctx.hooks.snap, "SNAP"),
            (ctx.flags.nav_chrome, "NAV_CHROME"),
            (ctx.hooks.hrefs, "HREFS"),
            (ctx.hooks.viewport, "VIEWPORT"),
            // This flag links didMoveToWindow even without navigation or a canvas.
            (
                ctx.hooks.document_head
                    || ctx.own.config.wakelock
                    || ctx.own.config.orientationlock,
                "DOCUMENT_HEAD",
            ),
            (ctx.flags.landmarks, "LANDMARKS"),
            (ctx.flags.status_announcements, "STATUS_ANNOUNCEMENTS"),
            (ctx.flags.authored_inert, "AUTHORED_INERT"),
            (ctx.hooks.colour_scopes, "COLOUR_SCOPES"),
            (ctx.hooks.tabs_acceptance, "TABS_ACCEPTANCE"),
            (ctx.hooks.images, "IMAGES"),
            (ctx.flags.image_control_hit, "IMAGE_CONTROL_HIT"),
            (ctx.hooks.vectors, "VECTORS"),
            (ctx.hooks.vector_acceptance, "VECTOR_ACCEPTANCE"),
            (ctx.hooks.accessibility, "ACCESSIBILITY"),
            (ctx.hooks.test_identifiers, "TEST_IDENTIFIERS"),
            (
                ctx.probe.is_some_and(|p| p.name == "counted"),
                "ORIGIN_ROW_REUSE",
            ),
            (ctx.hooks.window_host, "NAVIGATION"),
            (ctx.flags.routed_paint, "ROUTED_PAINT"),
            (ctx.app == "notes", "NOTES"),
            (reference, "REFERENCE"),
            (development, "DEVELOPMENT"),
        ]));
    }
    let captured = ctx
        .selected_inputs
        .filter(|_| per_app && ctx.origin.is_none());
    args.extend(swift_defines([
        (per_app && ctx.hooks.has_acceptance(), "ACCEPTANCE"),
        (captured.is_some(), "CAPTURED_SESSION"),
        (
            captured.is_some_and(|inputs| inputs.clock),
            "CAPTURED_CLOCK",
        ),
        (
            captured.is_some_and(|inputs| inputs.shown),
            "CAPTURED_SHOWN",
        ),
    ]));
    sources.swift(
        ctx.observed || ctx.hooks.notes_acceptance,
        "swift/Observation",
    );
    if simulator && !ctx.own.module_host {
        if ctx.hooks.nested_paging_fixture {
            sources.extend(
                ["Witness.swift", "PlacementWitness.swift"]
                    .map(|file| root().join("apple/tool/tests/nested_paging").join(file)),
            );
        }
        sources.swift(
            ctx.app == "scene-admission" || (ctx.canvas_product.is_some() && development),
            "tool/tests/scene_admission/ScrollGeometry",
        );
        sources.swift(
            ctx.hooks.scene_admission_acceptance,
            "tool/tests/scene_admission/Read",
        );
        sources.swift(
            ctx.hooks.dialog_access_fixture,
            "tool/tests/dialog_access/Witness",
        );
        if ctx.hooks.window_host && ctx.resident.is_none() {
            let walk = root().join("apple/tool/tests/navigation");
            sources.extend([walk.join("Walk.swift"), walk.join("WalkFieldReturn.swift")]);
        }
        if ctx.hooks.nav_pop_acceptance {
            args.extend(strings(&["-D", "NAV_POP_ACCEPTANCE"]));
        }
        if ctx.hooks.native_callback_acceptance {
            sources.push(root().join("apple/tool/tests/navigation/NativeCallbacks.swift"));
            args.extend(strings(&["-D", "NATIVE_CALLBACK_ACCEPTANCE"]));
        }
    }
    if ctx.observed {
        sources.swift(!reference, "swift/AppliedTree");
        args.extend(strings(SWIFT_OBSERVATION));
    }
    ctx.own.mark(&mut sources);
    if ctx.observed || ctx.hooks.notes_acceptance || ctx.launch_marks {
        let clock =
            prebuilt::compile_clock_object(ctx.sdk_name, ctx.triple, ctx.sdk, ctx.out, separate)?;
        if !ctx.compile_only {
            let inputs = if separate { &mut link } else { &mut args };
            inputs.push(clock.display().to_string());
        }
    }
    prebuilt::status_observation(simulator, ctx.app, ctx.app_dir, &mut sources, &mut args);
    seed_patches::stage_development_sources(development, &mut sources, ctx.out)?;
    if separate {
        let (swift, libraries): (Vec<_>, Vec<_>) = sources
            .into_iter()
            .partition(|p| p.extension().is_some_and(|ext| ext == "swift"));
        let object = native_views::reuse::host_object(ctx.out, &args, &swift)?;
        link.push(object.display().to_string());
        link.extend(libraries.iter().map(|p| p.display().to_string()));
        args = link;
    } else {
        args.extend(
            sources
                .iter()
                .filter(|path| {
                    !ctx.compile_only || path.extension().is_none_or(|extension| extension != "a")
                })
                .map(|path| path.display().to_string()),
        );
    }
    if ctx.compile_only && !reference {
        captured_inputs::check_clock(ctx.hooks.clock, ctx.selected_inputs, ctx.piece, &args)?;
    }
    if ctx.compile_only {
        args.extend(strings(&["-emit-object", "-o"]));
        args.push(ctx.out.join("ExactHello.o").display().to_string());
        run_swift(&args, ctx.swift_cache_root)?;
        return Ok(None);
    }
    link_and_finalize(ctx, &package_build, &names, args, action)
}

/// Compile the macOS host object and retain its DWARF for dsymutil.
pub fn compile_macos_release(
    packages: &native_views::local::Packages,
    has_launch_parts: bool,
    unsigned: bool,
    work: &Path,
    mut args: Vec<String>,
) -> Result<Vec<String>> {
    let app_swift = has_app_swift(packages, has_launch_parts);
    let obj_dir = work.join("obj");
    if obj_dir.exists() {
        fs::remove_dir_all(&obj_dir).map_err(|e| e.to_string())?;
    }
    fs::create_dir_all(&obj_dir).map_err(|e| e.to_string())?;
    let object = obj_dir.join("host_swift.o");
    args.extend(macos_release_swift_flags(app_swift));
    args.extend(["-o".into(), object.display().to_string()]);
    run_swift(&args, work)?;

    let mut inputs = packages.provider_archives(work);
    if app_swift {
        inputs.push(object.clone());
    }
    let mut link = macos_release_link_flags(unsigned, &inputs)?;
    link.push(object.display().to_string());
    Ok(link)
}

fn has_app_swift(packages: &native_views::local::Packages, launch: bool) -> bool {
    launch || !packages.legacy.is_empty()
}

fn macos_release_swift_flags(app_swift: bool) -> Vec<String> {
    let mut compile = strings(&[
        "-Xfrontend",
        "-internalize-at-link",
        "-Xfrontend",
        "-mergeable-traps",
    ]);
    // AppKit can look up an app view by class name when it starts observing it.
    // App code can also inspect stored fields with Mirror.
    if !app_swift {
        compile.extend(strings(&["-Xfrontend", "-conditional-runtime-records"]));
        compile.extend(strings(&["-Xfrontend", "-disable-reflection-metadata"]));
    }
    compile
}

fn macos_release_link_flags(unsigned: bool, inputs: &[PathBuf]) -> Result<Vec<String>> {
    let mut link = strings(&["-no-stdlib-rpath"]);
    link.extend(swift_args(
        "-Xlinker",
        [
            "-dead_strip_dylibs",
            "-objc_stubs_small",
            "-no_function_starts",
        ],
    ));
    // An unsigned arm64 build still needs the linker's ad hoc signature to launch.
    if !unsigned {
        link.extend(strings(&["-Xlinker", "-no_adhoc_codesign"]));
    }

    let mut exports = macos_swift_exports(inputs)?;
    if exports.is_empty() {
        link.extend(strings(&["-Xlinker", "-no_exported_symbols"]));
    } else {
        exports.insert("_main".into());
        for symbol in exports {
            link.extend(swift_args("-Xlinker", ["-exported_symbol", &symbol]));
        }
    }
    Ok(link)
}

// Let Swift resolve conditional compilation and visibility. Only public C
// functions can be app hooks. The two AppKit callbacks belong to the host.
fn macos_swift_exports(inputs: &[PathBuf]) -> Result<std::collections::BTreeSet<String>> {
    if inputs.is_empty() {
        return Ok(Default::default());
    }
    let mut args = strings(&["-gUm"]);
    args.extend(inputs.iter().map(|p| p.display().to_string()));
    let symbols = run("/usr/bin/nm", &args)?;
    Ok(symbols
        .lines()
        .filter_map(|line| {
            let (_, definition) = line.split_once("(__TEXT,__text) external ")?;
            // nm can print attributes such as [no dead strip] before the name.
            let symbol = definition.split_whitespace().next_back()?;
            let name = symbol.strip_prefix('_')?;
            if matches!(
                name,
                "main" | "exact_mac_bundled_plan" | "exact_mac_probe_failure"
            ) {
                return None;
            }
            let valid = name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_');
            valid.then(|| symbol.to_owned())
        })
        .collect())
}

pub(super) fn sites_symbol(
    origin: Option<&origin::Origin>,
    inputs: Option<CapturedInputs>,
    worker: bool,
) -> String {
    let prefix = haptics::action_prefix(origin, inputs, worker);
    format!("{prefix}development_sites")
}

fn dsym_path(executable: &Path) -> PathBuf {
    let mut path = executable.as_os_str().to_os_string();
    path.push(".dSYM");
    PathBuf::from(path)
}

fn link_and_finalize(
    ctx: &SwiftLinkInputs<'_>,
    package_build: &native_views::local::Build<'_>,
    names: &publication::ProductNames,
    mut args: Vec<String>,
    action: BuildAction<'_>,
) -> Result<Option<Product>> {
    let Options {
        simulator,
        development,
        reference,
    } = ctx.options;
    if let Some(canvas) = ctx.canvas_product {
        args.push(canvas.archive.display().to_string());
    } else if ctx.resident.is_some() {
        let BuildAction::RecordSwift {
            archive: Some(archive),
            ..
        } = &action
        else {
            return Err(
                "resident link needs its private archive; prepare the resident host".into(),
            );
        };
        args.push(archive.display().to_string());
    } else if !reference {
        let target = catalogue::target(simulator);
        let (catalogue, piece) = (ctx.catalogue, ctx.piece);
        let archive = if let Some(session) = ctx.session_archive {
            session.build(target, catalogue, piece)?
        } else if let Some(origin) = ctx.origin {
            if !ctx.app_worlds.is_empty() {
                return Err("worlds cannot combine with an origin archive".into());
            }
            let archive = origin_product::product_archive(
                ctx.out,
                target,
                catalogue,
                piece,
                (ctx.probe.is_some(), origin, ctx.hooks.clock),
                ctx.delivery_json.is_some(),
                development,
            )?;
            origin_product::link(&mut args, ctx.bundle, origin)?;
            archive
        } else {
            ctx.own.archive(
                ctx.out,
                ctx.options,
                ctx.archive_root,
                (catalogue, target, piece),
                ctx.own.config.clipboard_writer
                    || ctx.hooks.test_identifiers
                    || ctx.hooks.text_styles
                    || ctx.hooks.window_host,
            )?
        };
        if let BuildAction::ModuleHost(dir) = action {
            module_pack::export(ctx.out, &archive, dir)?;
            return Ok(None);
        }
        if !archive.is_file() {
            return Err(Failure::environment(format!(
                "missing archive for {target}; run exact-apple-tool prebuild {}",
                ctx.platform
            )));
        }
        args.push(archive.display().to_string());
        if ctx.unused {
            args.extend(
                [
                    transport::archive(ctx.out, ctx.sdk, ctx.triple, development)?,
                    archive.with_file_name("libexact_apple_transport.a"),
                ]
                .iter()
                .map(|p| p.display().to_string()),
            );
        }
    }
    // The deferred registry entry is private to standalone app construction.
    if !reference && ctx.resident.is_none() {
        args.extend(swift_args(
            "-Xlinker",
            ["-unexported_symbol", "_exact_links_create_deferred"],
        ));
    }
    args.extend(frameworks(
        ctx.hooks.video || ctx.own.config.audio,
        ctx.hooks.custom_fonts && !ctx.own.is_tier2(),
    ));
    ctx.own
        .link_frameworks(ctx.canvas_product.is_some(), !reference, &mut args);
    delivery::link(&mut args, ctx.delivery_json.is_some(), simulator)?;
    account_origin::link(&mut args, ctx.auth.is_some(), ctx.origin, simulator)?;
    let mut entitlements = exact_apple_stamp::plist::Entitlements::new(
        ctx.manifest,
        ctx.identifier,
        if simulator {
            exact_apple_stamp::SdkTarget::Simulator
        } else {
            exact_apple_stamp::SdkTarget::Device
        },
        development,
        ctx.own.packages.views || ctx.own.packages.calls,
        ctx.origin.is_some_and(|origin| origin.account.is_some()),
    );
    if ctx.own.packages.push_notifications() {
        entitlements.enable_push(simulator || development);
    }
    let sections = entitle_simulator(&mut args, ctx.bundle, simulator, &entitlements)?;
    world::link_if_selected(
        &root(),
        ctx.app_dir,
        ctx.app_worlds,
        simulator,
        ctx.out,
        &mut args,
    )?;
    sdui::link_if_selected(&root(), ctx.hooks.sdui, simulator, ctx.out, &mut args)?;
    args.push("-liconv".into());
    // LLP 1177.013: re-read on a new OS/device; withdraw below 15 ms paired saving,
    // above 5% unexplained first-commit image growth, or on changed byte/memory cost.
    // Other Apple platforms get no argument: the reading is an iPhone's.
    // Simulator dyld_sim lacks the hardware shared-cache layout LLP 1177.013 measured and
    // spends ~1.3-1.9s walking SafariServices' transitive closure on every launch (P9).
    if !simulator && ctx.launch_link {
        args.extend(swift_args(
            "-Xlinker",
            ["-needed_framework", "SafariServices"],
        ));
    }
    if simulator && ctx.hooks.window_host && ctx.hooks.field && ctx.resident.is_none() {
        // The simulator field observer needs a generic stub for its optional delegate call.
        // Small selector stubs share that stub's binding.
        args.extend(strings(&["-Xlinker", "-objc_stubs_small"]));
    }
    // Preserve line tables before the device executable is stripped (LLP 1265.000 D1).
    let symbols_out = std::env::var_os("EXACT_DEVICE_DSYM").filter(|_| !simulator && !development);
    if symbols_out.is_some() {
        args.push("-gline-tables-only".into());
    }
    // The linker's default UUID hashes the output, so it keeps the bytes reproducible;
    // dyld refuses to launch an executable without LC_UUID, on a phone and in the simulator.
    let staged_order_file =
        crate::order_file::append_link_tail(ctx.out, ctx.executable, &mut args)?;
    #[cfg(test)]
    if let BuildAction::OriginLinkSeed { edit, .. } = &action {
        edit(&mut args)?;
    }
    world::link_swift_product(
        &mut args,
        ctx.out,
        ctx.executable,
        !ctx.app_worlds.is_empty(),
    )?;
    sections.remove()?;
    if let Some(path) = symbols_out {
        fs::rename(dsym_path(ctx.executable), path)
            .map_err(|e| format!("preserve device dSYM: {e}"))?;
    }
    if let Some(staged) = staged_order_file {
        staged.verify_link_map(&ctx.out.join("link.map"))?;
    }
    if let BuildAction::RecordSwift { selection, .. } = action {
        *selection = prebuilt::swift_flag_selection(&args);
    }
    let symbols = run(
        "xcrun",
        &["nm".into(), ctx.executable.display().to_string()],
    )?;
    fs::write(ctx.out.join("symbols.txt"), &symbols).map_err(|e| e.to_string())?;
    let binary = fs::read(ctx.executable).map_err(|e| e.to_string())?;
    let index = crate::selection::SymbolIndex::parse(&symbols)?;
    let image_roots = index.image_roots();
    if !ctx.hooks.images && !ctx.hooks.vectors && !image_roots.is_empty() {
        return Err(format!("an app without images reaches {image_roots:?}; select the image catalogue and Swift sources by use").into());
    }
    let hooks = &ctx.hooks;
    macro_rules! check_hosts {
        ($($selected:expr, $feature:literal, $source:literal => [$($root:literal),+];)+) => {
            $(
                if !$selected {
                    let roots = index.matching(&[$($root),+]);
                    if !roots.is_empty() {
                        return Err(format!("an app without {} reaches {roots:?}; select {} only by use", $feature, $source).into());
                    }
                }
            )+
        };
    }
    check_hosts! {
        hooks.select_control, "<select>", "Select.swift" => ["SceneSelect"];
    }
    if !hooks.slider && index.has_root("SceneSlider") {
        return Err("an app without a range control links Slider.swift".into());
    }
    if !hooks.switch_control && index.has_root("SceneSwitch") {
        return Err(
            "an app without a switch reaches SceneSwitch; select Switch.swift only by use".into(),
        );
    }
    for (selected, kind, class) in [
        (hooks.file_picker, "file", "SceneFilePicker"),
        (hooks.date_picker.day, "date", "SceneDatePicker"),
        (hooks.date_picker.time, "time", "SceneTimePicker"),
    ] {
        if !selected && index.has_root(class) {
            return Err(format!("an app without {kind} inputs reaches {class}").into());
        }
    }
    if symbols.contains("SceneAudioView") != ctx.own.config.audio {
        return Err("SceneAudioView must link exactly when the plan declares audio".into());
    }
    check_hosts! {
        hooks.video, "video", "VideoView.swift and AVFoundation" => ["SceneVideoView", "AVQueuePlayer", "AVPlayerLooper"];
        hooks.native_views, "native views", "NativeViewHost.swift" => ["NativeViewHost", "SceneNativeViewContainer"];
        hooks.material, "glass/materials", "GlassHost.swift" => ["GlassHost", "UIGlassEffect", "UIGlassContainerEffect"];
        hooks.box_shadow, "box-shadow", "BoxShadowHost.swift" => ["BoxShadowHost"];
        hooks.transform, "box transforms", "TransformHost.swift" => ["TransformHost"];
        hooks.scroll_edge, "scroll-edge effects", "ScrollEdgeHost.swift" => ["ScrollEdgeHost"];
        hooks.refresh, "pull-to-refresh", "RefreshHost.swift" => ["RefreshHost", "UIRefreshControl"];
        hooks.motion, "press feedback or keyframe animations", "MotionHost.swift, MotionKeyframes.swift, and MotionWire.swift" => ["MotionHost", "MotionPose", "MotionWire"];
        hooks.native_tab_bar, "native tab bar", "TabBarHost.swift" => ["TabBarHost", "UITabAccessory"];
        hooks.custom_fonts, "custom fonts", "FontsHost.swift" => ["CustomFontsHost", "CTFontManagerRegisterFontsForURL"];
        ctx.keyboard_host, "keyboard resize", "KeyboardHost.swift" => ["KeyboardHost"];
    }
    if !ctx.hooks.image_events.any() && index.has_root("ImageLoadHost") {
        return Err(
            "an app without <image load=...> reaches ImageLoadHost; select ImageLoad.swift only by use"
                .into(),
        );
    }
    let sites_symbol = sites_symbol(ctx.origin, ctx.selected_inputs, ctx.hooks.worker_engine);
    publication::verify_executable_markers(
        &index,
        &binary,
        publication::MarkerExpectations {
            flavor: ctx.flavor,
            platform: ctx.platform,
            development,
            reference,
            resident: ctx.resident.is_some(),
            launch_marks: ctx.launch_marks,
            notes_checks: ctx.hooks.notes_acceptance,
            observed: ctx.observed,
            own_observed: ctx.own.observed,
            admits_canvas: !reference
                && (ctx.canvas_product.is_some() || !ctx.app_worlds.is_empty()),
            sites_symbol: sites_symbol.as_str(),
        },
    )?;
    let mut opts = publication::plist_options(
        ctx.identifier,
        &names.product,
        ctx.hooks.images,
        !ctx.app_worlds.is_empty(),
        ctx.multiple_scenes,
        ctx.hooks.app_fonts.clone(),
        ctx.manifest,
    )?;
    names.apply(&mut opts);
    opts.app_accent = ctx.hooks.app_accent;
    if let Some((version, build)) = &ctx.versions {
        opts.short_version.clone_from(version);
        opts.build_version.clone_from(build);
    }
    opts.minimum_os = ctx.minimum_os.to_owned();
    ctx.own.packages.apply_plist(&mut opts);
    // The store archive compiles its own --icon before copying the linked files.
    let archive_icon =
        !simulator && std::env::var("EXACT_DEVICE_ICON_OWNER").as_deref() == Ok("xcode");
    if !ctx.shared_host && !archive_icon {
        module_pack::compile_icon(ctx.manifest, ctx.app_dir, package_build, &mut opts)?;
    }
    let plist = ctx
        .own
        .named(exact_apple_stamp::plist::render_info_plist(&opts));
    Ok(Some(publication::finalize_bundle(
        ctx.out,
        ctx.bundle.to_path_buf(),
        ctx.executable.to_path_buf(),
        ctx.identifier.to_owned(),
        &plist,
        (!simulator).then_some(entitlements),
    )?))
}

const KEYCHAIN_ENTITLEMENT_FILES: [&str; 2] =
    ["Keychain.entitlements", "Keychain.entitlements.der"];

/// Temporary Simulator Keychain entitlement files written beside a bundle during linking.
#[must_use]
pub(super) struct SimulatorEntitlements {
    dir: Option<PathBuf>,
}

impl SimulatorEntitlements {
    /// Remove the temporary entitlement files after linking succeeds.
    pub(super) fn remove(mut self) -> Result<()> {
        if let Some(dir) = self.dir.take() {
            for file in KEYCHAIN_ENTITLEMENT_FILES {
                let path = dir.join(file);
                fs::remove_file(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            }
        }
        Ok(())
    }
}

impl Drop for SimulatorEntitlements {
    fn drop(&mut self) {
        if let Some(dir) = self.dir.take() {
            for file in KEYCHAIN_ENTITLEMENT_FILES {
                let _ = fs::remove_file(dir.join(file));
            }
        }
    }
}

pub(super) fn entitle_simulator(
    args: &mut Vec<String>,
    bundle: &Path,
    simulator: bool,
    entitlements: &exact_apple_stamp::plist::Entitlements,
) -> Result<SimulatorEntitlements> {
    if simulator && !entitlements.keychain_access_groups.is_empty() {
        account_origin::entitle(args, bundle, entitlements)?;
        let dir = bundle
            .parent()
            .ok_or("the bundle has no product directory")?
            .to_path_buf();
        return Ok(SimulatorEntitlements { dir: Some(dir) });
    }
    Ok(SimulatorEntitlements { dir: None })
}

#[cfg(test)]
#[path = "swift_link_tests.rs"]
mod tests;

impl CapturedInputs {
    pub fn prefix(self) -> &'static str {
        Self::publisher(false)
    }

    pub fn publisher(companion: bool) -> &'static str {
        if companion {
            "exact_images_clock_shown_"
        } else {
            "exact_clock_shown_"
        }
    }
}
