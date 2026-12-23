//! Acceptance checks for retained text, supplied glyphs, and builder ordering.

mod common;

use common::*;
use exact_game_2d::*;
use exact_game_core::math::{Pose, Vec2};
use exact_game_core::*;
use exact_game_render_core::Place;
use exact_gpu_device::Capabilities;

fn supplied(id: u16, advance: f32, offset: f32) -> GlyphSet {
    GlyphSet::new(
        GlyphSetId::new(id),
        [10, 7],
        vec![255; 10 * 7 * 4],
        8.0,
        7.0,
        '?',
        vec![
            Glyph::new('?', [0, 0, 5, 7], advance, Vec2::new(offset, 0.0)),
            Glyph::new('A', [0, 0, 10, 7], advance, Vec2::new(offset, 0.0)),
        ],
    )
}

#[test]
fn pixel_shader_states_ties_away_from_zero_and_translates_world_for_parallax() {
    let pixel = PixelArt::new([16, 8]).snapping().parallax(1, 0.0);
    let mut renderer = exact_game_render_core::Renderer::new(Capabilities::default(), 1, 1);
    renderer.add(Sprites::without_atlas().pixel_art(pixel));
    let shader = &renderer.shaders()[0].text;
    assert!(!shader.contains("round(virtual_position)"));
    assert!(shader.contains("pixel_view_2d.camera"));
}

#[test]
fn builtin_set_is_zero_in_every_builder_order_and_zero_is_reserved() {
    let mut renderer = exact_game_render_core::Renderer::new(Capabilities::default(), 1, 1);
    renderer.add(
        Sprites::without_atlas()
            .glyph_set(supplied(7, 4.0, 0.0))
            .text(),
    );
    let duplicate = std::panic::catch_unwind(|| {
        Sprites::without_atlas()
            .glyph_set(supplied(0, 4.0, 0.0))
            .text()
    });
    assert!(duplicate.is_err(), "a game took reserved glyph set zero");
}

#[test]
fn text_and_numbers_share_the_printable_atlas() {
    let mut renderer = exact_game_render_core::Renderer::new(Capabilities::default(), 1, 1);
    renderer.add(Sprites::without_atlas().numbers().text());
    let shader = &renderer.shaders()[0].text;
    assert!(shader.contains("text_atlas"));
    assert!(!shader.contains("var digit_atlas"));
}

#[test]
fn invalid_glyph_images_refuse_before_allocation_and_combined_atlas_fits() {
    let invalid = GlyphSet::new(
        GlyphSetId::new(7),
        [65_536, 65_536],
        Vec::new(),
        8.0,
        7.0,
        '?',
        Vec::new(),
    );
    let panic = std::panic::catch_unwind(|| {
        let mut renderer = exact_game_render_core::Renderer::new(Capabilities::default(), 1, 1);
        renderer.add(Sprites::without_atlas().glyph_set(invalid).text());
    })
    .expect_err("overflowing image accepted");
    let message = panic
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| panic.downcast_ref::<&str>().map(|s| (*s).to_owned()))
        .unwrap();
    assert!(
        message.contains("four bytes per non-empty pixel"),
        "{message}"
    );

    let tall = GlyphSet::new(
        GlyphSetId::new(7),
        [1, 8_192],
        vec![255; 8_192 * 4],
        8.0,
        7.0,
        '?',
        vec![Glyph::new('?', [0, 0, 1, 1], 1.0, Vec2::ZERO)],
    );
    let mut renderer = exact_game_render_core::Renderer::new(Capabilities::default(), 1, 1);
    renderer.add(Sprites::without_atlas().glyph_set(tall).text());
    let shaders = renderer.shaders();
    let texture = shaders.first().expect("sprite shader");
    assert!(texture.text.contains("text_atlas"));
}

#[test]
fn negative_advance_is_refused_at_registration() {
    let panic = std::panic::catch_unwind(|| {
        let mut renderer = exact_game_render_core::Renderer::new(Capabilities::default(), 1, 1);
        renderer.add(
            Sprites::without_atlas()
                .glyph_set(supplied(7, -1.0, 0.0))
                .text(),
        );
    });
    assert!(panic.is_err(), "negative advance accepted");
}

#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Ink;
#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct CacheLabel {
    value: exact_game_core::data::Str<2>,
    shown: bool,
}
components! { saved: [Ink, CacheLabel], }

struct InkGame;
impl Game for InkGame {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_2d::list())
            .list(exact_game_render_core::list())
    }
    fn setup(world: &mut World, _: &()) {
        world.spawn((Ink, Transform(Pose::IDENTITY)));
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(read: &Read, present: &mut Present, _: &Settings) {
        present.each::<Ink>(read, |_, _, out| {
            out.look(Text::new("A", 8.0, [255; 4]).set(GlyphSetId::new(7)));
        });
    }
    fn view(_: &Read, view: &mut ViewTick) {
        view.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(32.0)));
    }
}

#[test]
fn text_summary_is_the_union_of_its_ink() {
    let mut sim = Sim::new::<InkGame>((), 1, Identity::default()).unwrap();
    let mut renderer = new_renderer(
        Sprites::without_atlas()
            .glyph_set(supplied(7, 1.0, -5.0))
            .text(),
        1,
    );
    let mut view = view(320, 320, 1.0);
    renderer.advance(&mut sim, &mut [&mut view], 0, &Settings::default());
    let report = renderer.report(&sim, &view, 1.0);
    let summary = report.seen.iter().find_map(describe_text).unwrap();
    let glyph = report
        .seen
        .iter()
        .find(|seen| describe(seen).is_some_and(|seen| seen.kind == DrawnKind::TextGlyph))
        .unwrap();
    assert!(
        summary.rect[0] <= glyph.placed.rect[0] && summary.rect[2] >= glyph.placed.rect[2],
        "summary {:?} excludes ink {:?}",
        summary.rect,
        glyph.placed.rect
    );
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn supplied_glyph_rgba_and_fractional_coverage_are_drawn() {
    use common::gpu::{attach, draw, open};
    let Some(mut device) = open("supplied glyph rgba") else {
        return;
    };
    attach(&mut device, 0, [320, 320]).unwrap();
    let mut set = supplied(7, 10.0, 0.0);
    for pixel in set.rgba.as_chunks_mut::<4>().0 {
        pixel.copy_from_slice(&[255, 0, 0, 127]);
    }
    let mut sim = Sim::new::<InkGame>((), 1, Identity::default()).unwrap();
    let mut renderer = new_renderer(Sprites::without_atlas().glyph_set(set).text(), 1);
    let mut view = view(320, 320, 1.0);
    renderer.advance(&mut sim, &mut [&mut view], 0, &Settings::default());
    let pixels = draw(
        &mut device,
        renderer.frame(&sim, &view, 1.0, target(0, 1)),
        0,
    )
    .unwrap();
    let center = pixels[155 * 320 + 165];
    assert!(
        (center[0] as i16 - 127).abs() <= 2 && center[1] == 0 && center[2] == 0,
        "{center:?}"
    );
}

struct Scoped;
impl Game for Scoped {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
            .list(exact_game_2d::list())
            .list(exact_game_render_core::list())
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(_: &Read, _: &mut Present, _: &Settings) {}
    fn view(_: &Read, view: &mut ViewTick) {
        view.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(16.0)));
        let text = if view.anchor("short").is_some() {
            "A"
        } else {
            "ABC"
        };
        view.instance("same")
            .look(Text::new(text, 1.0, [255; 4]))
            .look(Place(Pose::IDENTITY));
    }
}

fn glyphs(renderer: &exact_game_render_core::Renderer, sim: &Sim, view: &View) -> usize {
    renderer
        .report(sim, view, 1.0)
        .seen
        .iter()
        .filter(|seen| describe(seen).is_some_and(|seen| seen.kind == DrawnKind::TextGlyph))
        .count()
}

#[test]
fn retained_text_parts_are_keyed_by_scope_and_owner_in_both_orders() {
    for reverse in [false, true] {
        let mut sim = Sim::new::<Scoped>((), 1, Identity::default()).unwrap();
        let mut a = View::new(
            ViewId(1),
            Size {
                width: 128.0,
                height: 128.0,
            },
            1.0,
        );
        let mut b = View::new(
            ViewId(2),
            Size {
                width: 128.0,
                height: 128.0,
            },
            1.0,
        )
        .with_anchor("short", Rect::default());
        let mut renderer = new_renderer(Sprites::without_atlas().text(), 1);
        if reverse {
            renderer.advance(&mut sim, &mut [&mut b, &mut a], 0, &Settings::default());
        } else {
            renderer.advance(&mut sim, &mut [&mut a, &mut b], 0, &Settings::default());
        }
        a = a.with_anchor("short", Rect::default());
        sim.view(&mut a, &Settings::default());
        renderer.sync(&sim, &[&a]);
        assert_eq!(
            (glyphs(&renderer, &sim, &a), glyphs(&renderer, &sim, &b)),
            (1, 1)
        );
    }
}

#[cfg(debug_assertions)]
struct CacheGame;
#[cfg(debug_assertions)]
impl Game for CacheGame {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_2d::list())
            .list(exact_game_render_core::list())
    }
    fn setup(world: &mut World, _: &()) {
        world.spawn((
            CacheLabel {
                value: exact_game_core::data::Str::new("AB").unwrap(),
                shown: true,
            },
            Transform(Pose::IDENTITY),
        ));
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(read: &Read, present: &mut Present, _: &Settings) {
        present.each::<CacheLabel>(read, |_, label, out| {
            if label.shown {
                out.look(Text::new(label.value.as_str(), 1.0, [255; 4]));
            }
        });
    }
    fn view(_: &Read, view: &mut ViewTick) {
        view.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(16.0)));
    }
}

#[cfg(debug_assertions)]
fn cache_bound(fault: Option<Fault2d>) -> Check {
    let count = std::rc::Rc::new(std::cell::Cell::new(0));
    let mut producer = Sprites::without_atlas()
        .text()
        .watch_glyph_cache(count.clone());
    inject(&mut producer, fault);
    let mut renderer = new_renderer(producer, 1);
    let mut sim = Sim::new::<CacheGame>((), 1, Identity::default()).unwrap();
    let mut view = view(64, 64, 1.0);
    renderer.advance(&mut sim, &mut [&mut view], 0, &Settings::default());
    for turn in 0..10_000 {
        sim.edit(|world| {
            world.query::<&mut CacheLabel>().for_each(|mut label| {
                label.value =
                    exact_game_core::data::Str::new(if turn & 1 == 0 { "A" } else { "AB" })
                        .unwrap();
            })
        });
        renderer.advance(&mut sim, &mut [&mut view], 0, &Settings::default());
        ensure!(
            count.get() <= 3,
            "turn {turn} retained {} cache entries",
            count.get()
        );
    }
    sim.edit(|world| {
        world
            .query::<&mut CacheLabel>()
            .for_each(|mut label| label.shown = false)
    });
    renderer.advance(&mut sim, &mut [&mut view], 0, &Settings::default());
    ensure!(
        count.get() == 0,
        "whole look removal retained {} cache entries",
        count.get()
    );
    Ok(())
}

#[cfg(debug_assertions)]
#[test]
fn shrinking_and_removing_text_frees_cache_entries() {
    cache_bound(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_retired_text_cache_entries_are_refused() {
    refused(cache_bound(Some(Fault2d::LeakTextCache)), "retained");
}
