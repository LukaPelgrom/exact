use exact_game_fx::*;

const FRAMES: &[Frame] = &[
    Frame::Cell(2),
    Frame::Rect([1, 2, 3, 4]),
    Frame::Picture {
        picture: Picture(42),
        frame: 3,
    },
];
effects! { hz: 60; pub FLIPBOOK = Effect::burst(1).life(2).frames(FRAMES); }

#[test]
fn constant_regions_keep_the_payload_size_and_runtime_meaning() {
    let (table, bytes) = EFFECTS.compile(60, 4).unwrap().into_parts();
    let (runtime, expected) = (&**EFFECTS).compile(60, 4).unwrap().into_parts();
    assert_eq!(table.rows(), runtime.rows());
    assert_eq!(bytes, expected);
    assert_eq!(bytes[0].len(), 192);
    assert_eq!(
        table.rows()[0].0.definition,
        Definition::Framed(Effect::burst(1).life(2), FRAMES)
    );
}

#[cfg(debug_assertions)]
fn frame_runs(seed: bool) {
    const ONE: &[Frame] = &[Frame::Cell(0)];
    const EIGHT: &[Frame] = &[Frame::Cell(0); 8];
    for frames in [ONE, EIGHT] {
        let table = Table::build(
            &[Named::new(
                "frames",
                Effect::burst(1).frames(frames).definition(),
            )],
            60,
            1,
        )
        .unwrap();
        let mut payloads = table
            .effect(Id(0))
            .unwrap()
            .payload()
            .as_chunks::<48>()
            .0
            .to_vec();
        let mut visits = 0;
        let mut resolve = |_| {
            visits += 1;
            [7; 48]
        };
        table.pack_regions(&mut payloads, &mut resolve);
        if seed {
            table.pack_regions(&mut payloads, &mut resolve);
        }
        assert_eq!(visits, frames.len(), "one resolution per frame");
        assert_eq!(payloads.len(), 4 + frames.len());
        assert_eq!(
            u32::from_le_bytes(payloads[2][44..48].try_into().unwrap()),
            4
        );
        assert!(payloads[4..].iter().all(|p| *p == [7; 48]));
    }
}
#[cfg(debug_assertions)]
#[test]
fn frame_runs_visit_each_frame_once_at_one_and_eight_frames() {
    frame_runs(false);
}
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "one resolution per frame")]
fn seeded_duplicate_resolution_is_refused() {
    frame_runs(true);
}

fn empty_frames(seed: bool) {
    let row = Named::new("empty-frames", Effect::burst(1).frames(&[]).definition());
    let refusal = Table::build(&[row], 60, 1).unwrap_err();
    let fix = if seed {
        "use cells inside the atlas"
    } else {
        refusal.fix
    };
    assert_eq!(refusal.effect, "empty-frames");
    assert_eq!(fix, "pass at least one frame");
}
#[test]
fn empty_frames_name_the_missing_frame() {
    empty_frames(false);
}
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "pass at least one frame")]
fn seeded_empty_frames_with_atlas_remedy_is_refused() {
    empty_frames(true);
}
