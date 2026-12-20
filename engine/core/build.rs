//! Copy the kernel schema's named text styles, each at every body size the schema gives,
//! and its per-column font rows.
use exact_schema::metrics;
use std::{env, fmt::Write, fs, path::PathBuf};

fn main() {
    println!("cargo:rustc-check-cfg=cfg(exact_android_canvas)");
    println!("cargo:rustc-check-cfg=cfg(exact_literal_timers)");
    println!("cargo:rustc-check-cfg=cfg(exact_button_metrics)");
    println!("cargo:rustc-check-cfg=cfg(exact_core_product)");
    println!("cargo:rustc-check-cfg=cfg(exact_text_root)");
    println!("cargo:rustc-check-cfg=cfg(exact_markdown_runs)");
    let enabled = |name: &str| env::var_os(format!("CARGO_CFG_EXACT_{name}")).is_some();
    if enabled("APPLE_MARKDOWN") || (enabled("TIER2_TEXT") && !enabled("CORE_PRODUCT")) {
        println!("cargo:rustc-cfg=exact_markdown_runs");
    }
    println!("cargo:rustc-check-cfg=cfg(exact_native)");
    println!("cargo:rustc-check-cfg=cfg(exact_select_control)");
    println!("cargo:rustc-check-cfg=cfg(exact_switch_control)");
    println!("cargo:rustc-check-cfg=cfg(exact_host_appkit)");
    println!("cargo:rustc-check-cfg=cfg(exact_typography)");
    println!("cargo:rustc-check-cfg=cfg(exact_tier2_text)");
    // The names are apart from the rows: a product's literals are read by name, and only
    // a product whose plan names a style links the rows.
    println!("cargo:rustc-check-cfg=cfg(exact_material_type)");
    let bodies = exact_schema::TEXT_STYLE_BODIES;
    let mut out = String::from("const NAMES: &[(&str, &str)] = &[\n");
    for row in exact_schema::TEXT_STYLES {
        writeln!(out, "({:?}, {:?}),", row.name, row.alias).unwrap();
    }
    write!(
        out,
        "];\nconst BODY_COUNT: usize = {};\nstatic BODIES: [f32; BODY_COUNT] = {bodies:?};\nstatic ROWS: [Row; {}] = [\n",
        bodies.len(),
        exact_schema::TEXT_STYLES.len()
    )
    .unwrap();
    for row in exact_schema::TEXT_STYLES {
        let leading = row.leadings.map(|v| v.unwrap_or(0.).to_bits());
        writeln!(
            out,
            "Row {{ sizes: {:?}, ios_pitches: {:?}, weights: {:?}, leading: {:?} }},",
            row.sizes, row.ios_pitches, row.weights, leading
        )
        .unwrap();
    }
    out.push_str("];\nconst HEADING: [u16; 4] = ");
    use metrics::Column::*;
    let metric = metrics::named("-exact-heading-title-weight").unwrap();
    let weights = [Web, Ios, Mac, Neutral].map(|column| match metrics::value(metric, column) {
        exact_schema::MetricValue::Number(v) => v as u16,
        exact_schema::MetricValue::Text("unset") => 0,
        _ => panic!("heading weight must be numeric or unset"),
    });
    writeln!(out, "{weights:?};").unwrap();
    writeln!(
        out,
        "const IOS_COLUMN: usize = {};",
        metrics::column_index(Ios)
    )
    .unwrap();
    let (w, h) = metrics::BUTTON_DEFAULT_SIZE;
    writeln!(
        out,
        "pub(crate) const BUTTON_SIZE: [i32; 2] = [{}, {}];",
        (w * 64.) as i32,
        (h * 64.) as i32
    )
    .unwrap();
    let to_u = |v: f32| (v * 64. + 0.5) as i32;
    let web = |id, fallback| metrics::length_in(id, Web, 16., 16.).unwrap_or(fallback);
    use exact_schema::metric::{MARK_SIZE, RANGE_HEIGHT, SWITCH_HEIGHT, SWITCH_WIDTH};
    let mark = web(MARK_SIZE, 13.);
    let controls = [
        [mark, mark], // Checkbox and radio
        [web(SWITCH_WIDTH, 38.), web(SWITCH_HEIGHT, 22.)],
        [46., 36.], // Select
        [129., web(RANGE_HEIGHT, 16.)],
        [347., 25.],       // File
        [164., 36.],       // Date
        [131.796_88, 36.], // Time
        [247., 36.],       // DateTimeLocal
    ]
    .map(|size| size.map(to_u));
    writeln!(
        out,
        "pub(crate) const CONTROL_SIZES: [[i32; 2]; 8] = {controls:?};"
    )
    .unwrap();
    // The light and dark colour of each inset side, top first, as the kernel paints it:
    // the core writes no border colour, so an inset side is shaded from the same grey.
    let shadowed = (
        metrics::INSET_DEFAULT_SHADOWED_RGBA,
        metrics::INSET_DEFAULT_SHADOWED_RGBA,
    );
    let lit = (metrics::INSET_CURRENT_RGBA, metrics::INSET_CURRENT_RGBA);
    let shades = [shadowed, lit, lit, shadowed];
    writeln!(
        out,
        "pub(crate) const INSET_SHADES: [(u32, u32); 4] = {shades:?};"
    )
    .unwrap();
    let ramps = exact_schema::LENGTH_RAMPS;
    assert!(ramps.len() <= 256);
    writeln!(out, "const LENGTHS: &[[f32; BODY_COUNT]] = &[").unwrap();
    for (_, sizes) in ramps {
        writeln!(out, "{sizes:?},").unwrap();
    }
    out.push_str("];\n");
    // Material font size and line height in sp. One Android conversion per distinct value.
    let mut sp = Vec::new();
    let mut roles = Vec::new();
    for row in exact_schema::TEXT_STYLES {
        let (size, pitch) = match row.name {
            "large-title" => (36, 44),
            "title1" => (28, 36),
            "title2" => (24, 32),
            "title3" => (22, 28),
            "headline" | "body" | "callout" => (16, 24),
            "subheadline" => (14, 20),
            "footnote" | "caption1" => (12, 16),
            "caption2" => (11, 16),
            name => panic!("missing Material type for {name}"),
        };
        roles.push((size, pitch));
        sp.extend([size, pitch]);
    }
    sp.sort_unstable();
    sp.dedup();
    let index = |n| sp.binary_search(&n).unwrap();
    let rows: Vec<_> = roles.iter().map(|&(s, h)| (index(s), index(h))).collect();
    writeln!(out, "pub const MATERIAL_SP: [u8; {}] = {sp:?};", sp.len()).unwrap();
    writeln!(
        out,
        "#[cfg(any(test, exact_material_type))] const MATERIAL: &[(usize, usize)] = &{rows:?};"
    )
    .unwrap();
    writeln!(
        out,
        "#[cfg(any(test, exact_material_type))] const BODY_SP: usize = {};",
        index(16)
    )
    .unwrap();
    let dest = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(dest.join("fonts.rs"), out).unwrap();
}
