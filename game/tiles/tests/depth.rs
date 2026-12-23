//! A look's `layer` enters the depth it is drawn at, by one rule in every 2D producer
//! (`exact_game_2d`, "Depth"): drawn on this machine's adapter, read back as colour and
//! as depth.
#![forbid(unsafe_code)]
#![cfg(not(target_arch = "wasm32"))]
use crate::{ensure, host};

#[cfg(debug_assertions)]
use exact_game_2d::LayerDepthSeed;
use exact_game_2d::{Atlas, Blend, Number, PixelArt, Shape, Sprite, Sprites, Text};
use exact_game_core::math::{Pose, Vec2, Vec3};
use exact_game_core::*;
use exact_game_render_core::{Place, Renderer};
use exact_game_tiles::{Cell, Layer, TileLayer, Tiles};
use exact_gpu_device::{
    Command, Device, Format, Frame, Handle, ReplyBody, Store, SubmissionId, TextureUsage,
};
use exact_gpu_wgpu::WgpuDevice;

const BLUE: [u8; 4] = [0, 0, 255, 255];
const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const YELLOW: [u8; 4] = [255, 255, 0, 255];
const MAGENTA: [u8; 4] = [255, 0, 255, 255];

/// What a scene draws: its kind in the high byte, a variant in the low.
const FIVE: u16 = 0x100;
const Z_WINS: u16 = 0x200;
const PIXEL: u16 = 0x300;
const PRECISION: u16 = 0x400;
/// Draws every look of a scene; `ALONE + i` draws its look `i` alone.
const ALL: u8 = 0;
const ALONE: u8 = 1;

/// The scene and which of its looks are drawn.
#[derive(Clone, Copy, Data)]
struct Scene(u16, u8);
components! { resources: [Scene], }

/// The precision row's settings: a camera's z, the looks' z, and whether the lens is
/// perspective. Orthographic depth is `0.5 + (z - camera) / 2000`; perspective depth
/// is `near / distance`. The last three rows are on a view's planes: an orthographic
/// view's near and far ends, and a perspective look at distance `near`.
const ROWS: [(f32, f32, bool); 8] = [
    (-999.0, 0.0, false),
    (0.0, 0.0, false),
    (999.0, 0.0, false),
    (0.0, -0.10002, true),
    (0.0, -100_000.0, true),
    (-1000.0, 0.0, false),
    (1000.0, 0.0, false),
    (0.0, -NEAR, true),
];
const NEAR: f32 = 0.1;
/// Columns of the precision row: layers -130 to 129, so both clamps are crossed.
const COLUMNS: u32 = 260;
/// Rows of the precision picture: sprites cover all of them, the tile the lower half.
const HEIGHT: u32 = 8;
/// The precision row's tile's layer: positive, so a near plane bounds it too.
const TILE_LAYER: i16 = 1;
const Z_STEP: f32 = 0.125;

struct Depth;
impl Game for Depth {
    type Args = u32;
    fn registration() -> Registration {
        Registration::new()
            .list(exact_game_2d::list())
            .list(exact_game_tiles::list())
            .list(exact_game_render_core::list())
            .paged::<Layer>()
            .list(list())
    }
    fn setup(w: &mut World, args: &u32) {
        w.insert_resource(Scene((args >> 8) as u16, *args as u8));
        let mut cells = Layer::default();
        cells.set([0, 0], Cell { tile: 1, flags: 0 });
        w.insert_resource(cells);
    }
    fn tick(_: &mut World, _: &Input, _: &u32) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.global(|out| {
            let Scene(scene, only) = *out.resource::<Scene>(w);
            let cells = out.resource::<Layer>(w).clone();
            let mut index = 0u32;
            let mut next = || {
                index += 1;
                only == ALL || u32::from(only) == u32::from(ALONE) + index - 1
            };
            let tile = |layer: i16| {
                let mut tiles = TileLayer::new(&cells);
                tiles.layer = layer;
                tiles
            };
            let at = |x: f32, y: f32, z: f32| Place(host::at(x, y, z));
            match scene & 0xff00 {
                FIVE => {
                    // Back to front: shape, number, tile, text, sprite.
                    if next() {
                        out.instance("tile").look(tile(3)).look(at(-0.5, -0.5, 0.0));
                    }
                    if next() {
                        let shape = Shape::rounded_box(Vec2::new(0.8, 0.3), 0.0, RED).layer(-4);
                        out.instance("shape").look(shape).look(at(0.0, 0.0, 0.0));
                    }
                    if next() {
                        let sprite = Sprite::cell(0, Vec2::new(0.4, 1.4)).layer(5);
                        out.instance("sprite").look(sprite).look(at(0.0, 0.0, 0.0));
                    }
                    if next() {
                        let text = Text::new("HI", 0.8, YELLOW).layer(4).blend(Blend::Opaque);
                        out.instance("text").look(text).look(at(-0.7, -0.4, 0.0));
                    }
                    if next() {
                        let number = Number::new(88, 0.8, MAGENTA).layer(-2).blend(Blend::Opaque);
                        out.instance("number").look(number).look(at(0.9, -0.2, 0.0));
                    }
                }
                Z_WINS => {
                    // On the left the tile is behind the shape; on the right, in front.
                    // Each pair's layers say the opposite of its z.
                    let shape = Shape::rounded_box(Vec2::splat(0.3), 0.0, RED);
                    if next() {
                        out.instance("left tile")
                            .look(tile(i16::MAX))
                            .look(at(-1.0, -0.5, 0.0));
                    }
                    if next() {
                        out.instance("left shape")
                            .look(shape.clone().layer(i16::MIN))
                            .look(at(-0.5, 0.0, Z_STEP));
                    }
                    if next() {
                        out.instance("right tile")
                            .look(tile(i16::MIN))
                            .look(at(0.0, -0.5, Z_STEP));
                    }
                    if next() {
                        out.instance("right shape")
                            .look(shape.layer(i16::MAX))
                            .look(at(0.5, 0.0, 0.0));
                    }
                }
                PIXEL => {
                    if next() {
                        out.instance("tile").look(tile(0)).look(at(-0.5, -0.5, 0.0));
                    }
                    if next() {
                        let shape = Shape::rounded_box(Vec2::splat(0.5), 0.0, RED).layer(-10);
                        out.instance("backdrop").look(shape).look(at(0.0, 0.0, 0.0));
                    }
                }
                _ => {
                    let (_, z, perspective) = ROWS[(scene & 0xff) as usize];
                    // A column's width in the world: a hundredth, or twice the
                    // distance at a right angle's field of view over the rows.
                    let pixel = if perspective {
                        -z * 2.0 / HEIGHT as f32
                    } else {
                        0.01
                    };
                    let (wide, high) = (COLUMNS as f32 * pixel, HEIGHT as f32 * pixel);
                    if next() {
                        let place = Pose {
                            translation: Vec3::new(-0.5 * wide, -0.5 * high, z),
                            scale: Vec3::new(wide, 0.5 * high, 1.0),
                            ..Pose::IDENTITY
                        };
                        out.instance("tile")
                            .look(tile(TILE_LAYER))
                            .look(Place(place));
                    }
                    for column in 0..COLUMNS {
                        let layer = column as i16 - 130;
                        let x = (column as f32 + 0.5 - COLUMNS as f32 * 0.5) * pixel;
                        let sprite = Sprite::cell(0, Vec2::new(0.8 * pixel, high));
                        if next() {
                            out.instance(format!("column {column}").as_str())
                                .look(sprite.layer(layer))
                                .look(at(x, 0.0, z));
                        }
                    }
                }
            }
        });
    }
    fn view(w: &Read, v: &mut ViewTick) {
        let Scene(scene, _) = *w.resource::<Scene>();
        let variant = (scene & 0xff) as usize;
        let (camera, lens) = match scene & 0xff00 {
            Z_WINS => match Z_WINS_CAMERA[variant] {
                (camera, false) => (camera, Lens::orthographic(2.0)),
                // A view two units high at the looks' z.
                (camera, true) => (camera, Lens::perspective(2.0 * (1.0 / camera).atan(), NEAR)),
            },
            PRECISION => match ROWS[variant] {
                (camera, _, false) => (camera, Lens::orthographic(0.01 * HEIGHT as f32)),
                (camera, _, true) => (camera, Lens::perspective(std::f32::consts::FRAC_PI_2, NEAR)),
            },
            _ => (0.0, Lens::orthographic(2.0)),
        };
        v.camera(Camera::new(host::at(0.0, 0.0, camera), lens));
    }
}

/// The z-wins scene's camera, by variant, and whether it is perspective: its looks, at
/// z 0, are at the near end of an orthographic view's range, at the camera's plane,
/// and at the far end; then 1,600 and 2,600 units from a perspective camera, inside
/// and outside the distance (16,500 z steps, about 2,060) past which a layer can
/// outweigh a z step.
const Z_WINS_CAMERA: [(f32, bool); 5] = [
    (-999.0, false),
    (0.0, false),
    (999.0, false),
    (1600.0, true),
    (2600.0, true),
];
/// The z-wins variant whose looks are too far for a z step to outweigh their layers.
const LAYER_WINS: u16 = 4;

/// Which producer a seed is given to.
#[cfg(debug_assertions)]
#[derive(Clone, Copy)]
enum To {
    Sprites,
    Tiles,
}

#[cfg(debug_assertions)]
type Seed = Option<(To, LayerDepthSeed)>;
#[cfg(not(debug_assertions))]
type Seed = Option<()>;

struct Drawn {
    colour: Vec<[u8; 4]>,
    depth: Vec<f32>,
}

/// One frame of a scene, the tile producer added first or last.
fn draw(scene: u16, only: u8, tiles_first: bool, size: [u32; 2], _seed: Seed) -> Drawn {
    let mut device = host::gpu::open("2D layer depth").expect("layer depth needs an adapter");
    let mut sim =
        Sim::new::<Depth>((scene as u32) << 8 | only as u32, 0, Identity::default()).unwrap();
    let mut renderer = Renderer::new(Default::default(), device.generation(), 1);
    // A cutout tile: its top right texel is a hole, but under the precision row.
    let hole = if scene & 0xff00 == PRECISION {
        BLUE
    } else {
        [0; 4]
    };
    let tile_atlas = Atlas::from_rgba([2, 2], [BLUE, hole, BLUE, BLUE].concat());
    let pixel = scene & 0xff00 == PIXEL;
    #[cfg_attr(not(debug_assertions), allow(unused_mut))]
    let mut tiles = Tiles::new(tile_atlas);
    let mut sprites = Sprites::new(Atlas::flat(1, 1, &[GREEN]))
        .shapes()
        .text()
        .numbers();
    if pixel {
        sprites = sprites.pixel_art(PixelArt::new([100, 100]));
    }
    #[cfg(debug_assertions)]
    match _seed {
        Some((To::Sprites, seed)) => sprites.seed_layer_depth(seed),
        Some((To::Tiles, seed)) => tiles.seed_layer_depth(seed),
        None => {}
    }
    if tiles_first {
        renderer.add(tiles);
        renderer.add(sprites);
    } else {
        renderer.add(sprites);
        renderer.add(tiles);
    }
    let mut view = host::view(size[0], size[1], 1.0);
    if pixel {
        PixelArt::new([100, 100])
            .integer_scale([0, 0, 0, 255])
            .snapping()
            .attach(&mut renderer, view.id());
    }
    sim.present(&Settings::default());
    sim.view(&mut view, &Settings::default());
    renderer.sync(&sim, &[&view]);
    host::gpu::attach(&mut device, 0, size).unwrap();
    let frame = renderer.frame(&sim, &view, 1.0, host::target(0, device.generation()));
    read(&mut device, frame, 0).unwrap()
}

/// Submits a frame, reading back its target and the depth it drew against.
fn read(device: &mut WgpuDevice, mut frame: Frame, n: u32) -> Result<Drawn, String> {
    // The renderer discards depth at a pass's end, as nothing reads it: keep it.
    let mut depth = None;
    for command in &mut frame.commands {
        match command {
            Command::CreateTexture(handle, desc) if desc.format == Format::Depth32Float => {
                desc.usage = desc.usage | TextureUsage::COPY_SRC;
                depth = Some(*handle);
            }
            Command::BeginRenderPass(pass) => {
                if let Some(depth) = &mut pass.depth {
                    depth.store = Store::Store;
                }
            }
            _ => {}
        }
    }
    let depth = depth.ok_or("the frame makes no depth texture")?;
    let present = frame.commands.len() - 1;
    let target = Handle::new(n, device.generation());
    frame.commands.splice(
        present..present,
        [
            Command::ReadTexture {
                texture: target,
                into: 1,
            },
            Command::ReadTexture {
                texture: depth,
                into: 2,
            },
        ],
    );
    device.submit(SubmissionId(1), &frame);
    let watchdog = std::time::Instant::now() + std::time::Duration::from_secs(60);
    let (mut colour, mut depths) = (None, None);
    while colour.is_none() || depths.is_none() {
        for reply in device.poll() {
            match reply.body {
                ReplyBody::Readback { id: 1, bytes, .. } => colour = Some(bytes),
                ReplyBody::Readback { id: 2, bytes, .. } => depths = Some(bytes),
                ReplyBody::Refused(refusal) => return Err(refusal.reason),
                ReplyBody::Fault { reason, .. } => return Err(reason),
                _ => {}
            }
        }
        if std::time::Instant::now() > watchdog {
            return Err("the device did not answer in sixty seconds".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    Ok(Drawn {
        colour: colour
            .unwrap()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| [p[0], p[1], p[2], p[3]])
            .collect(),
        depth: depths
            .unwrap()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| f32::from_le_bytes([p[0], p[1], p[2], p[3]]))
            .collect(),
    })
}

/// Five opaque looks of both producers at one z on five layers, in either order of
/// adding the producers: each pixel shows the look of the highest layer that covers
/// it when drawn alone.
fn five(seed: Seed) -> host::Check {
    const SIZE: [u32; 2] = [200, 200];
    let layers = [3, -4, 5, 4, -2];
    let clear = draw(FIVE, u8::MAX, false, SIZE, None);
    let alone: Vec<Drawn> = (0..5)
        .map(|i| draw(FIVE, ALONE + i, false, SIZE, None))
        .collect();
    // A look covers a pixel where it wrote depth, or colour: an opaque shape's
    // smoothed rim blends without writing depth.
    let covers = |i: usize, p: usize| {
        alone[i].depth[p] != clear.depth[p] || alone[i].colour[p] != clear.colour[p]
    };
    let expected: Vec<[u8; 4]> = (0..clear.colour.len())
        .map(|p| {
            (0..5)
                .filter(|&i| covers(i, p))
                .max_by_key(|&i| layers[i])
                .map_or(clear.colour[p], |i| alone[i].colour[p])
        })
        .collect();
    // Each look is in front somewhere, and behind another somewhere.
    for i in 0..5 {
        let pixels: Vec<usize> = (0..expected.len()).filter(|&p| covers(i, p)).collect();
        let front = pixels
            .iter()
            .filter(|&&p| expected[p] == alone[i].colour[p])
            .count();
        ensure!(front > 0, "look {i} is hidden everywhere");
        ensure!(
            front < pixels.len() || layers[i] == 5,
            "look {i} is behind nothing"
        );
    }
    for tiles_first in [true, false] {
        let found = draw(FIVE, ALL, tiles_first, SIZE, seed).colour;
        let wrong = found.iter().zip(&expected).filter(|(a, b)| a != b).count();
        ensure!(
            wrong == 0,
            "out of layer order, tiles added first {tiles_first}: {wrong} pixels"
        );
    }
    Ok(())
}

/// Two pairs one z step apart whose layers disagree with their z, at the near end of
/// an orthographic view's range, its camera plane and its far end, and at a
/// perspective distance under 16,500 z steps: z decides. At a distance over it, the
/// layers do.
fn z_wins(seed: Seed) -> host::Check {
    for variant in 0..Z_WINS_CAMERA.len() as u16 {
        for tiles_first in [true, false] {
            let found = draw(Z_WINS | variant, ALL, tiles_first, [400, 200], seed).colour;
            // Inside each tile's bottom left texel and its pair's shape.
            let (left, right) = (found[125 * 400 + 125], found[125 * 400 + 225]);
            if variant == LAYER_WINS {
                ensure!(
                    left == BLUE && right == RED,
                    "z beats layer at variant {variant}, tiles first {tiles_first}: \
                     {left:?} {right:?}"
                );
            } else {
                ensure!(
                    left == RED && right == BLUE,
                    "layer beats z at variant {variant}, tiles first {tiles_first}: \
                     {left:?} {right:?}"
                );
            }
        }
    }
    Ok(())
}

/// The author's case in a pixel-art view: a backdrop on layer -10 is behind a tile on
/// layer 0 at one z, whichever producer was added first, and shows through its hole.
fn pixel_art(seed: Seed) -> host::Check {
    let a = draw(PIXEL, ALL, true, [200, 200], seed).colour;
    let b = draw(PIXEL, ALL, false, [200, 200], seed).colour;
    let changed = a.iter().zip(&b).filter(|(a, b)| a != b).count();
    // The tile covers pixels 50 to 150 each way; its top right quarter is a hole.
    let (solid, hole) = (b[125 * 200 + 75], b[75 * 200 + 125]);
    ensure!(
        changed == 0 && solid == BLUE && hole == RED,
        "pixel art: the order of adding changes {changed} pixels; solid {solid:?}, hole {hole:?}"
    );
    Ok(())
}

/// One row of sprites on layers -130 to 129 at one z, read back as depth at both ends
/// of an orthographic and a perspective view's range and on its planes, the tile
/// producer added first and last. Layers -127 to 127 are distinct, each the depth of
/// layer zero times `1 + layer / 2^22` but never past the near plane; past them a
/// layer draws as the end it passed. Every sprite is drawn, and over a tile on layer
/// 1 across the row's lower half, the nearer look shows, or on a tie the look of the
/// producer added last.
fn precision(seed: Seed, rows: std::ops::Range<usize>) -> host::Check {
    let width = COLUMNS as usize;
    for variant in rows {
        let (camera, z, perspective) = ROWS[variant];
        let flat = if perspective {
            NEAR / -z
        } else {
            0.5 + (z - camera) / 2000.0
        };
        for tiles_first in [true, false] {
            let drawn = draw(
                PRECISION | variant as u16,
                ALL,
                tiles_first,
                [COLUMNS, HEIGHT],
                seed,
            );
            let upper = 1..2;
            let row = |y: std::ops::Range<usize>| y.start * width..y.end * width;
            let (depth, colour) = (&drawn.depth[row(upper.clone())], &drawn.colour[row(upper)]);
            let lower = &drawn.colour[row(HEIGHT as usize - 2..HEIGHT as usize - 1)];
            let zero = depth[130];
            ensure!(
                // The matrix rounds the orthographic depth near the far end by up to
                // half a step of 0.5.
                (zero - flat).abs() <= 3e-8 + flat * 1e-6,
                "row {variant}: layer zero drawn at {zero}, not {flat}"
            );
            let expected =
                |layer: i32| (zero * (1.0 + layer.clamp(-127, 127) as f32 / 4_194_304.0)).min(1.0);
            let (tie, tile) = (
                if tiles_first { GREEN } else { BLUE },
                expected(TILE_LAYER.into()),
            );
            let mut fewest = u32::MAX;
            for column in 0..width {
                let layer = column as i32 - 130;
                let (at, want) = (depth[column], expected(layer));
                let over = match want.partial_cmp(&tile) {
                    Some(std::cmp::Ordering::Greater) => GREEN,
                    Some(std::cmp::Ordering::Less) => BLUE,
                    _ => tie,
                };
                ensure!(
                    colour[column] == GREEN && lower[column] == over,
                    "row {variant}, tiles first {tiles_first}: layer {layer} shows {:?} over \
                     {:?}, not {GREEN:?} over {over:?}",
                    colour[column],
                    lower[column]
                );
                let ulps = at.to_bits().abs_diff(want.to_bits());
                ensure!(
                    ulps <= u32::from(perspective),
                    "row {variant}: layer {layer} at {at}, not {want}"
                );
                if column == 0 {
                    continue;
                }
                let before = depth[column - 1];
                if want > expected(layer - 1) {
                    ensure!(
                        at > before,
                        "row {variant}: layer {layer} at {at} is not in front of {before}"
                    );
                    fewest = fewest.min(at.to_bits() - before.to_bits());
                } else {
                    ensure!(
                        at == before,
                        "row {variant}: layer {layer} at {at}, not tied at {before}"
                    );
                }
            }
            let fewest = match fewest {
                u32::MAX => "every layer ties".to_string(),
                n => format!("adjacent distinct layers at least {n} representable depths apart"),
            };
            eprintln!(
                "row {variant} (camera {camera}, z {z}, perspective {perspective}, tiles first \
                 {tiles_first}): depth {zero}, {fewest}"
            );
        }
    }
    Ok(())
}

#[test]
fn five_looks_draw_by_layer_across_producers() {
    five(None).unwrap();
}

#[test]
fn z_decides_before_layer() {
    z_wins(None).unwrap();
}

#[test]
fn a_pixel_art_view_orders_layers_across_producers() {
    pixel_art(None).unwrap();
}

#[test]
fn adjacent_layers_are_distinct_at_both_ends_of_a_range() {
    precision(None, 0..ROWS.len()).unwrap();
}

#[test]
#[cfg(debug_assertions)]
fn seeded_reversed_layers_are_refused() {
    let seed = Some((To::Tiles, LayerDepthSeed::Reversed));
    host::refused(five(seed), "out of layer order");
    let seed = Some((To::Sprites, LayerDepthSeed::Reversed));
    host::refused(five(seed), "out of layer order");
}

#[test]
#[cfg(debug_assertions)]
fn seeded_unclamped_layers_are_refused() {
    let seed = Some((To::Sprites, LayerDepthSeed::Unclamped));
    host::refused(z_wins(seed), "layer beats z");
    host::refused(precision(seed, 0..1), "row 0: layer -130 at");
}

#[test]
#[cfg(debug_assertions)]
fn seeded_layer_left_out_of_a_pixel_art_producer_is_refused() {
    let seed = Some((To::Sprites, LayerDepthSeed::Omitted));
    host::refused(pixel_art(seed), "pixel art");
}

#[test]
#[cfg(debug_assertions)]
fn seeded_too_fine_a_layer_step_is_refused() {
    let seed = Some((To::Sprites, LayerDepthSeed::Fine));
    host::refused(precision(seed, 0..1), "row 0: layer");
    host::refused(z_wins(seed), "z beats layer at variant 4");
}

#[test]
#[cfg(debug_assertions)]
fn seeded_layer_past_the_near_plane_is_refused() {
    for to in [To::Sprites, To::Tiles] {
        let seed = Some((to, LayerDepthSeed::PastPlane));
        host::refused(precision(seed, 5..6), "row 5, tiles first true: layer");
        host::refused(precision(seed, 7..8), "row 7, tiles first true: layer");
    }
}
