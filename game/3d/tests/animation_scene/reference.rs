//! Independent rigid geometry for device comparison of the animated vertex stage.
use exact_game_asset::animation::*;
use exact_game_asset::model::{self, NONE};
use exact_game_asset::skeleton::{compose, Matrix};
use exact_game_clips_indexed::{sample_nodes, InPlay};
use exact_game_core::math::{Pose, Vec3};

pub fn geometry(bytes: &[u8]) -> Vec<u8> {
    if bytes[5] == 1 {
        return bytes.to_vec();
    }
    let n = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
    bytes[40..40 + n].to_vec()
}

pub fn changed(bytes: &[u8], change: &str) -> Vec<u8> {
    let m = AnimatedModel::read(bytes).unwrap();
    let mut nodes: Vec<_> = (0..m.node_count()).map(|i| m.node(i).unwrap()).collect();
    let mut joints: Vec<_> = (0..m.joint_count()).map(|i| m.joint(i).unwrap()).collect();
    let mut bindings: Vec<_> = (0..m.geometry.counts()[2])
        .map(|i| m.binding(i).unwrap())
        .collect();
    let weights: Vec<_> = (0..m.geometry.counts()[0])
        .filter_map(|i| m.weights(i))
        .collect();
    let c = m.clip(0).unwrap();
    let mut curves: Vec<Vec<_>> = (0..m.node_count())
        .flat_map(|n| {
            (0..3).map(move |t| {
                let curve = c.curve(n, t).unwrap();
                (0..curve.len()).map(|k| curve.key(k).unwrap()).collect()
            })
        })
        .collect();
    match change {
        "inverse-bind" => {
            for j in &mut joints {
                j.inverse_bind = Matrix::IDENTITY;
            }
        }
        "scale" => nodes[0].rest.scale = Vec3::new(1.6, 0.7, 1.0),
        "weighted" => curves[4] = curves[1].clone(),
        "hinge" | "mirror" => {
            if change == "mirror" {
                nodes[0].rest.scale = Vec3::new(-1.0, 1.0, 1.0);
            }
            joints.clear();
            for b in &mut bindings {
                b.node = 0;
                b.weights = NONE;
            }
        }
        "step" => {
            for keys in &mut curves {
                for key in keys {
                    key.interpolation = 0;
                }
            }
        }
        "cubic" => {
            for keys in &mut curves {
                for key in keys {
                    key.interpolation = 2;
                }
            }
        }
        _ => {}
    }
    let clips = [Animation {
        name: if change == "id" { "absent" } else { "turn" },
        length: if change == "length" { 2 } else { 1 },
        curves: &curves,
    }];
    let mut geometry = geometry(bytes);
    if change == "mirror" {
        let material = 40
            + m.geometry.counts()[0] as usize * 36
            + m.geometry.counts()[1] as usize * 4
            + m.geometry.counts()[2] as usize * 48;
        geometry[material + 40..material + 44].copy_from_slice(&0u32.to_le_bytes());
    }
    if change == "scale" {
        let normal = Vec3::new(1.0, 1.0, 1.0).normalize_or_zero();
        for v in 0..m.geometry.counts()[0] as usize {
            for (n, f) in [normal.x, normal.y, normal.z].into_iter().enumerate() {
                geometry[40 + v * 36 + 12 + n * 4..40 + v * 36 + 16 + n * 4]
                    .copy_from_slice(&f.to_le_bytes());
            }
        }
    }
    write(
        &geometry,
        Motion {
            nodes: &nodes,
            joints: &joints,
            clips: if change == "no-motion" { &[] } else { &clips },
            bindings: &bindings,
            weights: if change == "hinge" || change == "mirror" {
                &[]
            } else {
                &weights
            },
        },
    )
    .unwrap()
}

pub fn matrices(bytes: &[u8], phase: f32) -> (Vec<Matrix>, Vec<Matrix>) {
    let m = AnimatedModel::read(bytes).unwrap();
    let mut poses = vec![Pose::IDENTITY; m.node_count() as usize];
    let mut worlds = vec![Matrix::IDENTITY; poses.len()];
    let mut palette = vec![Matrix::IDENTITY; m.joint_count() as usize];
    let entries = [InPlay {
        clip: m.clip(0).unwrap(),
        position: (phase * 65536.0) as u64,
        weight: 1.0,
    }];
    sample_nodes(m, &entries, 0, &mut poses).unwrap();
    compose(m, &poses, &mut worlds, &mut palette).unwrap();
    (worlds, palette)
}

pub fn frozen(bytes: &[u8], phase: f32, interpolate_composed: bool) -> Vec<u8> {
    let m = AnimatedModel::read(bytes).unwrap();
    let (mut worlds, mut palette) = matrices(bytes, phase);
    if interpolate_composed {
        let (a, b) = matrices(bytes, 0.0);
        let (c, d) = matrices(bytes, 1.0);
        for ((out, a), b) in worlds
            .iter_mut()
            .chain(&mut palette)
            .zip(a.iter().chain(&b))
            .zip(c.iter().chain(&d))
        {
            for r in 0..3 {
                for c in 0..4 {
                    out.0[r][c] = a.0[r][c] + (b.0[r][c] - a.0[r][c]) * phase;
                }
            }
        }
    }
    frozen_matrices(m, &worlds, &palette)
}

#[allow(dead_code)]
pub fn frozen_sampled(bytes: &[u8], sampled: exact_game_clips::Sampled<'_>) -> Vec<u8> {
    let m = AnimatedModel::read(bytes).unwrap();
    let entries: Vec<_> = sampled
        .entries_fixed()
        .map(|(clip, position, weight)| {
            let art = (0..m.clip_count())
                .find_map(|i| m.clip(i).filter(|c| c.id == clip.id().0))
                .unwrap();
            InPlay::paired(art, clip.id().0, clip.length(), position, weight).unwrap()
        })
        .collect();
    let mut poses = vec![Pose::IDENTITY; m.node_count() as usize];
    let mut worlds = vec![Matrix::IDENTITY; poses.len()];
    let mut palette = vec![Matrix::IDENTITY; m.joint_count() as usize];
    sample_nodes(m, &entries, 0, &mut poses).unwrap();
    compose(m, &poses, &mut worlds, &mut palette).unwrap();
    frozen_matrices(m, &worlds, &palette)
}

fn frozen_matrices(m: AnimatedModel<'_>, worlds: &[Matrix], palette: &[Matrix]) -> Vec<u8> {
    let g = m.geometry;
    let mut vertices = g.vertices().to_vec();
    let mut indices: Vec<_> = g
        .indices()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|v| u32::from_le_bytes(*v))
        .collect();
    let mut parts: Vec<_> = (0..g.counts()[2]).map(|i| g.part(i).unwrap()).collect();
    for (n, p) in parts.iter_mut().enumerate() {
        let binding = m.binding(n as u32).unwrap();
        p.bounds = [[f32::MAX; 3], [f32::MIN; 3]];
        if binding.weights == NONE {
            let m = worlds[binding.node as usize];
            let [x, y, z] = [0, 1, 2].map(|c| Vec3::new(m.0[0][c], m.0[1][c], m.0[2][c]));
            if x.dot(y.cross(z)) < 0.0 {
                for triangle in indices
                    [p.indices[0] as usize..(p.indices[0] + p.indices[1]) as usize]
                    .as_chunks_mut::<3>()
                    .0
                {
                    triangle.swap(1, 2);
                }
            }
        }
        for v in 0..p.vertices[1] {
            let at = (p.vertices[0] + v) as usize * 36;
            let scalar = |i| f32::from_le_bytes(vertices[at + i..at + i + 4].try_into().unwrap());
            let position = Vec3::new(scalar(0), scalar(4), scalar(8));
            let normal = Vec3::new(scalar(12), scalar(16), scalar(20));
            let matrix = if binding.weights == NONE {
                worlds[binding.node as usize]
            } else {
                let w = m.weights(binding.weights + v).unwrap();
                Matrix(std::array::from_fn(|r| {
                    std::array::from_fn(|c| {
                        (0..4)
                            .map(|i| palette[w.joints[i] as usize].0[r][c] * w.weights[i])
                            .sum()
                    })
                }))
            };
            let position = matrix.point(position);
            let [x, y, z] =
                [0, 1, 2].map(|c| Vec3::new(matrix.0[0][c], matrix.0[1][c], matrix.0[2][c]));
            let outward = if x.dot(y.cross(z)) < 0.0 { -1.0 } else { 1.0 };
            let normal = ((y.cross(z) * normal.x + z.cross(x) * normal.y + x.cross(y) * normal.z)
                * outward)
                .normalize_or_zero();
            let values = [
                position.x, position.y, position.z, normal.x, normal.y, normal.z,
            ];
            for (n, f) in values.into_iter().enumerate() {
                vertices[at + n * 4..at + n * 4 + 4].copy_from_slice(&f.to_le_bytes());
            }
            for (n, f) in values[..3].iter().enumerate() {
                p.bounds[0][n] = p.bounds[0][n].min(*f);
                p.bounds[1][n] = p.bounds[1][n].max(*f);
            }
        }
    }
    model::write(
        &vertices,
        &indices,
        &parts,
        &(0..g.counts()[3])
            .map(|i| g.material(i).unwrap())
            .collect::<Vec<_>>(),
        &(0..g.counts()[4])
            .map(|i| g.node(i).unwrap())
            .collect::<Vec<_>>(),
        &[],
    )
    .unwrap()
}

pub fn crowd() -> Vec<u8> {
    let arm = super::animation_scene::record();
    let m = AnimatedModel::read(&arm).unwrap();
    let g = m.geometry;
    let geometry = model::write(
        g.vertices(),
        &[0, 1, 2],
        &[g.part(0).unwrap()],
        &[g.material(0).unwrap()],
        &vec![g.node(0).unwrap(); 64],
        &[],
    )
    .unwrap();
    let nodes: Vec<_> = (0..64)
        .map(|i| RigNode {
            parent: NONE,
            source: i,
            name: "joint",
            rest: Pose::IDENTITY,
        })
        .collect();
    let joints: Vec<_> = (0..64)
        .map(|i| Joint {
            node: i,
            parent: NONE,
            inverse_bind: Matrix::IDENTITY,
        })
        .collect();
    let curves: Vec<_> = (0..64)
        .flat_map(|_| {
            (0..3).map(|t| {
                let c = m.clip(0).unwrap().curve(0, t).unwrap();
                (0..c.len()).map(|i| c.key(i).unwrap()).collect()
            })
        })
        .collect();
    write(
        &geometry,
        Motion {
            nodes: &nodes,
            joints: &joints,
            clips: &[Animation {
                name: "turn",
                length: 1,
                curves: &curves,
            }],
            bindings: &[m.binding(0).unwrap()],
            weights: &(0..3).map(|i| m.weights(i).unwrap()).collect::<Vec<_>>(),
        },
    )
    .unwrap()
}

/// One reflected influence leaves its vertex and normal unchanged; the other
/// vertices use identity influences. Every cyclic index order has one front.
pub fn mixed_mirror(first: usize) -> Vec<u8> {
    let arm = super::animation_scene::record();
    let m = AnimatedModel::read(&arm).unwrap();
    let mut vertices = m.geometry.vertices().to_vec();
    for (i, position) in [[0.0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]
        .into_iter()
        .enumerate()
    {
        for (n, value) in position.into_iter().chain([0.0, 0.0, 1.0]).enumerate() {
            vertices[i * 36 + n * 4..i * 36 + n * 4 + 4].copy_from_slice(&value.to_le_bytes());
        }
    }
    let mut material = m.geometry.material(0).unwrap();
    material.flags = 0;
    let mut part = m.geometry.part(0).unwrap();
    part.bounds = [[0.0; 3], [1.0, 1.0, 0.0]];
    let geometry = model::write(
        &vertices,
        &std::array::from_fn::<_, 3, _>(|i| ((i + first) % 3) as u32),
        &[part],
        &[material],
        &(0..m.geometry.counts()[4])
            .map(|i| m.geometry.node(i).unwrap())
            .collect::<Vec<_>>(),
        &[],
    )
    .unwrap();
    let nodes: Vec<_> = (0..m.node_count())
        .map(|source| RigNode {
            parent: NONE,
            source,
            name: "joint",
            rest: Pose::IDENTITY,
        })
        .collect();
    let mut mirror = Matrix::IDENTITY;
    mirror.0[0][0] = -1.0;
    let joints = [mirror, Matrix::IDENTITY]
        .into_iter()
        .enumerate()
        .map(|(node, inverse_bind)| Joint {
            node: node as u32,
            parent: NONE,
            inverse_bind,
        })
        .collect::<Vec<_>>();
    let weights = [0, 1, 1].map(|joint| Weights {
        joints: [joint, 0, 0, 0],
        weights: [1.0, 0.0, 0.0, 0.0],
    });
    write(
        &geometry,
        Motion {
            nodes: &nodes,
            joints: &joints,
            clips: &[Animation {
                name: "turn",
                length: 1,
                curves: &vec![vec![]; nodes.len() * 3],
            }],
            bindings: &[Binding {
                node: 0,
                weights: 0,
            }],
            weights: &weights,
        },
    )
    .unwrap()
}
