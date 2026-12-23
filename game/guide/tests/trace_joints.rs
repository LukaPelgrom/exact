//! Runs the spatial guide's joint tracing code against a full sample.
use exact_game_asset::{Refused, animation::AnimatedModel, model::NONE, skeleton::Matrix};
use exact_game_clips::FrameClips;
use exact_game_clips_indexed::{InPlay, sample_nodes};
use exact_game_core::math::Pose;

/// A node and the place of its parent in the same list.
type Step = (u32, Option<usize>);

fn path_to(parent: impl Fn(u32) -> u32, wanted: &[u32]) -> Vec<Step> {
    let mut nodes = Vec::new();
    for &node in wanted {
        let mut at = node;
        while at != NONE {
            nodes.push(at);
            at = parent(at);
        }
    }
    nodes.sort_unstable();
    nodes.dedup();
    let place = |node| nodes.binary_search(&node).ok();
    nodes.iter().map(|&n| (n, place(parent(n)))).collect()
}

/// Writes one matrix per step for the first phase, then for the next phase.
fn trace(
    rig: AnimatedModel<'_>,
    path: &[Step],
    clips: &FrameClips,
    phases: &[f32],
    out: &mut [Matrix],
) -> Result<(), Refused> {
    if path.len().checked_mul(phases.len()) != Some(out.len()) {
        return Err(Refused::Length);
    }
    if !phases.iter().all(|phase| (0.0..=1.0).contains(phase)) {
        return Err(Refused::Field);
    }
    let unused = InPlay {
        clip: rig.clip(0).ok_or(Refused::Absent)?,
        position: 0,
        weight: 0.0,
    };
    let mut playing = [unused; 3];
    for (slot, clip) in playing.iter_mut().zip(clips.at(0.0_f32)) {
        let art = (0..rig.clip_count())
            .filter_map(|i| rig.clip(i))
            .find(|art| art.id == clip.id)
            .ok_or(Refused::Absent)?;
        *slot = InPlay::paired(art, clip.id, clip.length, 0, 0.0)?;
    }
    for (k, &phase) in phases.iter().enumerate() {
        let out = &mut out[k * path.len()..][..path.len()];
        for (slot, clip) in playing.iter_mut().zip(clips.at(phase)) {
            (slot.position, slot.weight) = (clip.position, clip.weight);
        }
        for (i, &(node, parent)) in path.iter().enumerate() {
            let mut local = [Pose::IDENTITY];
            sample_nodes(rig, &playing, node, &mut local)?;
            let local = Matrix::of(local[0]);
            let matrix = parent.map_or(local, |p| out[p].times(local));
            if !matrix.0.iter().flatten().all(|v| v.is_finite()) {
                return Err(Refused::Field);
            }
            out[i] = matrix;
        }
    }
    Ok(())
}

use exact_game_asset::animation::{self, Animation, CurveKey, Motion, RigNode};
use exact_game_asset::skeleton::compose;
use exact_game_clips::{
    Blending, Clip, ClipId, Fading, Library, Mode, Playback, Playing, Space, SpaceId,
};
use exact_game_core::Curve;
use exact_game_core::math::{Quat, Vec3};

const PHASES: [f32; 6] = [0.0, 0.2, 0.4, 0.5, 0.9, 1.0];

/// Two keys that turn and move each node differently in each clip.
fn keys(clip: usize, node: usize, track: usize) -> Vec<CurveKey> {
    let key = |tick: u32| {
        let turn = (tick as usize + node + clip * 3) as f32 * 0.1;
        let q = Quat::from_axis_angle(Vec3::Z, turn);
        CurveKey {
            tick,
            interpolation: 1,
            value: match track {
                1 => [q.x, q.y, q.z, q.w],
                _ => [turn + 1.0, 1.0, 1.0, 0.0],
            },
            out: [0.0; 4],
            into: [0.0; 4],
        }
    };
    vec![key(0), key(12)]
}

/// A recorded model rigged as two arms under one chest, with no palette joints.
fn arms(initial_hip_scale: f32) -> Vec<u8> {
    let hex = include_str!("../../clips/tests/fixtures/indexed.hex");
    let digits: Vec<u8> = hex.bytes().filter(u8::is_ascii_hexdigit).collect();
    let bytes: Vec<u8> = digits
        .chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect();
    let model = AnimatedModel::read(&bytes).unwrap();
    let count = model.node_count() as usize;
    let nodes: Vec<_> = (0..count)
        .map(|node| RigNode {
            parent: *[NONE, 0, 1, 2, 3, 1, 5, 6].get(node).unwrap_or(&0),
            ..model.node(node as u32).unwrap()
        })
        .collect();
    let mut curves = [0, 1].map(|clip| {
        (0..count * 3)
            .map(|row| keys(clip, row / 3, row % 3))
            .collect::<Vec<_>>()
    });
    curves[0][2][0].value[0] = initial_hip_scale;
    let clips = [("one", &curves[0]), ("two", &curves[1])].map(|(name, curves)| Animation {
        name,
        length: 12,
        curves,
    });
    let geometry = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
    let motion = Motion {
        nodes: &nodes,
        joints: &[],
        clips: &clips,
        bindings: &[model.binding(0).unwrap()],
        weights: &[],
    };
    animation::write(&bytes[40..40 + geometry], motion).unwrap()
}

fn library(names: &[&str]) -> Library {
    let clips = names
        .iter()
        .map(|name| Clip::build(name, 12).finish().unwrap());
    let points = [0, names.len() - 1].map(|i| (i as f32, ClipId::of(names[i])));
    let spaces = match names.len() {
        1 => vec![],
        _ => vec![Space::line("mix", &points)],
    };
    Library::new(clips.collect(), spaces).unwrap()
}

fn full(rig: AnimatedModel<'_>, clips: &FrameClips, phase: f32) -> Result<Vec<Matrix>, Refused> {
    let playing: Vec<_> = clips
        .at(phase)
        .map(|clip| {
            let art = (0..rig.clip_count())
                .find_map(|i| rig.clip(i).filter(|art| art.id == clip.id))
                .unwrap();
            InPlay::paired(art, clip.id, clip.length, clip.position, clip.weight).unwrap()
        })
        .collect();
    let mut poses = vec![Pose::IDENTITY; rig.node_count() as usize];
    let mut worlds = vec![Matrix::IDENTITY; poses.len()];
    sample_nodes(rig, &playing, 0, &mut poses)?;
    compose(rig, &poses, &mut worlds, &mut [])?;
    Ok(worlds)
}

fn agrees(rig: AnimatedModel<'_>, clips: &FrameClips, path: &[Step]) -> bool {
    let mut out = vec![Matrix::IDENTITY; path.len() * PHASES.len()];
    trace(rig, path, clips, &PHASES, &mut out).unwrap();
    PHASES.iter().enumerate().all(|(k, &phase)| {
        let worlds = full(rig, clips, phase).unwrap();
        path.iter()
            .zip(&out[k * path.len()..])
            .all(|(step, matrix)| *matrix == worlds[step.0 as usize])
    })
}

#[test]
fn traced_wrists_equal_a_full_sample() {
    let bytes = arms(1.0);
    let clips = library(&["one", "two"]);
    let rig = AnimatedModel::read(&bytes).unwrap();
    let mut path = path_to(|node| rig.parent(node).unwrap(), &[3, 6, 3]);
    let mut from = Playing::new(ClipId::of("one"), Mode::Loop);
    from.seek(11 << 16);
    let to = Playing::new(ClipId::of("two"), Mode::Once);
    let fade = Fading {
        from,
        elapsed: 2,
        ticks: 5,
        ease: Curve::Linear,
    };
    let run = FrameClips::read(&clips, Playback::Playing(&from));
    let fade = FrameClips::read(&clips, Playback::Fading(&to, &fade));
    let mix = Blending::new(SpaceId::of("mix"), [0.4, 0.0]);
    let mix = FrameClips::read(&clips, Playback::Blending(&mix));
    assert!(agrees(rig, &run, &path));
    assert!(agrees(rig, &fade, &path));
    assert!(agrees(rig, &mix, &path));
    assert_eq!(mix.at(0.5_f32).count(), 2);

    let mut out = [Matrix::IDENTITY; 6];
    for phase in [f32::NAN, f32::INFINITY, -0.5, 1.5] {
        let refused = trace(rig, &path, &fade, &[phase], &mut out);
        assert_eq!(refused, Err(Refused::Field));
    }
    let short = trace(rig, &path, &run, &[0.5], &mut out[..5]);
    assert_eq!(short, Err(Refused::Length));
    assert_eq!(trace(rig, &[], &run, &PHASES, &mut []), Ok(()));
    let other = FrameClips::read(
        &library(&["other"]),
        Playback::Playing(&Playing::new(ClipId::of("other"), Mode::Loop)),
    );
    let absent = trace(rig, &path, &other, &[0.5], &mut out);
    assert_eq!(absent, Err(Refused::Absent));

    // The second arm hung from the hips must not pass for one on the chest.
    path[4].1 = Some(0);
    assert!(!agrees(rig, &fade, &path));
}

#[test]
fn finite_keys_can_overflow_when_the_hips_scale_the_chest_offset() {
    let bytes = arms(f32::MAX);
    let rig = AnimatedModel::read(&bytes).unwrap();
    let path = path_to(|node| rig.parent(node).unwrap(), &[3, 6]);
    let playing = Playing::new(ClipId::of("one"), Mode::Once);
    let clips = FrameClips::read(&library(&["one"]), Playback::Playing(&playing));
    let mut out = [Matrix::IDENTITY; 6];
    assert_eq!(full(rig, &clips, 0.0), Err(Refused::Field));
    assert_eq!(
        trace(rig, &path, &clips, &[0.0], &mut out),
        Err(Refused::Field)
    );
}

#[test]
fn the_guide_shows_the_code_tested_here() {
    let guide = include_str!("../SPATIAL.md");
    let (_, section) = guide
        .split_once("\n## Trace both hands through a swing\n")
        .unwrap();
    let (_, code) = section.split_once("```rust\n").unwrap();
    let (code, _) = code.split_once("\n// Hips 0").unwrap();
    assert!(include_str!("trace_joints.rs").contains(code));
}
