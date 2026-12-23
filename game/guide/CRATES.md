<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->

# Optional game crates

A game starts with the core, a renderer and the hosts. The crates on this page
add one feature each. A game that does not depend on a crate links none of its
code.

| Crate | What it adds |
| --- | --- |
| [`exact-game-terrain`](#build-an-outdoor-scene) | Ground with a road and ruts |
| [`exact-game-foliage`](#build-an-outdoor-scene) | Fields of grass or wheat |
| [`exact-game-sky`](#build-an-outdoor-scene) | A volumetric sky and storm clouds |
| [`exact-game-mesh`](#draw-unlit-meshes) | Unlit meshes made of several parts |
| [`exact-game-mesh-gen`](#generate-a-lit-shape) | Lit shapes built in code |
| [`exact-game-scene`](#write-scenes-as-text), [`exact-game-scene-text`](#write-scenes-as-text) | Scenes, prefabs and tables in text files |
| [`exact-game-music`](#stream-music) | Streamed music with crossfades |
| [`exact-game-os-text`](#draw-text-with-system-fonts) | Text shaped with the system's fonts |
| [`exact-game-foresight`](#look-ahead-and-rewind) | Futures, rewind and shareable moments |
| [`exact-game-id-pass`](#pick-what-is-under-a-pixel) | Picking the object at a pixel |
| [`exact-game-durable`](#keep-saves-in-your-own-storage) | The storage interface for saves |
| [`exact-game-android`](#run-on-android) | The standalone Android host |

Add a crate to the game's `Cargo.toml` by its path in the engine. In a game made
with `game new`, that path goes through the `engine` link:

```toml
[dependencies]
exact-game-sky = { path = "engine/game/sky" }
```

## Build an outdoor scene

`exact-game-terrain`, `exact-game-foliage` and `exact-game-sky` draw into the
lit 3D renderer. Each has one look that you emit in `present`, and all three
read the same light. Add their lists to the registration:

```rust
use exact_game_core::Registration;

fn outdoor(registration: Registration) -> Registration {
    registration
        .list(exact_game_terrain::terrain_list())
        .list(exact_game_foliage::foliage_list())
        .list(exact_game_sky::sky_list())
}
```

Then add the producers in this order: solids, ground, grass and sky. The new sky
replaces the one that `Solids` draws.

```rust
use exact_game_3d::{Shadows, Solids};
use exact_game_core::ViewId;
use exact_game_foliage::FoliageFieldProducer;
use exact_game_post::{post, AgX, Bloom};
use exact_game_render_core::Renderer;
use exact_game_sky::VolumetricSky;
use exact_game_terrain::{ProceduralTerrain, RoadProfile};

pub fn producers(renderer: &mut Renderer) {
    let mut solids = Solids::new();
    solids.no_sky();
    solids.shadows(Shadows::new().cascades(3));

    renderer.add(solids);
    renderer.add(ProceduralTerrain::new(
        3,
        [-180.0, -230.0],
        [180.0, 24.0],
        128,
        160,
        RoadProfile::default(),
    ));
    renderer.add(FoliageFieldProducer::new(3));
    renderer.add(VolumetricSky::new());
    renderer.add(post!(lit; builtins, Bloom, AgX));
    renderer.light(ViewId(0));
}
```

`ProceduralTerrain::new` takes the number of shadow cascades, two corners in
metres and the segments along each side. Give all the producers the cascade
count that `Shadows` uses. In `present`, make each look from one
`SceneLighting`, so that the sun and the shadows agree:

```rust
use exact_game_3d::SceneLighting;
use exact_game_foliage::FoliageField;
use exact_game_sky::StormSky;
use exact_game_terrain::{RoadProfile, TerrainPatch};

fn looks(lighting: &SceneLighting) -> (StormSky, TerrainPatch, FoliageField) {
    let road = RoadProfile::default();
    let mut wheat = FoliageField::from_lighting(lighting, road);
    wheat.blade_count = 80_000;
    wheat.blade_height = 1.06;
    (
        StormSky::from_lighting(lighting),
        TerrainPatch::from_lighting(lighting, road),
        wheat,
    )
}
```

`RoadProfile` shapes the hills, the road and its ruts. `road.elevation(x, z)`
returns the height of the ground, so use it to place characters and props. A
field holds up to 160,000 blades. To add a storm funnel, list `vortex_list()`,
put `VolumetricVortex` in `post!`, and emit `v.post(VolumetricVortex { ... })`
in `Game::view`.

The [storm fixture](https://github.com/expo/exact/tree/main/game/fixtures/storm)
uses all three crates in one scene.

## Draw unlit meshes

`exact-game-mesh` draws models that ignore light, such as markers or flat-shaded
props. A model has shared vertices and one or more parts, each with its own pose
and tint:

```rust
use exact_game_core::math::{Pose, Vec3};
use exact_game_mesh::{Meshes, Model, ModelId, Part, Vertex};

pub fn flag() -> (Meshes, ModelId) {
    let corner = |x: f32, y: f32| Vertex {
        position: Vec3::new(x, y, 0.0),
        colour: [255; 4],
    };
    let mut meshes = Meshes::new();
    let model = meshes.model(Model {
        vertices: vec![corner(0.0, 0.0), corner(1.0, 0.5), corner(0.0, 1.0)],
        indices: vec![0, 1, 2],
        parts: vec![Part {
            indices: 0..3,
            pose: Pose::IDENTITY,
            tint: [255, 90, 60, 255],
        }],
    });
    (meshes, model)
}
```

Add every model before you add `Meshes` to the renderer, and list
`exact_game_mesh::list()`. In `present`, `Mesh { model, tint }` draws the model
at its owner's pose. `PartTint` changes the tint of one part for every owner of
the model. A model has 1 to 256 parts.

## Generate a lit shape

`exact-game-mesh-gen` joins boxes, roofs, cylinders, wires, leaves and height
grids into one `Shape` for `Solids`:

```rust
use exact_game_3d::Shape;
use exact_game_core::math::Vec3;
use exact_game_mesh_gen::{linear_rgba, MeshBuilder};

pub fn hut() -> Result<Shape, String> {
    let wall = linear_rgba(0.55, 0.42, 0.3, 1.0);
    let roof = linear_rgba(0.3, 0.12, 0.08, 1.0);
    let mut hut = MeshBuilder::new();
    hut.add_box(Vec3::new(0.0, 1.0, 0.0), Vec3::new(2.0, 1.0, 1.5), wall)
        .add_gabled_roof(Vec3::new(0.0, 2.0, 0.0), 4.0, 3.0, 1.2, 0.3, roof);
    hut.finish()
}
```

`finish` returns an error that names the first invalid part. `add_shape` places
an existing `Shape`, so you can mix these parts with the ones in
`exact-game-3d`.

## Write scenes as text

`exact-game-scene` spawns entities from `.scene` files. Your components stay in
Rust, and a scene gives them values:

```text
prefab lantern(At)
  entity
    Lantern { fuel: 100s, beside: 0t }
    Transform { translation: $at }

scene field
  use lantern lantern.1 { at: (-6, -3.5, 0) }
  use lantern lantern.2 { at: (6, 3.5, 0) }
```

`At` is a Rust struct with one field, `at`. `100s` is a time in seconds and `0t`
is one in ticks.

`exact-game-scene-text` checks the files without compiling the game. It needs a
description of the game's types, which a small example program writes. These
commands check the scene of Lantern Field, from the root of an engine checkout:

```sh
cargo run --manifest-path game/Cargo.toml -p exact-game-lantern-field --example schema -- \
  --description game/target/field.description
cargo run --manifest-path game/Cargo.toml -p exact-game-scene-text --bin scene-check -- \
  game/target/field.description game/fixtures/lantern-field/content --bake game/target/field.bundle
```

A mistake prints its line and column, what was expected and a fix, and the
command exits with 1. This is the result of `at: (6, 3.5)`:

```text
field.scene:8:31: K-value-kind: values by position where 3 values by position, `(…)` stands
  at  scene field > lantern.2 (prefab lantern) > At.at
  expected  3 values by position, `(…)`
  fix  write 3 values by position, `(…)`
```

`--bake` writes the bundle that the game loads. In the game, spawn a whole scene
or one prefab by name:

```rust
use exact_game_core::World;
use exact_game_scene::{Params, PrefabId, SceneId, SceneWorld};

pub const FIELD: SceneId = SceneId::named("field");
pub const LANTERN: PrefabId = PrefabId::named("lantern");

pub fn spawn<P: Params>(w: &mut World, lantern: &P) {
    w.spawn_scene(FIELD).expect("the bake checked this scene");
    w.spawn_prefab(LANTERN, None, lantern)
        .expect("the bake checked this prefab");
}
```

A spawn that fails leaves the world as it was. `exact-game-scene-text` is a tool
for your computer. Do not add it to the game's dependencies.

Lantern Field's
[scene](https://github.com/expo/exact/blob/main/game/fixtures/lantern-field/content/field.scene)
and
[example](https://github.com/expo/exact/blob/main/game/fixtures/lantern-field/examples/field/mod.rs)
show the full syntax, the tables and the registration.

## Stream music

`exact-game-music` stores a track in compressed blocks of 1,024 frames, decodes
only what is about to play and crossfades between tracks on a bar or a loop
boundary.

It renders samples and does not play them. The native window and the web page
have no setting for it, so your host has to send the samples to its audio
output. For sound effects and simple loops, use the
[game's sound bank](../GUIDE.md#11-what-leaves-a-tick) instead.

```rust
use exact_game_core::Tick;
use exact_game_music::{
    encode_exm1, parse_exm1_header, BlockError, MusicCommand, MusicScheduler, StreamQueue,
    TrackMeta, Transition,
};

pub fn first_tick(stereo: &[f32]) -> Result<Vec<f32>, BlockError> {
    let frames = (stereo.len() / 2) as u64;
    let track = encode_exm1(
        stereo,
        TrackMeta {
            channels: 2,
            sample_rate: 48_000,
            loop_start_frame: 0,
            loop_end_frame: frames,
            frames_per_bar: 96_000,
        },
    )?;
    let header = parse_exm1_header(&track)?;
    let queue = |_: usize| {
        let mut q = StreamQueue::new(header, 8);
        let _ = q.feed_from_blob(&track);
        q
    };

    let mut music = MusicScheduler::new(48_000, 60);
    music.schedule(
        MusicCommand::Play {
            track: 0,
            transition: Transition::Now,
            fade_ticks: 0,
            gain: 0.8,
        },
        queue,
    );
    music.feed_with(|_| &track);
    let mut samples = Vec::new();
    music.render_tick(Tick(0), &mut samples, queue);
    Ok(samples)
}
```

Encode tracks when you build the game, and give every track the output's sample
rate, because the crate does not resample. Return an already-fed queue from the
queue factory, because `NextBar` and `LoopEnd` create the incoming layer inside
`render_tick`, after `feed_with` has run; call `feed_with` before each
`render_tick` to top up active queues. `Transition` is `Now`, `NextBar` or
`LoopEnd`; set `fade_ticks` above 0 to ramp in from silence, and up to four
tracks can overlap during a fade.

A native host that already renders sound with `exact-game-audio-player`
(`engine/game/player`) can turn on that crate's `music` feature.
`MusicBridge::render_mixed` then mixes music and effects into one buffer.

## Draw text with system fonts

`exact-game-os-text` shapes a line of text with the fonts of the device,
including emoji, for an overlay drawn with `exact-gpu-painter`
(`engine/gpu/painter`):

```rust
use exact_game_os_text::OsGlyphEngine;
use exact_gpu_painter::{Color, PaintList};

pub fn title(glyphs: &mut OsGlyphEngine, list: &mut PaintList, text: &str) {
    let doc = glyphs.shape_banner_doc(&[(text, 24.0, true, 0xffff_ffff, 0)], 4.0);
    let white = Color {
        r: 255,
        g: 255,
        b: 255,
        a: 255,
    };
    list.glyph_doc([24.0, 24.0], doc, white);
}
```

On Apple platforms it uses Core Text. On Android and the web, the host supplies
the fonts through `set_host_bridge`. Without a bridge, including on Linux and
Windows, it draws a built-in uppercase 5x7 ASCII font with four basic emoji
badges. `backend_name()` says which one is active. Keep one engine for the
session, because it caches the glyphs it has drawn.

## Look ahead and rewind

`exact-game-foresight` runs copies of the world without changing it. Use it for
an aiming line, an undo or a rewind. Call it between ticks, never inside `tick`.

`rollout_branches` tries several inputs and records where something goes in each:

```rust
use exact_game_core::math::Vec3;
use exact_game_core::{Read, Sim};
use exact_game_foresight::{rollout_branches, BranchInput, ForesightBudget};

pub fn aim_lines(
    sim: &mut Sim,
    choices: &[Vec<BranchInput>],
    ball: impl FnMut(&Read<'_>) -> Option<Vec3>,
) -> Result<Vec<Vec<Vec3>>, String> {
    let budget = ForesightBudget {
        branches: 4,
        horizon_ticks: 40,
        ..ForesightBudget::default()
    };
    let report = rollout_branches(sim, choices, budget, ball)?;
    Ok(report
        .branches
        .iter()
        .map(|branch| branch.samples.iter().map(|(_, at)| *at).collect())
        .collect())
}
```

The budget limits the branches, the ticks, the memory and the samples. A report
sets `truncated` when it drops a branch, or when a branch stops early at the
sample or copied-page limit. Running the full `horizon_ticks` does not set it.
If a fork needs more than `fork_bytes`, the call returns an error instead of a
report.

| API | Use |
| --- | --- |
| `rollout_branches_parallel` | Runs the branches on several threads, in native builds |
| `ScrubWindow` | Keeps recent checkpoints and opens the one at or before a tick |
| `CarryEnvelope` | Carries a value back through a rewind as a message |
| `retroactive_rerun` | Changes the world at a checkpoint and compares the two runs |
| `butterfly_divergence` | Lists the entities a change affects, and when |
| `HitstopPoseTracker` | Holds a pose for a few frames after a hit, without pausing the game |
| `encode_playable_png`, `decode_playable_png` | Store a save inside a screenshot, up to 4 MiB |

The
[Chronobounce fixture](https://github.com/expo/exact/tree/main/game/fixtures/chronobounce)
uses rollouts, rewind and playable screenshots.

## Pick what is under a pixel

`exact-game-id-pass` draws each object in its own flat colour, then reads a pixel
to find the object. You supply the geometry, so include only what the player can
pick:

```rust
use exact_game_core::Owner;
use exact_game_id_pass::{
    rasterize_geometry_id, IdDrawItem, IdError, IdScene, IdVertex, ProducerIdTable,
};

pub struct Pickable {
    pub owner: Owner,
    pub mvp: [[f32; 4]; 4],
    pub vertices: Vec<IdVertex>,
    pub indices: Vec<u32>,
}

pub fn pick(objects: Vec<Pickable>, x: u32, y: u32) -> Result<Option<Owner>, IdError> {
    let mut table = ProducerIdTable::new();
    table.reserve_producer("props", 1, 1_000)?;
    let mut items = Vec::new();
    for object in objects {
        items.push(IdDrawItem {
            id: table.register("props", object.owner, true)?,
            mvp: object.mvp,
            vertices: object.vertices,
            indices: object.indices,
            alpha_mask: None,
        });
    }
    let scene = IdScene {
        width: 1280,
        height: 720,
        items,
    };
    let picture = rasterize_geometry_id(&scene)?;
    Ok(picture.pick(x, y, &table)?.map(|hit| hit.owner))
}
```

`mvp` is a column-major matrix with reversed depth, where 1 is near. Pixels
count from the top left. `rasterize_geometry_id` runs on the CPU, which suits a
click or a test. `build_geometry_id_frame` makes the same picture on the GPU.

`audit_geometry_visibility` answers why the player cannot see something: it is
absent from the scene, off screen (no rasterized pixels) or covered by other
objects, which it names. It refuses translucent IDs in the frontmost buffer
rather than attributing them. To check a `LookReport` instead (including
zero-extent and translucent entries), use `audit_visibility`.

A playtest session uses the same scene for
[`pick_pixel`](PLAYTEST.md#requests).

## Keep saves in your own storage

Most games need no code from `exact-game-durable`. In a window,
`start.store_default("my-game")?` on `Start` keeps the save in the application
data directory. On a page, set `store` in `page.mjs`.

For a host of your own, implement `Store`. It has four methods over named blobs:

```rust
use exact_game_durable::{valid_name, Refusal, Store};
use std::collections::BTreeMap;

#[derive(Default)]
pub struct MemoryStore(BTreeMap<String, Vec<u8>>);

impl Store for MemoryStore {
    fn put(&mut self, name: &str, bytes: &[u8]) -> Result<(), Refusal> {
        valid_name(name)?;
        self.0.insert(name.into(), bytes.into());
        Ok(())
    }

    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, Refusal> {
        valid_name(name)?;
        Ok(self.0.get(name).cloned())
    }

    fn drop(&mut self, name: &str) -> Result<(), Refusal> {
        valid_name(name)?;
        self.0.remove(name);
        Ok(())
    }

    fn names(&self) -> Result<Vec<String>, Refusal> {
        Ok(self.0.keys().cloned().collect())
    }
}
```

`put` must replace the whole blob or leave the old one. A name has 1 to 64
ASCII letters, digits, dots, hyphens or underscores, and does not start with a
dot. `FaultStore` stops at a chosen step, so a test can check that a save
survives a crash.

## Run on Android

`exact-game-android` hosts a game in its own Android activity with Vulkan.
Build on Linux or macOS with JDK 17 or later, `zip` and the
`aarch64-linux-android` Rust target. Set `ANDROID_HOME` to an SDK with
`platforms;android-36`, `build-tools;37.0.0` and `ndk;27.1.12297006`.

The shader bake requires `spirv-val` from SPIRV-Tools 2025.1. Put it on
`PATH` or set `EXACT_SPIRV_VAL` to its absolute path.

From the root of an engine checkout, build and install the example package,
then start Drift.

```sh
cargo run -p exact-android-tool -- game target/android-game
adb install -r target/android-game/game.apk
adb shell am start -n com.exact.game/dev.exact.shell.ExactSurfaceActivity --es game drift
```

The package needs Android 13 or later, a 64-bit Arm device and Vulkan 1.1. The
tool signs it with a development key that it keeps in your cache directory.

The tool does not package other games. To ship your own game on Android, put it
inside an Exact app as a
[world](../../contract/reference/APP-JSON.md#packages-and-modules).
