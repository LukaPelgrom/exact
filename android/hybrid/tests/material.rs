//! Hostless integration & contract tests for Liquid Glass & materials (`backgroundMaterial`,
//! `glassGroup`, `glassInteractive`, `-exact-glass-tint`, `buttonStyle="glass"`, `Table::Material`,
//! Android translucent + hairline fallback, and dynamic state transitions).

#[cfg(exact_native)]
mod wire;

#[cfg(exact_native)]
mod material_tests {
    use super::wire::{Mirror, MASK_PAINT};
    use exact_android::{FixedMeasure, Session};
    use exact_engine_api::{SafeAreaInsets, Viewport};
    use std::collections::HashMap;

    fn viewport() -> Viewport {
        Viewport {
            width: 390.0,
            height: 844.0,
            font: 16.0,
        }
    }

    fn compile_plan(source: &str) -> Vec<u8> {
        contract::compile(source)
            .expect("compile glass contract")
            .encode()
    }

    const GLASS_APP: &str = r##"
component App
  state active = false
  state showVeil = true
  action toggleActive
    active = !active
  action toggleVeil
    showVeil = !showVeil
  view
    column width="100%" height="100%"
      row glassGroup=12 gap=8 testId="glass-bar"
        box backgroundMaterial="glass" -exact-glass-tint=(active ? "rgba(232, 192, 99, 0.9)" : "rgba(255, 255, 255, 0.25)") glassInteractive=true press=toggleActive role="button" border-radius=20 width=140 height=44 testId="pill"
          text "Quick"
        box backgroundMaterial=(showVeil ? "regular" : "none") border-radius=12 width=120 height=44 testId="veil"
          text "Veil"
      row glassGroup="auto" gap=14
        box backgroundMaterial="glass" width=80 height=40
          text "AutoChild"
      box backgroundMaterial=(showVeil ? "glass" : "none") -exact-glass-tint="rgba(180, 201, 211, 0.8)" background-color=(showVeil ? "transparent" : "rgba(180, 201, 211, 0.8)") width=120 height=48 testId="panel"
      box backgroundMaterial="glass" -exact-glass-tint="#455667" width=120 height=48 testId="solid"
      button buttonStyle="glass" press=toggleVeil testId="glass-btn"
        text "GlassBtn"
      button buttonStyle="prominent-glass" press=toggleActive testId="prominent-btn"
        text "Prominent"
"##;

    fn find_by_text(session: &Session, label: &str) -> (u32, u32) {
        for id in session.snapshot().all_reading_order() {
            if let Some(item) = session.snapshot().item(id) {
                for &child in &item.children {
                    if let Some((_, t)) = session.snapshot().row::<exact_scene::Text>(child) {
                        if t == label {
                            return (id, item.node.generation);
                        }
                    }
                }
            }
        }
        panic!("node containing text `{label}` not found");
    }

    fn painted(mirror: &mut Mirror, delta: &[u8]) -> HashMap<u32, (u32, f32, u32)> {
        mirror
            .apply(delta)
            .masks
            .into_iter()
            .filter(|(_, mask)| mask & MASK_PAINT != 0)
            .map(|(id, _)| {
                let node = &mirror.nodes[&id];
                (
                    id,
                    (
                        node.background,
                        node.border_widths[0],
                        node.border_colors[0],
                    ),
                )
            })
            .collect()
    }

    #[test]
    fn glass_composites_literal_tints_again_when_the_parent_changes() {
        let plan = compile_plan(
            r##"
component App:
  state flip = false
  action swap:
    flip = !flip
  view:
    column background-color=(flip ? "#ffffff" : "#000000"):
      box backgroundMaterial="glass" -exact-glass-tint="#ffffff40" testId="white" width=120 height=44
      box backgroundMaterial="glass-clear" -exact-glass-tint="#00000040" testId="black" width=120 height=44
      button press=swap:
        text "Swap"
"##,
        );
        let mut session = Session::boot(
            &plan,
            1,
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
        )
        .unwrap();
        let mut scene = Mirror::default();
        scene.apply(&session.take_and_acknowledge_delta().unwrap());
        let white = scene.by_test_id("white").unwrap();
        let black = scene.by_test_id("black").unwrap();
        assert_eq!(scene.nodes[&white].solid, 0xff40_4040);
        assert_eq!(scene.nodes[&black].solid, 0xff00_0000);

        let (id, generation) = find_by_text(&session, "Swap");
        assert!(session.press(session.snapshot().header.revision, id, generation, 10));
        let changed = scene.apply(&session.take_and_acknowledge_delta().unwrap());
        assert_eq!(changed.masks[&white], MASK_PAINT);
        assert_eq!(changed.masks[&black], MASK_PAINT);
        assert_eq!(scene.nodes[&white].solid, 0xffff_ffff);
        assert_eq!(scene.nodes[&black].solid, 0xffbf_bfbf);
    }

    #[test]
    fn liquid_glass_materials_groups_tints_and_button_styles_project_and_update_dynamically() {
        let plan_bytes = compile_plan(GLASS_APP);
        let decoded = exact_plan::Plan::decode(&plan_bytes).unwrap();
        assert!(exact_core_link::plan_uses_material(&decoded));

        let mut session = Session::boot(
            &plan_bytes,
            1,
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
        )
        .unwrap();

        let d1 = session.take_and_acknowledge_delta().expect("initial delta");
        let mut scene = Mirror::default();
        let paint1 = painted(&mut scene, &d1);

        let panel = scene.by_test_id("panel").unwrap();
        let solid = scene.by_test_id("solid").unwrap();
        assert_eq!(paint1[&panel].0, 0xccb4_c9d3);
        let glass = exact_core_plan::vocab::material("glass").unwrap();
        assert_eq!(scene.nodes[&panel].backdrop, glass.blur);
        assert_eq!(scene.nodes[&solid].backdrop, 0.0);

        // 1. Explicit glass group (`glassGroup=12`) and automatic spacing group (`glassGroup="auto" gap=14`).
        let (pill_id, _) = find_by_text(&session, "Quick");
        let group_id = session.snapshot().parent(pill_id).expect("pill parent");
        let (group_row, _) = session
            .snapshot()
            .row::<exact_scene::Material>(group_id)
            .expect("glassGroup Material row");
        assert_eq!(group_row.group, 2, "explicit spacing group");
        assert!((group_row.group_spacing - 12.0).abs() < 0.01);
        assert_eq!(group_row.material, 0);

        let (auto_child_id, _) = find_by_text(&session, "AutoChild");
        let auto_group_id = session
            .snapshot()
            .parent(auto_child_id)
            .expect("auto group parent");
        let (auto_row, _) = session
            .snapshot()
            .row::<exact_scene::Material>(auto_group_id)
            .expect("auto glassGroup Material row");
        assert_eq!(auto_row.group, 1, "auto spacing group");
        assert!(
            (auto_row.group_spacing - 14.0).abs() < 0.01,
            "auto glassGroup must resolve main-axis gap (14pt), got {}",
            auto_row.group_spacing
        );

        // 2. Glass pill (`backgroundMaterial="glass"`, `-exact-glass-tint`, `glassInteractive=true`).
        let (pill_row, _) = session
            .snapshot()
            .row::<exact_scene::Material>(pill_id)
            .expect("pill Material row");
        assert_eq!(pill_row.material, 21, "glass ordinal == 21");
        assert_eq!(pill_row.interactive, 2, "glassInteractive=true");
        assert_eq!(pill_row.tinted, 1, "-exact-glass-tint set");
        let initial_tint = pill_row.tint_light;
        assert_ne!(initial_tint, 0);
        // Verify Android MASK_PAINT fallback encodes translucent fill + 0.5pt hairline border.
        assert_eq!(scene.nodes[&pill_id].backdrop, glass.blur);
        let (pill_bg1, pill_bt1, pill_bc1) = paint1[&pill_id];
        assert_ne!(
            pill_bg1, 0,
            "glass pill must emit non-zero translucent bg on Android"
        );
        assert!(
            (pill_bt1 - 0.5).abs() < 0.01,
            "glass pill must emit 0.5pt hairline border"
        );
        assert_ne!(pill_bc1, 0, "glass pill hairline border must be visible");

        // 3. Veil (`backgroundMaterial="regular"`).
        let (veil_id, _) = find_by_text(&session, "Veil");
        let (veil_row, _) = session
            .snapshot()
            .row::<exact_scene::Material>(veil_id)
            .expect("veil Material row");
        assert_eq!(veil_row.material, 16, "regular ordinal == 16");
        let (veil_bg1, veil_bt1, _) = paint1[&veil_id];
        assert_ne!(
            veil_bg1, 0,
            "regular material must emit translucent bg on Android"
        );
        assert!((veil_bt1 - 0.5).abs() < 0.01);

        // 4. Native glass buttons (`buttonStyle="glass"` and `"prominent-glass"`).
        let (btn_id, btn_gen) = find_by_text(&session, "GlassBtn");
        let (btn_row, _) = session
            .snapshot()
            .row::<exact_scene::ButtonFace>(btn_id)
            .expect("glass button ButtonFace row");
        assert_eq!(btn_row.style, 9, "glass button style ordinal == 9");

        let (prom_id, prom_gen) = find_by_text(&session, "Prominent");
        let (prom_row, _) = session
            .snapshot()
            .row::<exact_scene::ButtonFace>(prom_id)
            .expect("prominent-glass button ButtonFace row");
        assert_eq!(
            prom_row.style, 10,
            "prominent-glass button style ordinal == 10"
        );

        // 5. Dynamic `-exact-glass-tint` toggle updates both Material row and Android MASK_PAINT fill.
        assert!(
            session.press(session.snapshot().header.revision, prom_id, prom_gen, 10),
            "press failed: {}",
            session.last_error()
        );
        let d2 = session
            .take_and_acknowledge_delta()
            .expect("delta after tint toggle");
        let paint2 = painted(&mut scene, &d2);
        let (pill_row_after, _) = session
            .snapshot()
            .row::<exact_scene::Material>(pill_id)
            .expect("updated pill Material row");
        assert_ne!(
            pill_row_after.tint_light, initial_tint,
            "dynamic -exact-glass-tint must update tint_light"
        );
        let (pill_bg2, _, _) = paint2[&pill_id];
        assert_ne!(
            pill_bg2, pill_bg1,
            "dynamic -exact-glass-tint must update Android MASK_PAINT fill"
        );

        // 6. Dynamic `backgroundMaterial="regular" -> "none"` removes Material row and clears Android fallback paint.
        assert!(session.press(session.snapshot().header.revision, btn_id, btn_gen, 20));
        let d3 = session
            .take_and_acknowledge_delta()
            .expect("delta after veil toggle");
        let paint3 = painted(&mut scene, &d3);
        assert_eq!(paint3[&panel].0, paint1[&panel].0);
        assert_eq!(scene.nodes[&panel].backdrop, 0.0);
        assert!(
            session
                .snapshot()
                .row::<exact_scene::Material>(veil_id)
                .is_none(),
            "backgroundMaterial=\"none\" must unset Material row"
        );
        let (veil_bg3, veil_bt3, _) = paint3[&veil_id];
        assert_eq!(
            veil_bg3, 0,
            "clearing backgroundMaterial must clear Android fallback fill"
        );
        assert_eq!(
            veil_bt3, 0.0,
            "clearing backgroundMaterial must clear Android hairline border"
        );

        // 7. Switching to dark mode updates the Android fallback hairline border and surface fill.
        assert!(session.set_dark(true));
        let d4 = session
            .take_and_acknowledge_delta()
            .expect("delta after dark mode switch");
        let paint4 = painted(&mut scene, &d4);
        let (_, _, pill_bc_dark) = paint4[&pill_id];
        assert_eq!(
            pill_bc_dark, 0x2EFF_FFFF,
            "dark mode hairline border must use light translucent edge (0x2EFFFFFF)"
        );
    }

    #[cfg(all(exact_scene_admission, exact_dynamic_colours))]
    #[test]
    fn color_scheme_scope_overrides_host_theme_for_material_fallback_and_dynamic_scope_changes() {
        let src = r##"
component App
  state forceDark = true
  state accent = "#0a84ff"
  state q = ""
  action toggleScope
    forceDark = !forceDark
  action toggleAccent
    accent = accent == "#0a84ff" ? "#30d158" : "#0a84ff"
  action onInput(v: string)
    q = v
  view
    column width="100%" height="100%"
      column color-scheme=(forceDark ? "dark" : "light") background-color="#050506" width="100%"
        column accent-color=accent width="100%"
          box backgroundMaterial="glass" width=140 height=44
            text "DarkGlass" color="CanvasText"
          input value=q input=onInput placeholder="Search" aria-label="Search" width=140 height=40
          button press=toggleAccent width=140 height=40
            text "ToggleAccent"
        button buttonStyle="glass" press=toggleScope width=140 height=44
          text "ToggleScope"
        column color-scheme="light" width="100%"
          box backgroundMaterial="glass" width=140 height=44
            text "NestedLightGlass" color="CanvasText"
      box backgroundMaterial="glass" width=140 height=44
        text "HostGlass" color="CanvasText"
"##;
        let plan_bytes = compile_plan(src);
        let mut session = Session::boot(
            &plan_bytes,
            1,
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
        )
        .unwrap();

        let glass = exact_core_plan::vocab::material("glass").expect("glass vocab");
        let rgba_to_argb = |c: [u8; 4]| -> u32 {
            let rgba = u32::from_be_bytes(c);
            ((rgba & 0xFF) << 24) | (rgba >> 8)
        };
        let glass_light_argb = rgba_to_argb(glass.light);
        let glass_dark_argb = rgba_to_argb(glass.dark);
        assert_ne!(glass_light_argb, glass_dark_argb);

        // Host starts in Light mode (`dark == false`).
        let d1 = session.take_and_acknowledge_delta().expect("initial delta");
        let mut scene = Mirror::default();
        let paint1 = painted(&mut scene, &d1);

        let (dark_glass_id, _) = find_by_text(&session, "DarkGlass");
        let (nested_light_id, _) = find_by_text(&session, "NestedLightGlass");
        let (host_glass_id, _) = find_by_text(&session, "HostGlass");
        let (toggle_id, toggle_gen) = find_by_text(&session, "ToggleScope");
        let (accent_btn_id, accent_btn_gen) = find_by_text(&session, "ToggleAccent");
        let field_id = session
            .snapshot()
            .all_reading_order()
            .into_iter()
            .find(|&id| {
                session
                    .snapshot()
                    .item(id)
                    .is_some_and(|i| i.node.kind == exact_scene::Kind::Field as u32)
            })
            .expect("field node");

        // 1. Descendant of `color-scheme="dark"` (through an `accent-color` `Inherit` node) uses
        // dark glass fallback even on a Light host, and unstyled fields get matching dark bg.
        assert_eq!(paint1[&dark_glass_id].0, glass_dark_argb);
        assert_eq!(paint1[&dark_glass_id].2, 0x2EFF_FFFF);
        assert_eq!(
            paint1[&field_id].0, 0xFF1E_293B,
            "unstyled field inside color-scheme=\"dark\" gets dark default bg on Light host"
        );
        // Glass button inside `color-scheme="dark"` also uses dark fallback.
        assert_eq!(paint1[&toggle_id].0, 0xB326_2629);
        assert_eq!(paint1[&toggle_id].2, 0x2EFF_FFFF);
        // 2. Nested `color-scheme="light"` overrides enclosing dark scope.
        assert_eq!(paint1[&nested_light_id].0, glass_light_argb);
        assert_eq!(paint1[&nested_light_id].2, 0x1F00_0000);
        // 3. Node outside any `color-scheme` scope follows host Light mode.
        assert_eq!(paint1[&host_glass_id].0, glass_light_argb);
        assert_eq!(paint1[&host_glass_id].2, 0x1F00_0000);

        // 4. Switching host OS to Dark mode flips unscoped node only; scoped subtrees hold.
        assert!(session.set_dark(true));
        let d2 = session
            .take_and_acknowledge_delta()
            .expect("host dark delta");
        let paint2 = painted(&mut scene, &d2);
        assert_eq!(paint2[&host_glass_id].0, glass_dark_argb);
        assert_eq!(paint2[&host_glass_id].2, 0x2EFF_FFFF);
        assert_eq!(paint2[&dark_glass_id].0, glass_dark_argb);
        assert_eq!(paint2[&nested_light_id].0, glass_light_argb);
        assert_eq!(paint2[&nested_light_id].2, 0x1F00_0000);

        // 5. An accent-only ColourScope edit does not re-encode unchanged descendant paint (P1).
        assert!(session.press(
            session.snapshot().header.revision,
            accent_btn_id,
            accent_btn_gen,
            10
        ));
        if let Some(d_accent) = session.take_and_acknowledge_delta() {
            let paint_accent = painted(&mut scene, &d_accent);
            assert!(
                !paint_accent.contains_key(&dark_glass_id),
                "accent-only ColourScope update must not repaint unchanged descendants"
            );
        }

        // 6. Dynamically toggling the enclosing `color-scheme` from "dark" to "light" repaints
        // affected descendants in the incremental delta without repainting the isolated nested
        // `color-scheme="light"` subtree (P1).
        assert!(session.press(
            session.snapshot().header.revision,
            toggle_id,
            toggle_gen,
            20
        ));
        let d3 = session
            .take_and_acknowledge_delta()
            .expect("delta after dynamic color-scheme toggle");
        let paint3 = painted(&mut scene, &d3);
        assert_eq!(paint3[&dark_glass_id].0, glass_light_argb);
        assert_eq!(paint3[&dark_glass_id].2, 0x1F00_0000);
        assert_eq!(paint3[&field_id].0, 0xFFF1_F5F9);
        assert_eq!(paint3[&toggle_id].0, 0xB3FF_FFFF);
        assert_eq!(paint3[&toggle_id].2, 0x1F00_0000);
        assert!(
            !paint3.contains_key(&nested_light_id),
            "unchanged nested explicit color-scheme subtree must not be repainted"
        );
    }

    #[test]
    fn schema_material_and_button_style_ordinals_match_glass_host_contract() {
        assert_eq!(exact_core_plan::vocab::MATERIALS.len(), 37);
        assert_eq!(exact_core_plan::vocab::MATERIALS[15], "regular");
        assert_eq!(exact_core_plan::vocab::MATERIALS[20], "glass");
        assert_eq!(exact_core_plan::vocab::MATERIALS[21], "glass-clear");
        assert_eq!(exact_core_plan::vocab::MATERIALS[36], "progressive-blur");
        let glass_swift = include_str!("../../../apple/glass/GlassHost.swift");
        let buttons = include_str!("../../../apple/glass/ButtonConfiguration.swift");
        assert!(glass_swift.contains("UIGlassEffect"));
        assert!(glass_swift.contains("UIGlassContainerEffect"));
        assert!(!glass_swift.contains("buttonConfiguration("));
        assert!(buttons.contains("func buttonConfiguration("));
        assert!(buttons.contains(".prominentGlass()"));
        for (at, _) in glass_swift.match_indices("SceneButton") {
            let guard = glass_swift[..at]
                .lines()
                .rev()
                .map(str::trim)
                .find(|line| line.starts_with('#'));
            assert_eq!(guard, Some("#if BUTTON"), "glass builds without buttons");
        }
    }

    #[test]
    fn android_capsule_button_updates_radii_on_resize_and_keeps_zero_border_radius() {
        const APP: &str = r##"
component App
  state tall = false
  action grow
    tall = !tall
  view
    column width="100%" height="100%"
      button buttonStyle="glass" -exact-corner-style="capsule" width=120 height=(tall ? 80 : 40) press=grow
        text "Capsule"
      button appearance="auto" buttonStyle="glass" border-radius=0 width=120 height=40
        text "Sharp"
"##;
        let mut session = Session::boot(
            &compile_plan(APP),
            1,
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
        )
        .expect("boot android capsule test");
        let d1 = session.take_and_acknowledge_delta().expect("initial delta");
        let (cap_id, cap_gen) = find_by_text(&session, "Capsule");
        let (sharp_id, _) = find_by_text(&session, "Sharp");
        let mut scene = Mirror::default();
        scene.apply(&d1);
        assert_eq!(scene.nodes[&cap_id].radii, [20.0; 4]);
        assert_eq!(scene.nodes[&sharp_id].radii, [0.0; 4]);
        assert!(session.press(session.snapshot().header.revision, cap_id, cap_gen, 10));
        let d2 = session.take_and_acknowledge_delta().expect("resize delta");
        assert_ne!(scene.apply(&d2).masks[&cap_id] & MASK_PAINT, 0);
        assert_eq!(scene.nodes[&cap_id].radii, [40.0; 4]);
    }
}

#[test]
fn android_selects_a_palette_for_styled_controls_only_when_needed() {
    let plain = contract::compile(
        r#"component App
  view
    column width="100%" height="100%"
      text "Plain"
"#,
    )
    .unwrap();
    assert!(!exact_core_link::plan_uses_material(&plain));
    assert!(!exact_core_link::plan_uses_android_palette(&plain));
    for (index, style) in std::iter::once(&"progress")
        .chain(exact_schema::BUTTON_STYLES)
        .enumerate()
    {
        let control = if index == 0 {
            "progress".into()
        } else {
            format!(r#"button "Go" buttonStyle="{style}""#)
        };
        let plan = contract::compile(&format!("component App:\n  view:\n    {control}\n")).unwrap();
        let needs = matches!(index, 0 | 2..=4 | 6..=8);
        assert_eq!(
            exact_core_link::plan_uses_android_palette(&plan),
            needs,
            "{control}"
        );
        assert_eq!(
            exact_core_link::plan_uses_android_progress(&plan),
            index == 0
        );
        let refused = exact_android::check_colour_boot_admission(&plan, false, true).is_err();
        assert_eq!(refused, needs, "{control}");
    }
}

#[cfg(all(exact_native, exact_scene_admission, exact_dynamic_colours))]
#[test]
fn button_faces_and_progress_follow_the_scoped_accent() {
    use exact_android::{FixedMeasure, Session};
    use exact_engine_api::{SafeAreaInsets, Viewport};

    let plan = contract::compile(
        r##"component App:
  state on = false
  action flip:
    on = !on
  view:
    column accent-color=(on ? "#fde047" : "#1253a9"):
      button "Flip" press=flip appearance="auto" font-family="inherit" buttonStyle="bordered-prominent" testId="flip"
      button "Plain" press=flip testId="plain"
      button "Save" buttonStyle="filled" disabled=on testId="save"
      button "Red" buttonStyle="filled" color="#ff0000" testId="red"
      button disabled=on buttonStyle="filled" accent-color="#00000085" testId="contrast":
        text "Contrast" color="AccentColorText"
      button "Gray" buttonStyle="gray" height=(on ? 44 : 32) testId="gray"
      button "Border" buttonStyle="bordered" disabled=on testId="border"
      button "Tint" buttonStyle="tinted" testId="tint"
      button "Soft" buttonStyle="bordered-tinted" testId="soft"
      progress direction="rtl" value=(on ? 70 : 30) max=100 testId="bar"
      progress testId="ring"
"##,
    )
    .unwrap();
    let viewport = Viewport {
        width: 390.,
        height: 844.,
        font: 16.,
    };
    let mut session = Session::boot(
        &plan.encode(),
        1,
        viewport,
        SafeAreaInsets::default(),
        FixedMeasure,
    )
    .unwrap();
    use exact_android::dynamic_colours::{MaterialRole, DYNAMIC_PALETTE_WORDS};
    let mut palette = [0xff112233u32 as i32; DYNAMIC_PALETTE_WORDS];
    palette[MaterialRole::Surface as usize] = -1;
    palette[MaterialRole::SecondaryContainer as usize] = 0xff445566u32 as i32;
    palette[MaterialRole::OutlineVariant as usize] = 0xff667788u32 as i32;
    session.set_dynamic_palette(&palette).unwrap();
    let mut scene = wire::Mirror::default();
    for (accent, ink, fraction) in [
        (0xff1253a9, 0xffffffff, 300000),
        (0xfffde047, 0xff000000, 700000),
    ] {
        scene.apply(&session.take_and_acknowledge_delta().unwrap());
        let id = |name| scene.by_test_id(name).unwrap();
        let button = &scene.nodes[&id("flip")];
        assert_eq!(button.background, accent);
        assert_eq!(
            scene.nodes[&id("save")].background == accent,
            fraction == 300000
        );
        assert_eq!(button.text_color, ink);
        assert!(!scene.nodes[&button.children[0]].has_text_color);
        assert_eq!(scene.nodes[&id("plain")].background, 0);
        let bar = &scene.nodes[&id("bar")];
        let ring = &scene.nodes[&id("ring")];
        assert_eq!((bar.kind, ring.kind), (10, 10));
        assert_eq!(bar.ax_value, fraction);
        let red = &scene.nodes[&id("red")];
        let gray = &scene.nodes[&id("gray")];
        let border = &scene.nodes[&id("border")];
        let tint = &scene.nodes[&id("tint")];
        let enabled = fraction == 300000;
        assert_ne!(bar.flags & exact_scene::flag::LAYOUTRTL, 0);
        assert_eq!(red.text_color, 0xffff0000);
        assert_eq!(
            border.border_colors,
            [if enabled { 0xff667788 } else { 0x1f112233 }; 4]
        );
        let caption = scene.nodes[&id("contrast")].children[0];
        assert_eq!(
            scene.nodes[&caption].text_color,
            if enabled { 0xff000000 } else { 0xffffffff }
        );

        assert_eq!(gray.background, 0xff445566);
        assert_eq!(gray.radii, [if enabled { 16. } else { 22. }; 4]);
        assert_eq!(tint.background, accent & 0xffffff | 0x66000000);
        assert_eq!(scene.nodes[&id("soft")].background, tint.background);
        assert_eq!(border.border_widths, [1.; 4]);

        assert_eq!(bar.text_color, accent);
        assert_eq!(ring.text_color, accent);
        assert_eq!(ring.flags & exact_android::FLAG_AX_VALUED, 0);
        if fraction == 300000 {
            assert!(session.press(scene.revision, id("flip"), button.generation, 10));
        }
    }
}
