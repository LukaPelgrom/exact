use super::Module;
use std::collections::BTreeSet;
use std::str::SplitWhitespace;

/// Each line pairs a marker in the assembled shader with its source and any files
/// that assemble it. A marker must survive comment removal and effect namespacing.
const PIECES: &str = "\
time: vec4u, | render-core/src/time.rs
fn sdf_box( | 2d/src/shader.rs 2d/src/shapes.rs
let digit = (in.meta_word | 2d/src/shader.rs 2d/src/numbers.rs
var text_atlas: | 2d/src/shader.rs 2d/src/text.rs
fn pixel_parallax( | 2d/src/shader.rs 2d/src/pixel.rs
if (kind == 13u) | 2d/src/layers.rs 2d/src/pictures.rs
fn particle_vertex( | 2d/src/particles.rs fx/src/lib.rs fx/src/definition.rs fx/src/minify.rs core/src/sampling.rs
const LIT_CASCADES | 3d/src/cascade.rs
fn lit_filtered( | 3d/src/shadow.wgsl
fn lit_sun_matrix( | 3d/src/shadow_high.wgsl
fn lit_ign( | 3d/src/shadow_high_core.wgsl 3d/src/shadow_quality.rs
fn lit_local( | 3d/src/clusters.wgsl 3d/src/lamps.rs
fn lit_local_shadow( | 3d/src/local_shadows.wgsl 3d/src/local_shadows.rs
fn lit_pane( | 3d/src/pane.wgsl 3d/src/panes.rs
fn model_material( | 3d/src/model.wgsl 3d/src/model_draw.rs
fn model_texel( | 3d/src/model_sampling.wgsl
let mip_s = | 3d/src/models.rs
fn animated_deform( | 3d/src/animate.wgsl 3d/src/animate_draw.rs
fn socket_row( | 3d/src/sockets.wgsl 3d/src/socket_draw.rs
fn lit_glow( | 3d/src/glow.rs core/src/sampling.rs
fn lit_ibl_decode( | 3d/src/ibl.wgsl 3d/src/ibl.rs
fn lit_bounce( | 3d/src/bounce.wgsl 3d/src/bounce.rs
const LIT_CLOUD_SHADOW | 3d/src/cloud_shadow.rs
fn fx_tick( | 3d/src/effects.wgsl 3d/src/effects.rs
fn fx_bayer( | 3d/src/dither_depth.wgsl
fn fx_translucency( | 3d/src/translucency.wgsl
fn fx_timber( | 3d/src/timber.wgsl
let pat_scale = | 3d/src/patterns/apply.wgsl
struct FxPatternSample | 3d/src/patterns/sample.wgsl
if (pat < 8u) { | 3d/src/patterns/project.wgsl
vec2f(uv.x * 0.95, uv.y * 1.9) | 3d/src/patterns/stone.wgsl
vec2f(uv.x * 1.45, uv.y * 3.8) | 3d/src/patterns/brick.wgsl
vec2f(uv.x * 0.65, uv.y * 3.4) | 3d/src/patterns/planks.wgsl
vec2f(uv.x * 2.2, uv.y * 2.8) | 3d/src/patterns/shingles.wgsl
fx_fbm2(uv * 2.4) | 3d/src/patterns/stucco.wgsl
var nearest_v = | 3d/src/patterns/cobble.wgsl
fx_fbm2(uv * 0.28) | 3d/src/patterns/grass.wgsl
if (pat == 8u) { | 3d/src/patterns/water.wgsl
var post_extra_0 | post/src/lib.rs post/src/steps.rs
let edge = smoothstep(p[1].x | post/src/builtins.rs
var c = clamp(colour.rgb | post/src/builtins.rs
let r = colour.rgb / | post/src/builtins.rs
depth.w > p[2].x | post/src/builtins.rs
agx_contrast( | post/src/agx.rs
fn bloom_extract( | post/src/bloom.wgsl post/src/bloom.rs
fn ao_eval( | post/src/ao.wgsl post/src/ao.rs
fn cs_eval( | post/src/contact_shadows.wgsl post/src/contact_shadows.rs
aerial_hg( | post/src/aerial.wgsl post/src/aerial.rs
fn post_world_at( | post/src/world.wgsl
fn post_world_ray( | post/src/world_ray.wgsl
fn post_world_camera( | post/src/bilateral.wgsl
fn upscale( | post/src/scale.wgsl post/src/scale.rs";

fn pieces(table: &str) -> impl Iterator<Item = (&str, SplitWhitespace<'_>)> {
    table.lines().map(|line| {
        let (marker, files) = line.split_once(" | ").unwrap();
        (marker, files.split_whitespace())
    })
}

fn base(renderer: &str) -> &'static [&'static str] {
    match renderer {
        "meshes" => &["mesh/src/lib.rs"],
        "post" => &[
            "post/src/lib.rs",
            "post/src/post.wgsl",
            "render-core/src/snippet.rs",
        ],
        "particles3d" => &[
            "3d/src/particles.rs",
            "3d/src/particles.wgsl",
            "3d/src/text.rs",
        ],
        "sprites" => &["2d/src/lib.rs", "2d/src/shader.rs"],
        "tiles" => &["2d/src/lib.rs", "2d/src/shader.rs", "tiles/src/picture.rs"],
        "solids" => &["3d/src/producer.rs", "3d/src/lit.wgsl", "3d/src/text.rs"],
        "screen_hud" => &["2d/src/hud.rs"],
        other => panic!("identify shader sources for {other}"),
    }
}

/// Paths below game/ that supply the WGSL or assemble the selected pieces.
pub fn paths(m: &Module) -> BTreeSet<&'static str> {
    if m.renderers.contains("pixel-clear") {
        return BTreeSet::from(["render-core/src/pixel.rs"]);
    }
    let mut paths = BTreeSet::from(["render-core/src/shader.rs", "math/src/mix.rs"]);
    for name in &m.renderers {
        paths.extend(base(name));
    }
    for (marker, files) in pieces(PIECES) {
        if m.text.contains(marker) {
            paths.extend(files);
        }
    }
    paths
}

fn held(table: &str) -> Result<(), String> {
    let game = std::path::Path::new("../..");
    let mut named = ["solids", "particles3d", "post"]
        .into_iter()
        .flat_map(base)
        .copied()
        .collect::<BTreeSet<_>>();
    for (text, mut files) in pieces(table) {
        let file = files.next().unwrap();
        let source =
            std::fs::read_to_string(game.join(file)).map_err(|e| format!("{file}: {e}"))?;
        if !source.contains(text) {
            return Err(format!(
                "{file} does not hold `{text}`; fix: name text it adds"
            ));
        }
        named.insert(file);
        for other in files {
            if !game.join(other).is_file() {
                return Err(format!("missing {other}; fix: update PIECES for `{text}`"));
            }
            named.insert(other);
        }
    }
    for dir in ["3d", "post"] {
        for path in super::axes::source_files(dir, "wgsl") {
            let file = path
                .strip_prefix(game)
                .unwrap()
                .to_str()
                .unwrap()
                .replace('\\', "/");
            if !named.contains(file.as_str()) {
                return Err(format!("no piece names {file}; fix: add it to PIECES"));
            }
            let source = std::fs::read_to_string(path).unwrap();
            for (text, mut files) in pieces(table) {
                if source.contains(text) && files.next() != Some(file.as_str()) {
                    return Err(format!(
                        "{file} holds another piece's `{text}`; fix: choose unique text"
                    ));
                }
            }
        }
    }
    Ok(())
}

#[test]
fn the_pieces_hold_the_engine_s_shader_files() {
    held(PIECES).unwrap();
    assert_eq!(
        held(&PIECES.replace("fn ao_eval(", "fn _ao_world(")).unwrap_err(),
        "post/src/ao.wgsl does not hold `fn _ao_world(`; fix: name text it adds"
    );
    assert_eq!(
        held(&PIECES.replace("if (pat < 8u) { | 3d/src/patterns/project.wgsl\n", "")).unwrap_err(),
        "no piece names 3d/src/patterns/project.wgsl; fix: add it to PIECES"
    );
    let missing = PIECES.replace("post/src/ao.rs", "post/src/missing.rs");
    assert!(held(&missing).unwrap_err().contains("post/src/missing.rs"));
    let shared = held(&PIECES.replace("fn fx_tick(", "fx_noise2(")).unwrap_err();
    assert!(
        shared.contains("holds another piece's `fx_noise2(`"),
        "{shared}"
    );
}

fn registered(case: &str, producer: impl exact_game_render_core::Producer) -> Module {
    let mut renderer = exact_game_render_core::Renderer::new(Default::default(), 1, 1);
    renderer.add(producer);
    let mut shaders = renderer.shaders();
    assert_eq!(shaders.len(), 1);
    let shader = shaders.pop().unwrap();
    Module {
        text: shader.text,
        renderers: [shader.name.into()].into(),
        cases: [case.into()].into(),
        games: Default::default(),
        variants: Default::default(),
    }
}

#[test]
fn local_shadow_sources_are_independent_of_case_names() {
    use exact_game_3d::{LocalShadows, Shape, Solids};

    let plane = || {
        let mut solids = Solids::new();
        solids.shape(Shape::plane(1., 1.));
        solids
    };
    let mut solids = plane();
    solids.lamps();
    solids.local_shadows(
        LocalShadows::new()
            .atlas_size(256)
            .tile_size(64)
            .max_tiles(8),
    );
    let case = "solids-local-shadows-c0";
    let mut module = registered(case, solids);
    let named = paths(&module);
    module.cases = ["starter-3d".into()].into();
    assert_eq!(named, paths(&module));
    let plain = paths(&registered(case, plane()));
    assert_eq!(
        named.difference(&plain).copied().collect::<Vec<_>>(),
        [
            "3d/src/clusters.wgsl",
            "3d/src/lamps.rs",
            "3d/src/local_shadows.rs",
            "3d/src/local_shadows.wgsl"
        ]
    );
}

#[test]
fn sprite_sources_follow_the_shader() {
    use exact_game_2d::{PixelArt, Sprites};

    let sprites = Sprites::without_atlas()
        .shapes()
        .numbers()
        .text()
        .pixel_art(PixelArt::new([4; 2]));
    let files = paths(&registered("sprites-mixed", sprites));
    let plain = paths(&registered("easel", Sprites::without_atlas()));
    assert_eq!(
        files.difference(&plain).copied().collect::<Vec<_>>(),
        [
            "2d/src/numbers.rs",
            "2d/src/pixel.rs",
            "2d/src/shapes.rs",
            "2d/src/text.rs"
        ]
    );
    let hud = paths(&registered("sprites-screen-hud", Sprites::screen_hud()));
    assert!(hud.contains("2d/src/hud.rs"));
}

#[test]
fn post_sources_include_inline_and_multipass_effects() {
    use exact_game_post::{AmbientOcclusion, Post, ToneMap};

    let post = paths(&registered(
        "post",
        Post::new().effect::<ToneMap>().effect::<AmbientOcclusion>(),
    ));
    assert!(post.contains("post/src/ao.wgsl"));
    assert!(post.contains("post/src/builtins.rs"));
    assert!(!post.contains("post/src/bloom.wgsl"));
}
