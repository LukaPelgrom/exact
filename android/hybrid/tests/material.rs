//! Hostless integration & contract tests for Liquid Glass & materials (`backgroundMaterial`,
//! `glassGroup`, `glassInteractive`, `-exact-glass-tint`, `buttonStyle="glass"`, `Table::Material`,
//! Android translucent + hairline fallback, and dynamic state transitions).

#[cfg(exact_native)]
mod material_tests {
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

    /// Decode `(bg_argb, border_top, border_color_top_argb, radii)` for every node with `MASK_PAINT`.
    fn decode_paint_with_radii(delta: &[u8]) -> HashMap<u32, (u32, f32, u32, [f32; 4])> {
        let mut at = 0usize;
        let u8_at = |b: &[u8], i: &mut usize| -> u8 {
            let v = b[*i];
            *i += 1;
            v
        };
        let u32_at = |b: &[u8], i: &mut usize| -> u32 {
            let v = u32::from_le_bytes(b[*i..*i + 4].try_into().unwrap());
            *i += 4;
            v
        };
        let f32_at = |b: &[u8], i: &mut usize| -> f32 {
            let v = f32::from_le_bytes(b[*i..*i + 4].try_into().unwrap());
            *i += 4;
            v
        };
        let skip_ids = |b: &[u8], i: &mut usize| {
            let n = u32_at(b, i) as usize;
            *i += n * 4;
        };
        let skip_str = |b: &[u8], i: &mut usize| {
            let n = u32_at(b, i) as usize;
            *i += n;
        };

        at += 8 + 4 + 1; // revision, generation, whole
        skip_ids(delta, &mut at); // roots
        skip_ids(delta, &mut at); // removed
        skip_ids(delta, &mut at); // renewed
        let count = u32_at(delta, &mut at) as usize;
        let mut out = HashMap::new();
        for _ in 0..count {
            let id = u32_at(delta, &mut at);
            let mask = u8_at(delta, &mut at);
            if mask & (1 << 0) != 0 {
                at += 4 + 1 + 1 + 4 + 4 + 16 + 1;
            }
            if mask & (1 << 1) != 0 {
                let bg = u32_at(delta, &mut at);
                let bt = f32_at(delta, &mut at);
                at += 12; // right, bottom, left
                let bc_top = u32_at(delta, &mut at);
                at += 12; // other border colors
                let radii = [
                    f32_at(delta, &mut at),
                    f32_at(delta, &mut at),
                    f32_at(delta, &mut at),
                    f32_at(delta, &mut at),
                ];
                out.insert(id, (bg, bt, bc_top, radii));
            }
            if mask & (1 << 2) != 0 {
                at += 4 + 4 + 2 + 4 + 1 + 1 + 4 + 1 + 2;
            }
            if mask & (1 << 3) != 0 {
                at += 1 + 16;
            }
            if mask & (1 << 4) != 0 {
                at += 16;
            }
            if mask & (1 << 5) != 0 {
                skip_ids(delta, &mut at);
            }
            if mask & (1 << 6) != 0 {
                skip_str(delta, &mut at);
            }
            if mask & (1 << 7) != 0 {
                skip_str(delta, &mut at); // label
                skip_str(delta, &mut at); // test_id
                skip_str(delta, &mut at); // image
                skip_str(delta, &mut at); // placeholder
                at += match u8_at(delta, &mut at) {
                    0 => 0,
                    1 | 2 => 8,
                    3 | 7 => 24,
                    4 | 5 => 16,
                    6 => 32,
                    tag => panic!("unexpected field_hints tag {tag}"),
                };
            }
        }
        out
    }

    fn decode_paint_rows(delta: &[u8]) -> HashMap<u32, (u32, f32, u32)> {
        decode_paint_with_radii(delta)
            .into_iter()
            .map(|(id, (bg, bt, bc, _))| (id, (bg, bt, bc)))
            .collect()
    }

    fn decode_text_colors(delta: &[u8]) -> HashMap<u32, u32> {
        let mut at = 0usize;
        let u8_at = |b: &[u8], i: &mut usize| -> u8 {
            let v = b[*i];
            *i += 1;
            v
        };
        let u32_at = |b: &[u8], i: &mut usize| -> u32 {
            let v = u32::from_le_bytes(b[*i..*i + 4].try_into().unwrap());
            *i += 4;
            v
        };
        let skip_ids = |b: &[u8], i: &mut usize| {
            let n = u32_at(b, i) as usize;
            *i += n * 4;
        };
        let skip_str = |b: &[u8], i: &mut usize| {
            let n = u32_at(b, i) as usize;
            *i += n;
        };

        at += 8 + 4 + 1;
        skip_ids(delta, &mut at);
        skip_ids(delta, &mut at);
        skip_ids(delta, &mut at);
        let count = u32_at(delta, &mut at) as usize;
        let mut out = HashMap::new();
        for _ in 0..count {
            let id = u32_at(delta, &mut at);
            let mask = u8_at(delta, &mut at);
            if mask & (1 << 0) != 0 {
                at += 4 + 1 + 1 + 4 + 4 + 16 + 1;
            }
            if mask & (1 << 1) != 0 {
                at += 4 + 16 + 16 + 16;
            }
            if mask & (1 << 2) != 0 {
                let color = u32_at(delta, &mut at);
                at += 4 + 2 + 4; // font_size, font_weight, line_height
                let align_byte = u8_at(delta, &mut at);
                let flags_byte = u8_at(delta, &mut at);
                at += 4 + 1 + 2; // opacity, object_fit, font_family
                if (flags_byte & 0xC0) == 0x80 {
                    at += 4; // multiline max_lines
                }
                if (align_byte & 0x80) != 0 {
                    at += 4; // spacing
                }
                out.insert(id, color);
            }
            if mask & (1 << 3) != 0 {
                at += 1 + 16;
            }
            if mask & (1 << 4) != 0 {
                at += 16;
            }
            if mask & (1 << 5) != 0 {
                skip_ids(delta, &mut at);
            }
            if mask & (1 << 6) != 0 {
                skip_str(delta, &mut at);
            }
            if mask & (1 << 7) != 0 {
                skip_str(delta, &mut at);
                skip_str(delta, &mut at);
                skip_str(delta, &mut at);
                skip_str(delta, &mut at);
                at += match u8_at(delta, &mut at) {
                    0 => 0,
                    1 | 2 => 8,
                    3 | 7 => 24,
                    4 | 5 => 16,
                    6 => 32,
                    tag => panic!("unexpected field_hints tag {tag}"),
                };
            }
        }
        out
    }

    fn find_text_node_id(session: &Session, needle: &str) -> u32 {
        for id in session.snapshot().all_reading_order() {
            if session
                .snapshot()
                .item(id)
                .is_some_and(|it| it.node.kind == exact_scene::Kind::Text as u32)
                && session
                    .snapshot()
                    .row::<exact_scene::Text>(id)
                    .map(|(_, s)| s.as_str())
                    == Some(needle)
            {
                return id;
            }
        }
        panic!("text node '{needle}' not found")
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
        let paint1 = decode_paint_rows(&d1);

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
        let paint2 = decode_paint_rows(&d2);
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
        let paint3 = decode_paint_rows(&d3);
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
        let paint4 = decode_paint_rows(&d4);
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
        let paint1 = decode_paint_rows(&d1);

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
        let paint2 = decode_paint_rows(&d2);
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
            let paint_accent = decode_paint_rows(&d_accent);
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
        let paint3 = decode_paint_rows(&d3);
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
        assert_eq!(exact_core_plan::vocab::MATERIALS.len(), 36);
        assert_eq!(exact_core_plan::vocab::MATERIALS[15], "regular");
        assert_eq!(exact_core_plan::vocab::MATERIALS[20], "glass");
        assert_eq!(exact_core_plan::vocab::MATERIALS[21], "glass-clear");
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
        let r1 = decode_paint_with_radii(&d1);
        assert_eq!(r1[&cap_id].3, [20.0; 4]);
        assert_eq!(r1[&sharp_id].3, [0.0; 4]);
        assert!(session.press(session.snapshot().header.revision, cap_id, cap_gen, 10));
        let d2 = session.take_and_acknowledge_delta().expect("resize delta");
        let r2 = decode_paint_with_radii(&d2);
        assert_eq!(r2[&cap_id].3, [40.0; 4]);
    }

    #[test]
    fn low_alpha_glaze_over_glass_material_composites_opaque_elevated_surface() {
        const APP: &str = r##"
component App
  view
    column width="100%" height="100%"
      row backgroundMaterial="glass" background-color="rgba(255, 255, 255, 0.04)" width=180 height=56
        text "GlazedPill"
"##;
        let mut session = Session::boot(
            &compile_plan(APP),
            1,
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
        )
        .expect("boot");
        assert!(session.set_dark(true));
        let delta = session.take_and_acknowledge_delta().expect("delta");
        let paint = decode_paint_rows(&delta);
        let (pill_id, _) = find_by_text(&session, "GlazedPill");
        let (bg_argb, bt, bc) = paint[&pill_id];
        let alpha = bg_argb >> 24;
        assert!(
            alpha >= 0xF0,
            "low-alpha glaze over glass must composite onto an opaque-elevated surface, got 0x{bg_argb:08X}"
        );
        assert!((bt - 0.5).abs() < 0.01, "glazed glass keeps 0.5pt hairline border");
        assert_eq!(bc, 0x2EFF_FFFF);
    }

    #[test]
    fn prominent_button_uses_contrasting_caption_ink_and_updates_on_style_disabled_and_accent() {
        const APP: &str = r##"
component App
  state active = true
  state locked = false
  state brightAccent = false
  action toggleActive
    active = !active
  action toggleLocked
    locked = !locked
  action toggleAccent
    brightAccent = !brightAccent
  view
    column width="100%" height="100%" color="light-dark(#15161A, #F7F7FA)"
      button press=toggleActive buttonStyle=(active ? "prominent-glass" : "glass")
        text "PrimaryAction"
      button press=toggleLocked disabled=locked buttonStyle="prominent-glass"
        text "SubmitAction"
      button press=toggleLocked buttonStyle="glass"
        text "ToggleLock"
      button press=toggleAccent buttonStyle="prominent-glass" accent-color=(brightAccent ? "#FFD60A" : "#245C46")
        text "AccentedAction"
      button press=toggleActive buttonStyle="prominent-glass"
        text "CustomInk" color="#FFE066"
"##;
        let mut session = Session::boot(
            &compile_plan(APP),
            1,
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
        )
        .expect("boot prominent ink test");
        let d1 = session.take_and_acknowledge_delta().expect("initial delta");
        let colors1 = decode_text_colors(&d1);
        let paint1 = decode_paint_rows(&d1);

        let primary_txt = find_text_node_id(&session, "PrimaryAction");
        let submit_txt = find_text_node_id(&session, "SubmitAction");
        let toggle_lock_txt = find_text_node_id(&session, "ToggleLock");
        let accented_txt = find_text_node_id(&session, "AccentedAction");
        let custom_txt = find_text_node_id(&session, "CustomInk");

        let (primary_btn, primary_gen) = find_by_text(&session, "PrimaryAction");
        let (submit_btn, _) = find_by_text(&session, "SubmitAction");
        let (toggle_lock_btn, toggle_lock_gen) = find_by_text(&session, "ToggleLock");
        let (accented_btn, accented_gen) = find_by_text(&session, "AccentedAction");

        // In light mode, prominent-glass labels must render white over saturated accent fill,
        // while ordinary glass keeps dark on-surface ink and explicit author colors stay untouched.
        assert_eq!(
            colors1[&primary_txt], 0xFFFF_FFFF,
            "enabled prominent-glass label must use white ink in light mode"
        );
        assert_eq!(colors1[&submit_txt], 0xFFFF_FFFF);
        assert_ne!(
            colors1[&toggle_lock_txt], 0xFFFF_FFFF,
            "ordinary glass button must keep dark on-surface ink in light mode"
        );
        assert_eq!(
            colors1[&custom_txt], 0xFFFF_E066,
            "explicit author text color inside prominent-glass must be preserved"
        );
        // Dark green accent-color (#245C46) tints prominent-glass fill and uses white ink.
        assert_eq!(paint1[&accented_btn].0, 0xFF24_5C46);
        assert_eq!(colors1[&accented_txt], 0xFFFF_FFFF);

        // Switching prominent-glass -> glass incrementally updates caption ink back to dark.
        assert!(session.press(session.snapshot().header.revision, primary_btn, primary_gen, 10));
        let d2 = session.take_and_acknowledge_delta().expect("style delta");
        let colors2 = decode_text_colors(&d2);
        assert_ne!(
            colors2.get(&primary_txt).copied(),
            Some(0xFFFF_FFFF),
            "downgrading prominent-glass to glass must incrementally restore dark ink"
        );
        assert!(
            colors2.contains_key(&primary_txt),
            "buttonStyle change must invalidate child text style in incremental delta"
        );

        // Disabling a prominent-glass button transitions to neutral 12% container + on-surface ink.
        assert!(session.press(
            session.snapshot().header.revision,
            toggle_lock_btn,
            toggle_lock_gen,
            20
        ));
        let d3 = session.take_and_acknowledge_delta().expect("disabled delta");
        let paint3 = decode_paint_rows(&d3);
        let colors3 = decode_text_colors(&d3);
        assert_eq!(
            paint3[&submit_btn].0, 0x1F1C_1B1F,
            "disabled default prominent-glass button uses 12% neutral Material container"
        );
        assert_ne!(
            colors3.get(&submit_txt).copied(),
            Some(0xFFFF_FFFF),
            "disabled default prominent-glass label must fall back to on-surface ink"
        );

        // Switching accent-color to bright yellow (#FFD60A) flips prominent ink to black.
        assert!(session.press(
            session.snapshot().header.revision,
            accented_btn,
            accented_gen,
            30
        ));
        let d4 = session.take_and_acknowledge_delta().expect("accent delta");
        let paint4 = decode_paint_rows(&d4);
        let colors4 = decode_text_colors(&d4);
        assert_eq!(paint4[&accented_btn].0, 0xFFFF_D60A);
        assert_eq!(
            colors4.get(&accented_txt).copied(),
            Some(0xFF00_0000),
            "bright yellow prominent fill must select black ink for contrast"
        );
    }
}

#[test]
fn non_material_plan_has_plan_uses_material_false() {
    let plain = contract::compile(
        r#"component App
  view
    column width="100%" height="100%"
      text "Plain"
"#,
    )
    .unwrap();
    assert!(!exact_core_link::plan_uses_material(&plain));
}
