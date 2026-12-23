//! A game with producers of its own that draws pictures from files (LLP 1183.006
//! B6): a window's `Start::pictures` keeps the producers `Start::producers` added,
//! and runs them first. Its frames are the page's, made by the page's shell
//! (`make_supplied`, `shelve`, `record`, `upload`, `frame`), here natively.

use exact_game_2d::{Blend, Sprite};
use exact_game_asset::Facts;
use exact_game_asset_bake::{bake_dir, Seeds};
use exact_game_core::authoring::describe;
use exact_game_core::math::{Pose, Vec2, Vec3};
use exact_game_core::{
    data, Component, Game, Identity, Input, Present, Read, Registration, Settings, ViewTick, World,
};
use exact_game_easel::{Args, Easel, Keeper, ASSETS, KEEPER};
use exact_game_mesh::{Mesh, Meshes, Model, ModelId, Part, Vertex};
use exact_game_native::{Start, VIEW};
use exact_game_render_core::Renderer;
use exact_game_web::WebGame;
use exact_game_web_pictures::{Pictured, Shelf};
use std::path::{Path, PathBuf};

/// Easel with a square mesh behind its keeper.
struct Mixed;

const TINT: [u8; 4] = [40, 200, 90, 255];

impl Game for Mixed {
    type Args = Args;

    fn registration() -> Registration {
        Easel::registration().list(exact_game_mesh::list())
    }

    fn setup(w: &mut World, args: &Args) {
        Easel::setup(w, args);
    }

    fn tick(w: &mut World, input: &Input, args: &Args) {
        Easel::tick(w, input, args);
    }

    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Keeper>(w, |_, keeper, out| {
            let sprite = Sprite::of(KEEPER).frame(keeper.frame);
            out.look(sprite.size(Vec2::splat(4.0)).blend(Blend::Alpha));
            out.look(Mesh {
                model: ModelId(0),
                tint: TINT,
            });
        });
    }

    fn view(w: &Read, v: &mut ViewTick) {
        Easel::view(w, v);
    }
}

const MIXED: Identity = Identity {
    logic: 0x6d69_7865_6401,
    content: 0,
};

/// The square, five units a side.
fn meshes(renderer: &mut Renderer) {
    let corner = |x: f32, y: f32| Vertex {
        position: Vec3::new(x, y, 0.0),
        colour: [255; 4],
    };
    let mut meshes = Meshes::new();
    meshes.model(Model {
        vertices: vec![
            corner(-2.5, -2.5),
            corner(2.5, -2.5),
            corner(2.5, 2.5),
            corner(-2.5, 2.5),
        ],
        indices: vec![0, 1, 2, 0, 2, 3],
        parts: vec![Part {
            indices: 0..6,
            pose: Pose::IDENTITY,
            tint: [255; 4],
        }],
    });
    renderer.add(meshes);
}

impl WebGame for Mixed {
    fn producers(renderer: &mut Renderer) {
        meshes(renderer);
    }
    fn identity() -> Identity {
        MIXED
    }
}

impl Pictured for Mixed {
    fn pictures(renderer: &mut Renderer, shelf: &Shelf) {
        exact_game_easel::pictures(renderer, shelf);
    }
}

fn baked() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("easel-mixed-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut d = describe::<Easel, ()>().expect("a description");
    d.declare(ASSETS);
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let done = bake_dir(&assets, &dir, d.assets, vec![], d.hz, Seeds::default());
    done.unwrap_or_else(|e| panic!("{e:?}"));
    dir
}

/// The window's frames, encoded: the first shown and one after 24 ticks; and
/// the looks the first draws.
fn window(baked: &Path) -> (Vec<Vec<u8>>, usize) {
    let start = Start::<Mixed>::new(MIXED, Args::default()).producers(meshes);
    let mut session = start
        .pictures(baked, Mixed::pictures)
        .session(None)
        .unwrap();
    session.attach(VIEW, [64.0, 64.0], 1.0).unwrap();
    while !session.arrived() {
        session.advance(0).unwrap();
        session.upload().unwrap();
    }
    let first = exact_gpu_device::encode(&session.frame(VIEW, 1.0).unwrap().0);
    let seen = session.report(VIEW, 1.0).unwrap().seen.len();
    session.advance(24).unwrap();
    let later = exact_gpu_device::encode(&session.frame(VIEW, 1.0).unwrap().0);
    (vec![first, later], seen)
}

/// The page's frames, by its shell, as its worker drives it.
fn page(baked: &Path) -> Vec<Vec<u8>> {
    let read = |name: &str| std::fs::read(baked.join(name)).unwrap();
    let mut s = exact_game_web::Session::new(1, 0);
    let mut made = data::Writer::new();
    made.u32(1);
    made.u64(Facts::ID);
    made.bytes(&read("facts"));
    made.raw(&data::encode(&Args::default()));
    made.u64(0);
    s.bytes = made.into_bytes();
    assert_eq!(s.make_supplied::<Mixed>(), 0, "make");
    s.bytes = read("catalogue");
    assert_eq!(
        exact_game_web_pictures::shelve::<Mixed>(&mut s),
        0,
        "shelve"
    );
    let wanted: Vec<u64> = s
        .output
        .as_chunks::<8>()
        .0
        .iter()
        .map(|d| u64::from_le_bytes(*d))
        .collect();
    for digest in wanted {
        s.bytes = read(&format!("records/{digest:016x}"));
        assert_eq!(exact_game_web_pictures::record(&mut s, digest), 0, "record");
    }
    assert_eq!(s.attach(0, 64.0, 64.0, 1.0), 0, "attach");
    while !s.shared().arrived() {
        assert_eq!(s.advance(0), 0, "a step");
        assert_eq!(exact_game_web_pictures::upload(&mut s), 0, "an upload");
    }
    assert_eq!(s.frame(0, 1.0), 0, "the first frame");
    let first = s.output.clone();
    assert_eq!(s.advance(24), 0, "ticks");
    assert_eq!(s.frame(0, 1.0), 0, "a frame");
    vec![first, s.output.clone()]
}

#[test]
fn pictures_keep_the_producers_a_game_added_and_the_frames_are_the_pages() {
    let baked = baked();
    let (frames, seen) = window(&baked);
    assert_eq!(seen, 2, "the window draws the mesh and the keeper");
    assert!(
        frames == page(&baked),
        "the window's frames differ from the page's"
    );
}
