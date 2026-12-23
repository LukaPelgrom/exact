//! A picture from a file is drawn about its centre unless it names its own
//! pivot (LLP 1183.006 B3, B9). A whole picture and a grid's cell, of odd and
//! even sizes and flipped, draw the pixels the tree drew before named
//! rectangles were drawn about their pivots: `pivots.reference` holds them,
//! made on this machine's adapter from the tree as it was then. A named
//! rectangle, of odd and even sizes and flipped, is drawn about the pivot it
//! states, as the same texels of a computed atlas drawn about that pivot are.
//! Not run without an adapter.

mod support;

use exact_game_2d::{Atlas, Sprite, Sprites};
#[cfg(debug_assertions)]
use exact_game_asset::record::ReadSeed;
use exact_game_asset::{assets, Picture, Rectangle, Shelf};
use exact_game_asset_bake::{bake_dir, Seeds};
use exact_game_core::authoring::describe;
use exact_game_core::math::{Pose, Vec2};
use exact_game_core::{
    components, Camera, Data, Game, Identity, Input, Lens, Present, Read, Registration, Settings,
    ViewTick, World,
};
use exact_game_native::{Display, Gpu, Shown, Start, VIEW};
use exact_game_render_core::Renderer;
use std::path::{Path, PathBuf};
use support::{pixels, png};

assets! {
    ONE: Picture = "one.png";
    ODD: Picture = "odd.png";
    EVEN: Picture = "even.png";
    CELLS_ODD: Picture = "cells-odd.png";
    CELLS_EVEN: Picture = "cells-even.png";
    NAMED_ODD: Rectangle = "named.png#odd";
    NAMED_EVEN: Rectangle = "named.png#even";
}

/// The named rectangles of `named.png`, seven by five: each rectangle and the
/// pivot it states, in its pixels from its top left corner.
const NAMED: [(Rectangle, [u32; 4], [u32; 2], bool); 3] = [
    (NAMED_ODD, [0, 0, 5, 5], [1, 4], false),
    (NAMED_EVEN, [5, 0, 2, 4], [1, 3], false),
    (NAMED_ODD, [0, 0, 5, 5], [1, 4], true),
];
const NAMED_IMPORT: &[u8] = b"rect \"odd\" 0 0 5 5 pivot 1 4\nrect \"even\" 5 0 2 4 pivot 1 3\n";

/// Each picture, its size and its grid.
const PICTURES: [(Picture, &str, [u32; 2], [u32; 2]); 5] = [
    (ONE, "one.png", [1, 1], [1, 1]),
    (ODD, "odd.png", [5, 7], [1, 1]),
    (EVEN, "even.png", [6, 4], [1, 1]),
    (CELLS_ODD, "cells-odd.png", [10, 7], [2, 1]),
    (CELLS_EVEN, "cells-even.png", [8, 4], [2, 1]),
];

/// The cases: a picture, its frame, and whether it is flipped across.
const CASES: [(&str, usize, u32, bool); 8] = [
    ("one", 0, 0, false),
    ("odd", 1, 0, false),
    ("odd-flipped", 1, 0, true),
    ("even", 2, 0, false),
    ("cells-odd-0", 3, 0, false),
    ("cells-odd-1", 3, 1, false),
    ("cells-even-1", 4, 1, false),
    ("cells-even-flipped", 4, 0, true),
];

const SIDE: u32 = 64;

/// What a run shows: case `case`, a texel two units across; past the cases,
/// a named rectangle, from the file or, `computed`, from the atlas.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
struct Case {
    case: u32,
    computed: bool,
}

components! { saved: [Case], }

struct Pivots;

impl Game for Pivots {
    type Args = Case;
    fn registration() -> Registration {
        let registration = Registration::new()
            .list(list())
            .list(exact_game_2d::list())
            .list(exact_game_render_core::list());
        exact_game_asset::register(registration)
    }
    fn setup(w: &mut World, case: &Case) {
        w.spawn((*case,));
    }
    fn tick(_: &mut World, _: &Input, _: &Case) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Case>(w, |_, case, out| {
            let named = (case.case as usize).checked_sub(CASES.len());
            if let Some((rect, [x, y, w, h], [px, py], flip)) = named.map(|i| NAMED[i]) {
                let size = Vec2::new(w as f32 * 2.0, h as f32 * 2.0);
                let sprite = match case.computed {
                    true => {
                        let pivot = Vec2::new(px as f32 / w as f32, 1.0 - py as f32 / h as f32);
                        let pivot = Vec2::new([pivot.x, 1.0 - pivot.x][usize::from(flip)], pivot.y);
                        Sprite::rect(x, y, w, h, size).pivot(pivot)
                    }
                    false => Sprite::of(rect).size(size),
                };
                out.look(sprite.flip([flip, false]));
                return;
            }
            let (_, picture, frame, flip) = CASES[case.case as usize];
            let (handle, _, [w, h], [cols, rows]) = PICTURES[picture];
            let size = Vec2::new((w / cols) as f32 * 2.0, (h / rows) as f32 * 2.0);
            let sprite = Sprite::of(handle).frame(frame).size(size);
            out.look(sprite.flip([flip, false]));
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(32.0)));
    }
}

const IDENTITY: Identity = Identity {
    logic: 0x7069_766f_7473,
    content: 0,
};

/// The pictures, baked nearest into a directory of `tag`'s.
fn baked(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("easel-pivots-{}-{tag}", std::process::id()));
    let (assets, out) = (root.join("assets"), root.join("out"));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&assets).expect("a directory");
    std::fs::write(assets.join("manifest"), b"layer 32\nfilter nearest\n").expect("a file");
    let named = png(7, 5, &pixels(7, 5));
    std::fs::write(assets.join("named.png"), named).expect("a file");
    std::fs::write(assets.join("named.png.import"), NAMED_IMPORT).expect("a file");
    for (_, name, [w, h], [cols, rows]) in PICTURES {
        std::fs::write(assets.join(name), png(w, h, &pixels(w, h))).expect("a file");
        if cols * rows > 1 {
            let grid = format!("grid {cols} {rows}\n");
            std::fs::write(assets.join(format!("{name}.import")), grid).expect("a file");
        }
    }
    let mut d = describe::<Pivots, ()>().expect("a description");
    d.declare(ASSETS);
    let done = bake_dir(&assets, &out, d.assets, vec![], d.hz, Seeds::default());
    done.unwrap_or_else(|e| panic!("{e:?}"));
    out
}

type Add = fn(&mut Renderer, &Shelf);

/// Sprites whose computed atlas holds the named rectangles' picture.
fn add(renderer: &mut Renderer, shelf: &Shelf) {
    let atlas = Atlas::from_rgba([7, 5], pixels(7, 5));
    renderer.add(Sprites::new(atlas).pictures(shelf));
}

/// The seed: every picture drawn about its rectangle's pivot.
#[cfg(debug_assertions)]
fn every(renderer: &mut Renderer, shelf: &Shelf) {
    shelf.seed(ReadSeed::PivotEveryPicture);
    add(renderer, shelf);
}

/// The picture this machine's adapter draws of `case`; none where it has none.
fn drawn(baked: &Path, case: Case, add: Add) -> Option<Vec<u8>> {
    let mut gpu = Gpu::offscreen([SIDE; 2]).ok()?;
    let start = Start::<Pivots>::new(IDENTITY, case).pictures(baked, add);
    let mut s = start.session(None).expect("a session");
    s.attach(VIEW, [SIDE as f32; 2], 1.0).expect("a view");
    while !s.arrived() {
        s.advance(0).expect("a step");
        gpu.show(s.upload().expect("an upload"), false)
            .expect("shown");
    }
    match gpu.show(s.frame(VIEW, 1.0).expect("a frame").0, true) {
        Ok(Shown::Done(Some(picture))) => Some(picture),
        other => panic!("no picture: {other:?}"),
    }
}

/// A picture's line: the box of its pixels not clear, and the FNV-1a hash of
/// every byte.
fn line(name: &str, picture: &[u8]) -> String {
    let mut found = [u32::MAX, u32::MAX, 0, 0];
    for (i, p) in picture.as_chunks::<4>().0.iter().enumerate() {
        if p[3] != 0 && p[..3] != [0, 0, 0] {
            let (x, y) = (i as u32 % SIDE, i as u32 / SIDE);
            found = [
                found[0].min(x),
                found[1].min(y),
                found[2].max(x),
                found[3].max(y),
            ];
        }
    }
    let hash = picture.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3)
    });
    let [x0, y0, x1, y1] = found;
    format!("{name} {x0} {y0} {x1} {y1} {hash:016x}")
}

/// Each case's line as drawn now, against the reference; none without an
/// adapter.
fn lines(tag: &str, add: Add) -> Option<Vec<String>> {
    let out = baked(tag);
    let mut lines = vec![];
    for (i, (name, ..)) in CASES.iter().enumerate() {
        let case = Case {
            case: i as u32,
            computed: false,
        };
        lines.push(line(name, &drawn(&out, case, add)?));
    }
    Some(lines)
}

fn reference() -> Vec<String> {
    let text = include_str!("pivots.reference");
    text.lines().map(String::from).collect()
}

#[test]
fn a_whole_picture_and_a_grids_cell_keep_the_centre_they_had() {
    if let Some(lines) = lines("centre", add) {
        assert_eq!(lines, reference());
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_every_picture_drawn_about_its_rectangles_pivot_is_refused() {
    if let Some(lines) = lines("every", every) {
        assert_ne!(lines, reference());
    }
}

#[test]
fn a_named_rectangle_is_drawn_about_its_stated_pivot() {
    let out = baked("named");
    for i in 0..NAMED.len() {
        let case = |computed| Case {
            case: (CASES.len() + i) as u32,
            computed,
        };
        let Some(file) = drawn(&out, case(false), add) else {
            return;
        };
        assert!(
            file.as_chunks::<4>().0.iter().any(|p| p[..3] != [0, 0, 0]),
            "drawn"
        );
        assert_eq!(
            Some(file),
            drawn(&out, case(true), add),
            "named rectangle {i}"
        );
    }
}
