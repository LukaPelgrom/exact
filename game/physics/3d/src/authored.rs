use super::*;

pub(super) type Physics = Physics3D;
pub(super) type Mass = MassProps3D;
pub(super) type Rigid = RigidBody3D;
pub(super) type Velocity = Velocity3D;
pub(super) type Forces = Forces3D;
pub(super) type Joint = Joint3D;
pub(super) type Spin = V;
/// A spatial body's symmetric central inertia, in `xx, yy, zz, xy, xz, yz`
/// order, as the mass row stores its inverse.
pub type Inertia = [f32; 6];
pub(super) use super::body::rigid_pose;
pub(super) use exact_game_physics_core::check_vec3 as finite_vector;

pub(super) fn finite_spin(spin: Spin) -> Result<Spin, StepError> {
    finite_vector(spin)
}

pub(super) fn position(pose: Pose) -> V {
    pose.translation
}

pub(super) fn read_body(w: &World, root: Entity) -> Result<Body, StepError> {
    let dt = w
        .try_resource::<PhysicsConfig>()
        .ok_or(StepError::Invalid("physics resources not set"))?
        .dt;
    Body::read(w, root, dt)
}

/// The spatial tier reads a root's mass from its row alone.
pub(super) fn effective_mass(_: &World, _: Entity, _: Motion) -> Result<Option<Mass>, StepError> {
    Ok(None)
}

pub(super) fn velocity(linear: V, angular: Spin) -> Result<Velocity, StepError> {
    Ok(Velocity {
        linear: array(finite_vector(linear)?),
        angular: array(finite_spin(angular)?),
        ..Velocity::default()
    })
}

pub(super) fn forces(force: V, torque: Spin) -> Result<Forces, StepError> {
    Ok(Forces {
        force: array(finite_vector(force)?),
        torque: array(finite_spin(torque)?),
    })
}

pub(super) fn force_vector(force: Forces) -> V {
    vec3(force.force)
}

pub(super) fn force_spin(force: Forces) -> Spin {
    vec3(force.torque)
}

pub(super) fn moment(arm: V, force: V) -> Spin {
    arm.cross(force)
}

pub(super) fn angular_response(body: &Body, torque: Spin) -> Spin {
    mul_vec(body.inertia, torque)
}

pub(super) fn shape_geometry(
    w: &World,
    shape: BodyShape,
    motion: Motion,
) -> Result<Geometry, StepError> {
    let (collider, reference) = shape.rows();
    valid(
        motion == Motion::Static || reference.is_none_or(|r| r.table_kind != 2),
        "static terrain body",
    )?;
    let table = reference.and_then(|_| w.try_resource::<Shapes3D>());
    Geometry::from_shape(collider, reference, table.as_deref(), motion as u8)
        .map_err(|_| StepError::Invalid("body shape"))
}

pub(super) fn validate_mass(mass: Mass, motion: Motion) -> Result<(), StepError> {
    valid(
        finite_vector(vec3(mass.local_centre)).is_ok()
            && mass.inv_mass.is_finite()
            && mass.inv_mass >= 0.
            && (motion != Motion::Dynamic || mass.inv_mass > 0.),
        "body mass properties",
    )?;
    body::validate_inertia(mass.inv_inertia)
}

pub(super) fn automatic_mass(
    parts: &[(BodyShape, Geometry)],
    density: f32,
) -> Result<Mass, StepError> {
    // Every length is taken at a power-of-two scale that brings the assembly
    // to unit size, and the moments are scaled back in binary64: a product
    // that would underflow or overflow at the authored size cannot.
    let reach = parts
        .iter()
        .map(|(shape, geometry)| shape.pose.translation.length() + geometry.reach(V::ZERO))
        .fold(0f32, f32::max);
    let k = if reach > 0. && reach.is_finite() {
        -(reach.log2().floor() as i32).clamp(-60, 60)
    } else {
        0
    };
    let scale = 2f32.powi(k);
    let solids: Vec<_> = parts
        .iter()
        .filter(|(shape, _)| !shape.sensor)
        .filter_map(|(shape, geometry)| {
            let mut solid = geometry.volume_moment(scale)?;
            let at = Pose {
                translation: shape.pose.translation * scale,
                ..shape.pose
            };
            solid.centre = at.transform(solid.centre);
            solid.inertia = world_inv_inertia(shape.pose.rotation, solid.inertia);
            Some(solid)
        })
        .collect();
    if solids.is_empty() {
        return Ok(Mass::default());
    }
    let volume: f32 = solids.iter().map(|solid| solid.volume).sum();
    let weighted = solids
        .iter()
        .fold(V::ZERO, |sum, solid| sum + solid.centre * solid.volume);
    let centre = weighted / volume;
    let mut inertia = [0.; 6];
    for solid in solids {
        let [x, y, z] = array(solid.centre - centre);
        let shift = [
            y * y + z * z,
            x * x + z * z,
            x * x + y * y,
            -x * y,
            -x * z,
            -y * z,
        ];
        for (i, sum) in inertia.iter_mut().enumerate() {
            *sum += solid.inertia[i] + solid.volume * shift[i];
        }
    }
    let density = f64::from(density);
    let mass = (density * f64::from(volume) * 2f64.powi(-3 * k)) as f32;
    valid(mass.is_finite() && mass > 0., "body mass properties")?;
    let tensor = inertia.map(|x| round_if_normal(density * f64::from(x)));
    let back = 2f64.powi(5 * k);
    let inverse = invert(tensor)
        .ok_or(StepError::Invalid("body central inertia"))?
        .map(|x| norm_zero((round_if_normal(x) * back) as f32));
    for x in inverse {
        valid(x.is_finite(), "body central inertia")?;
    }
    Ok(Mass {
        local_centre: array(finite_vector(centre / scale)?),
        inv_mass: mass.recip(),
        inv_inertia: inverse,
    })
}

// Keep binary32 rounding for ordinary bodies. Either the density product
// or its inverse can exceed that range before the final scale (LLP 1188 D1).
fn round_if_normal(x: f64) -> f64 {
    let rounded = x as f32;
    if rounded.is_normal() {
        f64::from(rounded)
    } else {
        x
    }
}

fn invert([xx, yy, zz, xy, xz, yz]: [f64; 6]) -> Option<[f64; 6]> {
    let adj = [
        yy * zz - yz * yz,
        xx * zz - xz * xz,
        xx * yy - xy * xy,
        xz * yz - xy * zz,
        xy * yz - xz * yy,
        xy * xz - xx * yz,
    ];
    let det = xx * adj[0] + xy * adj[3] + xz * adj[4];
    (det.is_finite() && det > 0.).then(|| adj.map(|x| x / det))
}

pub(super) fn integrate_prescription(
    mut pose: Pose,
    linear: V,
    angular: Spin,
    dt: f32,
) -> Result<Pose, StepError> {
    pose.translation += linear * dt;
    // The turn of one tick, in binary64: squaring a large rate overflows
    // binary32 where the turn itself is small.
    let rate = [angular.x, angular.y, angular.z].map(f64::from);
    let speed = rate.iter().map(|x| x * x).sum::<f64>().sqrt();
    let angle = speed * f64::from(dt);
    valid(
        angle < std::f64::consts::PI,
        "kinematic velocity turns at least half a turn",
    )?;
    if speed != 0. {
        let axis = V::new(
            (rate[0] / speed) as f32,
            (rate[1] / speed) as f32,
            (rate[2] / speed) as f32,
        );
        pose.rotation = (rotation_about_axis(axis, angle as f32) * pose.rotation).normalize();
    }
    Ok(pose)
}

pub(super) fn local_centre(mass: Mass) -> V {
    vec3(mass.local_centre)
}

/// The inverse of the stored inverse inertia, in binary64: a positive
/// definite inverse inverts. A singular one whose zero rows lie on
/// coordinate axes locks those axes: their inertia is infinite and the block
/// of the others inverts. A locked axis off the coordinate axes has no
/// finite inertia to report and is refused by name.
pub(super) fn inertia(mass: Mass) -> Result<Inertia, StepError> {
    let tensor = mass.inv_inertia.map(f64::from);
    if let Some(inverse) = invert(tensor) {
        return Ok(inverse.map(|v| v as f32));
    }
    let [x, y, z, a, b, c] = tensor;
    let m = [[x, a, b], [a, y, c], [b, c, z]];
    let free: Vec<usize> = (0..3).filter(|&i| m[i].iter().any(|&v| v != 0.)).collect();
    let mut out = [[0f64; 3]; 3];
    for (i, row) in out.iter_mut().enumerate() {
        row[i] = f64::INFINITY;
    }
    let invertible = match free[..] {
        [] => true,
        [i] => {
            out[i][i] = 1. / m[i][i];
            m[i][i] > 0.
        }
        [i, j] => {
            let d = m[i][i] * m[j][j] - m[i][j] * m[i][j];
            out[i][i] = m[j][j] / d;
            out[j][j] = m[i][i] / d;
            out[i][j] = -m[i][j] / d;
            out[j][i] = out[i][j];
            m[i][i] > 0. && d > 0.
        }
        _ => false,
    };
    valid(invertible, "inertia of a locked oblique axis")?;
    let inertia = [
        out[0][0], out[1][1], out[2][2], out[0][1], out[0][2], out[1][2],
    ];
    Ok(inertia.map(|v| v as f32))
}

pub(super) fn joint_row(
    endpoints: [EntityKey; 2],
    anchors: [V; 2],
    rest_length: f32,
    hertz: f32,
    damping_ratio: f32,
) -> Result<Joint, StepError> {
    Ok(Joint {
        endpoints,
        anchors: [
            array(finite_vector(anchors[0])?),
            array(finite_vector(anchors[1])?),
        ],
        rest_length,
        hertz,
        damping_ratio,
    })
}
