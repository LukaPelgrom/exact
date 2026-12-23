//! 2D from the catalogue on baked pictures (LLP 1183.006 §3): law 8, overlapping
//! translucent sprites A, B, A in one order across two layers, the two arrays,
//! and an array and the computed atlas, and still once a sprite's binding
//! changes between frames and once an array's last sprite is gone, by the look
//! report and by the adapter's pictures, each refusing its seed; law 8a's border, no neighbour's texel
//! at a linear rectangle's edge at two magnifications and under a rotation; law
//! 9, a frame past its sheet drawn as the placeholder; and a tile atlas and a
//! glyph set from files drawn as from their bytes. Each with the seed it
//! refuses. The pictures are read back from this machine's adapter; a check
//! that needs one says it was not run where there is none.

use exact_game_2d::{Atlas, Blend, GlyphSet, Order, Sprite, Sprites};
use exact_game_asset::{assets, Picture, Rectangle, Shelf};
use exact_game_asset_bake::{bake_dir, png, Seeds};
use exact_game_core::authoring::describe;
use exact_game_core::math::{Pose, Quat, Vec2, Vec3};
use exact_game_core::{
    components, Camera, Data, Game, Identity, Input, Lens, Present, Read, Registration, Settings,
    Transform, ViewTick, World,
};
use exact_game_native::{Display, Gpu, Shown, Start, VIEW};
use exact_game_render_core::Renderer;
use std::path::{Path, PathBuf};

mod support;

assets! {
    RED: Picture = "red.png";
    GREEN: Picture = "green.png";
    LINEAR: Picture = "linear.png";
    LEFT: Rectangle = "edge.png#left";
    SHEET: Picture = "sheet.png";
}

const PICTURES: [Picture; 3] = [RED, GREEN, LINEAR];
const RGBA_RED: [u8; 4] = [255, 0, 0, 255];
const RGBA_GREEN: [u8; 4] = [0, 255, 0, 255];
const SIDE: u32 = 64;

/// What a run shows: three cards ordered A, B, A by key (each a computed
/// atlas's cell, `[0, i]`, or a picture, `[1, i]`); four cards whose second
/// shows `to` from the first tick and whose fourth is gone from the second;
/// the left rectangle of a linear picture whose right neighbour is green,
/// `size` units wide and turned by `turn`; or frame `frame` of a sheet of two.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
enum Scene {
    Stack { a: [u8; 2], b: [u8; 2] },
    Moves { cards: [[u8; 2]; 4], to: [u8; 2] },
    Edge { size: f32, turn: f32 },
    Frame { frame: u32 },
}

impl Default for Scene {
    fn default() -> Scene {
        Scene::Frame { frame: 0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Shown2 {
    scene: Scene,
    key: i32,
}

components! { saved: [Shown2], }

struct Laws;

impl Game for Laws {
    type Args = Scene;
    fn registration() -> Registration {
        let registration = Registration::new()
            .list(list())
            .list(exact_game_2d::list())
            .list(exact_game_render_core::list());
        exact_game_asset::register(registration)
    }
    fn setup(w: &mut World, scene: &Scene) {
        let at = |x: f32, turn: f32| {
            let rotation = Quat::from_axis_angle(Vec3::new(0.0, 0.0, 1.0), turn);
            let translation = Vec3::new(x, 0.0, 0.0);
            Transform(Pose {
                translation,
                rotation,
                ..Pose::IDENTITY
            })
        };
        match *scene {
            Scene::Stack { a, b } => {
                for (key, card) in [a, b, a].into_iter().enumerate() {
                    let scene = Scene::Stack { a: card, b: card };
                    let shown = Shown2 {
                        scene,
                        key: key as i32,
                    };
                    w.spawn((shown, at(key as f32 * 0.5, 0.0)));
                }
            }
            Scene::Moves { cards, .. } => {
                for (key, card) in cards.into_iter().enumerate() {
                    let scene = Scene::Stack { a: card, b: card };
                    let shown = Shown2 {
                        scene,
                        key: key as i32,
                    };
                    w.spawn((shown, at(key as f32 * 0.5, 0.0)));
                }
            }
            Scene::Edge { turn, .. } => drop(w.spawn((
                Shown2 {
                    scene: *scene,
                    key: 0,
                },
                at(0.0, turn),
            ))),
            Scene::Frame { .. } => drop(w.spawn((
                Shown2 {
                    scene: *scene,
                    key: 0,
                },
                at(0.0, 0.0),
            ))),
        }
    }
    fn tick(w: &mut World, _: &Input, scene: &Scene) {
        let Scene::Moves { to, .. } = *scene else {
            return;
        };
        let t = w.tick().0;
        let cards: Vec<_> = w
            .query::<&Shown2>()
            .iter()
            .map(|(e, s)| (e, s.key))
            .collect();
        for (e, key) in cards {
            match (t, key) {
                (0, 1) => w.require_mut::<Shown2>(e).scene = Scene::Stack { a: to, b: to },
                (1, 3) => drop(w.despawn(e)),
                _ => {}
            }
        }
    }
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Shown2>(w, |_, shown, out| {
            let sprite = match shown.scene {
                Scene::Stack { a: [0, i], .. } => Sprite::cell(i.into(), Vec2::ONE),
                Scene::Stack { a: [_, i], .. } => Sprite::of(PICTURES[usize::from(i)]),
                Scene::Edge { size, .. } => Sprite::of(LEFT).size(Vec2::splat(size)),
                Scene::Frame { frame } => Sprite::of(SHEET).frame(frame),
                Scene::Moves { .. } => unreachable!("a card shows a stack's"),
            };
            let sprite = match shown.scene {
                Scene::Stack { .. } => {
                    let tint = [255, 255, 255, 160];
                    let order = Order::Key(shown.key);
                    sprite
                        .size(Vec2::splat(4.0))
                        .tint(tint)
                        .blend(Blend::Alpha)
                        .order(order)
                }
                Scene::Frame { .. } => sprite.size(Vec2::splat(4.0)),
                Scene::Edge { .. } | Scene::Moves { .. } => sprite,
            };
            out.look(sprite);
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(16.0)));
    }
}

const IDENTITY: Identity = Identity {
    logic: 0x6c61_7773,
    content: 0,
};

/// A PNG of `rgba` pixels, its rows unfiltered in stored deflate blocks.
fn png(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
    use exact_game_asset_bake::{inflate::adler32, png::crc32};
    let raw: Vec<u8> = (rgba.chunks(w as usize * 4))
        .flat_map(|r| [&[0][..], r].concat())
        .collect();
    let mut z = vec![0x78, 0x01];
    let blocks = raw.chunks(65_535).collect::<Vec<_>>();
    for (i, b) in blocks.iter().enumerate() {
        let n = b.len() as u16;
        z.push(u8::from(i + 1 == blocks.len()));
        z.extend(n.to_le_bytes().into_iter().chain((!n).to_le_bytes()));
        z.extend_from_slice(b);
    }
    z.extend(adler32(&raw).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let header = [&w.to_be_bytes()[..], &h.to_be_bytes(), &[8, 6, 0, 0, 0]].concat();
    for (kind, data) in [(&b"IHDR"[..], header), (b"IDAT", z), (b"IEND", vec![])] {
        out.extend((data.len() as u32).to_be_bytes());
        out.extend(kind);
        out.extend(&data);
        out.extend(crc32(&[kind, &data]).to_be_bytes());
    }
    out
}

fn flat(colour: [u8; 4], w: u32, h: u32) -> Vec<u8> {
    colour.repeat((w * h) as usize)
}

/// The laws' pictures, baked under `seeds` into a directory of `tag`'s: a red
/// and a green picture each filling a layer of the nearest array, a green one
/// in the linear array, a linear picture of a red rectangle beside a green
/// one, and a sheet of two frames.
fn baked(tag: &str, seeds: Seeds) -> PathBuf {
    let root = std::env::temp_dir().join(format!("easel-laws-{}-{tag}", std::process::id()));
    let (assets, out) = (root.join("assets"), root.join("out"));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&assets).expect("a directory");
    let edge: Vec<u8> = (0..16 * 8)
        .flat_map(|i| [RGBA_RED, RGBA_GREEN][usize::from(i % 16 >= 8)])
        .collect();
    let files: [(&str, Vec<u8>); 10] = [
        ("manifest", b"layer 32\nfilter nearest\n".to_vec()),
        ("red.png", png(32, 32, &flat(RGBA_RED, 32, 32))),
        ("green.png", png(32, 32, &flat(RGBA_GREEN, 32, 32))),
        ("linear.png", png(30, 30, &flat(RGBA_GREEN, 30, 30))),
        ("linear.png.import", b"filter linear\n".to_vec()),
        ("edge.png", png(16, 8, &edge)),
        (
            "edge.png.import",
            b"filter linear\nrect \"left\" 0 0 8 8\nrect \"right\" 8 0 8 8\n".to_vec(),
        ),
        ("sheet.png", png(16, 8, &edge)),
        ("sheet.png.import", b"grid 2 1\n".to_vec()),
        ("unused", vec![]),
    ];
    for (name, bytes) in files.iter().filter(|f| f.0 != "unused") {
        std::fs::write(assets.join(name), bytes).expect("a file");
    }
    let mut d = describe::<Laws, ()>().expect("a description");
    d.declare(ASSETS);
    let done = bake_dir(&assets, &out, d.assets, vec![], d.hz, seeds);
    done.unwrap_or_else(|e| panic!("{e:?}"));
    out
}

fn sprites(shelf: &Shelf) -> Sprites {
    Sprites::new(Atlas::flat(8, 2, &[RGBA_RED, RGBA_GREEN])).pictures(shelf)
}

fn plain(renderer: &mut Renderer, shelf: &Shelf) {
    renderer.add(sprites(shelf));
}

/// The seed of law 8: sprites drawn as one batch a binding.
#[cfg(debug_assertions)]
fn batched(renderer: &mut Renderer, shelf: &Shelf) {
    let mut s = sprites(shelf);
    s.inject(exact_game_2d::Fault2d::BatchPerBinding);
    renderer.add(s);
}

/// The seed of law 9: a frame found past its sheet's last row.
#[cfg(debug_assertions)]
fn unchecked(renderer: &mut Renderer, shelf: &Shelf) {
    shelf.seed(exact_game_asset::record::ReadSeed::FrameUnchecked);
    renderer.add(sprites(shelf));
}

type Add = fn(&mut Renderer, &Shelf);

/// A session of `scene` drawn by `add` from `baked`, arrived.
fn session(baked: &Path, scene: Scene, add: Add) -> exact_game_session::Session {
    let start = Start::<Laws>::new(IDENTITY, scene).pictures(baked, add);
    let mut session = start.session(None).expect("a session");
    session.attach(VIEW, [SIDE as f32; 2], 1.0).expect("a view");
    session
}

/// What the look report says is drawn after `ticks`, in its order: each
/// sprite's colour, as tinted, or, with `tints`, its tint alone.
fn seen_after(baked: &Path, scene: Scene, add: Add, tints: bool, ticks: u64) -> Vec<[u8; 4]> {
    let mut s = session(baked, scene, add);
    while !s.arrived() {
        s.advance(0).expect("a step");
        s.upload().expect("an upload");
    }
    s.frame(VIEW, 1.0).expect("a frame");
    for _ in 0..ticks {
        s.advance(1).expect("a tick");
        s.frame(VIEW, 1.0).expect("a frame");
    }
    let report = s.report(VIEW, 1.0).expect("a report");
    let seen = report
        .seen
        .iter()
        .filter(|s| exact_game_2d::describe(s).is_some());
    let colour = |s: &exact_game_render_core::Seen| match tints {
        true => s.record.words[0].to_le_bytes(),
        false => s.placed.tint,
    };
    seen.map(colour).collect()
}

fn seen(baked: &Path, scene: Scene, add: Add, tints: bool) -> Vec<[u8; 4]> {
    seen_after(baked, scene, add, tints, 0)
}

fn reported(baked: &Path, scene: Scene, add: Add) -> Vec<[u8; 4]> {
    seen(baked, scene, add, false)
}

/// The picture this machine's adapter draws after `ticks`; none where it has
/// none.
fn drawn_after(baked: &Path, scene: Scene, add: Add, ticks: u64) -> Option<Vec<u8>> {
    let mut gpu = Gpu::offscreen([SIDE; 2]).ok()?;
    let mut s = session(baked, scene, add);
    while !s.arrived() {
        s.advance(0).expect("a step");
        gpu.show(s.upload().expect("an upload"), false)
            .expect("shown");
    }
    for _ in 0..ticks {
        gpu.show(s.frame(VIEW, 1.0).expect("a frame").0, false)
            .expect("shown");
        s.advance(1).expect("a tick");
    }
    match gpu.show(s.frame(VIEW, 1.0).expect("a frame").0, true) {
        Ok(Shown::Done(Some(picture))) => Some(picture),
        other => panic!("no picture: {other:?}"),
    }
}

fn drawn(baked: &Path, scene: Scene, add: Add) -> Option<Vec<u8>> {
    drawn_after(baked, scene, add, 0)
}

fn adapter(test: &str) -> bool {
    let found = Gpu::offscreen([4, 4]).is_ok();
    if !found {
        eprintln!("NOT RUN: {test}: this machine has no adapter");
    }
    found
}

/// The pairs whose order must be the atlas's: two layers of one array, the two
/// arrays, and an array and the atlas; and the atlas's own red and green.
const PAIRS: [([u8; 2], [u8; 2]); 3] = [([1, 0], [1, 1]), ([1, 0], [1, 2]), ([1, 0], [0, 1])];
const REFERENCE: ([u8; 2], [u8; 2]) = ([0, 0], [0, 1]);

fn stack((a, b): ([u8; 2], [u8; 2])) -> Scene {
    Scene::Stack { a, b }
}

/// Four cards: red in the nearest array, green in the nearest array's other
/// layer, red again, and green in the linear array. The second shows the
/// atlas's green from the first tick (its binding changes between frames),
/// and the fourth, the linear array's one sprite, is gone from the second.
const MOVES: Scene = Scene::Moves {
    cards: [[1, 0], [1, 1], [1, 0], [1, 2]],
    to: [0, 1],
};
/// The same cards from the atlas alone.
const MOVES_ATLAS: Scene = Scene::Moves {
    cards: [[0, 0], [0, 1], [0, 0], [0, 1]],
    to: [0, 1],
};

/// Law 8 by the look report: each pair reports what the atlas's red and green
/// report, and the four cards report as the atlas's do before and after the
/// binding changes and the array is emptied. Refused: the first that does not.
fn order_reported(add: Add, tag: &str) -> Result<(), String> {
    let out = baked(tag, Seeds::default());
    let reference = reported(&out, stack(REFERENCE), plain);
    let colours: Vec<u8> = reference.iter().map(|c| c[1]).collect();
    if colours != [0, 255, 0] {
        return Err(format!(
            "the reference is not red, green, red: {reference:?}"
        ));
    }
    for pair in PAIRS {
        let found = reported(&out, stack(pair), add);
        if found != reference {
            return Err(format!("{pair:?} reports {found:?}, not the atlas's order"));
        }
    }
    for (ticks, cards) in [(0, 4), (1, 4), (2, 3)] {
        let atlas = seen_after(&out, MOVES_ATLAS, plain, false, ticks);
        assert_eq!(atlas.len(), cards, "the cards after {ticks} ticks");
        let found = seen_after(&out, MOVES, add, false, ticks);
        if found != atlas {
            return Err(format!(
                "after {ticks} ticks the cards report {found:?}, not the atlas's order"
            ));
        }
    }
    Ok(())
}

/// Law 8 by the adapter's pictures, as by the report; none without an adapter.
fn order_drawn(add: Add, tag: &str) -> Option<Result<(), String>> {
    let out = baked(tag, Seeds::default());
    let reference = drawn(&out, stack(REFERENCE), plain)?;
    for pair in PAIRS {
        if drawn(&out, stack(pair), add).as_ref() != Some(&reference) {
            return Some(Err(format!(
                "{pair:?} draws otherwise than the atlas's order"
            )));
        }
    }
    for ticks in 0..3 {
        let atlas = drawn_after(&out, MOVES_ATLAS, plain, ticks);
        if drawn_after(&out, MOVES, add, ticks) != atlas {
            return Some(Err(format!(
                "after {ticks} ticks the cards draw otherwise than the atlas's"
            )));
        }
    }
    Some(Ok(()))
}

#[test]
fn overlapping_baked_pictures_report_in_one_order_across_layers_arrays_and_the_atlas() {
    order_reported(plain, "order").unwrap();
}

#[test]
fn overlapping_baked_pictures_draw_in_one_order_across_layers_arrays_and_the_atlas() {
    if let Some(drawn) = order_drawn(plain, "order-drawn") {
        drawn.unwrap();
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_batch_a_binding_is_refused_on_baked_pictures_by_the_report() {
    let refused = order_reported(batched, "batched").expect_err("the seed reports in order");
    assert!(refused.contains("not the atlas's order"), "{refused}");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_batch_a_binding_is_refused_on_baked_pictures_by_the_adapter() {
    if let Some(drawn) = order_drawn(batched, "batched-drawn") {
        let refused = drawn.expect_err("the seed draws in order");
        assert!(refused.contains("draws otherwise"), "{refused}");
    }
}

/// The most green any pixel holds where the red left rectangle is drawn
/// magnified 3 and 7 times, and 5 times turned a twelfth of a turn: green can
/// come only from its neighbour's texels.
fn bleed(tag: &str, seeds: Seeds) -> Option<u8> {
    let out = baked(tag, seeds);
    let cases = [(6.0, 0.0), (14.0, 0.0), (10.0, std::f32::consts::FRAC_PI_6)];
    let mut most = 0;
    for (size, turn) in cases {
        let picture = drawn(&out, Scene::Edge { size, turn }, plain)?;
        let red = picture
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[0].max(p[2]) > 200)
            .count();
        assert!(red > 0, "the left rectangle is drawn at {size}");
        most = picture
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| p[1])
            .fold(most, u8::max);
    }
    Some(most)
}

#[test]
fn a_linear_rectangle_sampled_at_its_edge_reads_no_texel_of_its_neighbour() {
    if adapter("a_linear_rectangle_sampled_at_its_edge_reads_no_texel_of_its_neighbour") {
        assert_eq!(bleed("border", Seeds::default()), Some(0));
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_border_around_the_file_alone_lets_the_neighbour_bleed_in() {
    if adapter("seeded_a_border_around_the_file_alone_lets_the_neighbour_bleed_in") {
        let most = bleed(
            "around",
            Seeds::seeded(exact_game_asset_bake::Seed::BorderAroundFile),
        );
        assert!(most > Some(16), "the seed reads no neighbour: {most:?}");
    }
}

/// What a frame past its sheet draws, by the look report: the tints of what
/// is seen. A development build draws the placeholder, a rectangle of
/// magenta; a delivery, nothing.
fn past(add: Add, tag: &str) -> Vec<[u8; 4]> {
    let out = baked(tag, Seeds::default());
    let within = seen(&out, Scene::Frame { frame: 1 }, add, false);
    assert_eq!(within.len(), 1, "a frame within its sheet is drawn");
    assert_ne!(
        within[0][..3],
        [255, 0, 255],
        "a frame within is no placeholder"
    );
    seen(&out, Scene::Frame { frame: 2 }, add, false)
}

#[test]
fn a_frame_past_its_sheet_draws_the_placeholder_and_nothing_panics() {
    let seen = past(plain, "past");
    match cfg!(debug_assertions) {
        true => assert!(seen.len() == 1 && seen[0][..3] == [255, 0, 255], "{seen:?}"),
        false => assert_eq!(seen, Vec::<[u8; 4]>::new()),
    }
}

/// Where the look report says each 2D record of a scene is drawn.
#[cfg(debug_assertions)]
fn rects(baked: &Path, scene: Scene, add: Add) -> Vec<[f32; 4]> {
    let mut s = session(baked, scene, add);
    while !s.arrived() {
        s.advance(0).expect("a step");
        s.upload().expect("an upload");
    }
    s.frame(VIEW, 1.0).expect("a frame");
    let report = s.report(VIEW, 1.0).expect("a report");
    let described = report.seen.iter().filter_map(exact_game_2d::describe);
    described.map(|d| d.rect).collect()
}

/// A placeholder is drawn where its sprite would be, and the look report says
/// so: its bounds are the sprite's, not a shape's read from the same payload.
#[test]
#[cfg(debug_assertions)]
fn a_placeholder_is_reported_where_its_sprite_would_be() {
    let out = baked("past-bounds", Seeds::default());
    let within = rects(&out, Scene::Frame { frame: 1 }, plain);
    let past = rects(&out, Scene::Frame { frame: 2 }, plain);
    assert_eq!(within.len(), 1, "a frame within its sheet is one record");
    assert_eq!(past, within, "a frame past its sheet is reported there too");
}

#[test]
fn a_frame_past_its_sheet_draws_the_placeholders_pixels() {
    if adapter("a_frame_past_its_sheet_draws_the_placeholders_pixels") {
        let out = baked("past-drawn", Seeds::default());
        let picture = drawn(&out, Scene::Frame { frame: 2 }, plain).expect("drawn");
        // Four units square at the middle of a view of sixteen.
        support::placeholder(&picture, SIDE, [25, 25, 14, 14]).unwrap();
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_frame_unchecked_draws_another_pictures_texels() {
    let seen = past(unchecked, "unchecked");
    assert!(seen.len() == 1 && seen[0][..3] != [255, 0, 255], "{seen:?}");
}

/// Easel's own pictures, as the bake wrote them.
fn easel_baked(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("easel-laws-own-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut d = describe::<exact_game_easel::Easel, ()>().expect("a description");
    d.declare(exact_game_easel::ASSETS);
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let done = bake_dir(&assets, &dir, d.assets, vec![], d.hz, Seeds::default());
    done.unwrap_or_else(|e| panic!("{e:?}"));
    dir
}

/// A file of Easel's assets, decoded: a tile atlas and a glyph set are kept
/// whole, nearest, so their pixels are the file's.
fn decoded(name: &str) -> png::Image {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("assets/art")
        .join(name);
    png::decode(&std::fs::read(path).expect("a file"), Seeds::default()).expect("a picture")
}

/// Easel drawn with its ground and its word from bytes a game gives: the
/// reference the pictures from files are drawn against.
fn from_bytes(renderer: &mut Renderer, shelf: &Shelf) {
    let tiles = decoded("tiles.png");
    let atlas = Atlas::new([tiles.width, tiles.height], [4, 1], tiles.rgba);
    renderer.add(exact_game_tiles::Tiles::new(atlas));
    let letters = decoded("glyphs.png");
    let set = GlyphSet {
        image_size: [letters.width, letters.height],
        rgba: letters.rgba,
        ..exact_game_easel::lettering()
    };
    let sprites = Sprites::new(Atlas::flat(4, 1, &[[255; 4]])).pictures(shelf);
    renderer.add(sprites.text().glyph_set(set));
}

/// The seed: Easel's pictures, their tile atlas and glyph set written nowhere.
#[cfg(debug_assertions)]
fn skipped(renderer: &mut Renderer, shelf: &Shelf) {
    shelf.seed(exact_game_asset::record::ReadSeed::OwnSkipped);
    exact_game_easel::pictures(renderer, shelf);
}

/// Whether Easel's first picture drawn by `add` is the one drawn from bytes.
fn as_from_bytes(add: Add, tag: &str) -> Option<bool> {
    let out = easel_baked(tag);
    let mut shown = vec![];
    for add in [from_bytes as Add, add] {
        let mut gpu = Gpu::offscreen([SIDE; 2]).ok()?;
        let start =
            Start::<exact_game_easel::Easel>::new(exact_game_easel::IDENTITY, Default::default());
        let mut s = start.pictures(&out, add).session(None).expect("a session");
        s.attach(VIEW, [SIDE as f32; 2], 1.0).expect("a view");
        while !s.arrived() {
            s.advance(0).expect("a step");
            gpu.show(s.upload().expect("an upload"), false)
                .expect("shown");
        }
        match gpu.show(s.frame(VIEW, 1.0).expect("a frame").0, true) {
            Ok(Shown::Done(Some(picture))) => shown.push(picture),
            other => panic!("no picture: {other:?}"),
        }
    }
    Some(shown[0] == shown[1])
}

#[test]
fn a_tile_atlas_and_a_glyph_set_from_files_draw_as_from_their_bytes() {
    if adapter("a_tile_atlas_and_a_glyph_set_from_files_draw_as_from_their_bytes") {
        assert_eq!(as_from_bytes(exact_game_easel::pictures, "own"), Some(true));
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_tile_atlas_and_a_glyph_set_written_nowhere_are_refused() {
    if adapter("seeded_a_tile_atlas_and_a_glyph_set_written_nowhere_are_refused") {
        assert_eq!(as_from_bytes(skipped, "skipped"), Some(false));
    }
}
