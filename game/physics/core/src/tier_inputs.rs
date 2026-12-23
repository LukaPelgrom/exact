//! Whether a marked row changed what the step reads (LLP 1188 D3, Wake matrix).
use super::{authored::*, broadphase::Proxy, *};
use exact_game_collide::Collider;

/// The rows a proxy was read from that its derived values do not keep as
/// written: the root's mass row (a static or kinematic root reads none), the
/// entity's own sealed reference and its own pose row as stored, and, for a
/// part, its pose in its root's frame composed through every ancestor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Inputs {
    pub mass: Option<Mass>,
    pub shape: Option<ShapeRef>,
    pub pose: Option<Pose>,
    pub relative: Pose,
}

impl Inputs {
    pub fn read(w: &World, e: Entity, root: Entity, relative: Pose) -> Self {
        Self {
            mass: w.get::<Mass>(root).map(|row| *row),
            shape: w.get::<ShapeRef>(e).map(|row| *row),
            pose: w.get::<Transform>(e).map(|row| row.0),
            relative,
        }
    }
}

/// A column whose row the index keeps beside a proxy. `same` is whether the
/// row an entity holds now (`None` where it holds none) is the one its proxy
/// was read from. Equality is binary32 equality, as the commit compares a row
/// before it writes one: a zero of either sign is one value (D3) and no NaN is
/// equal, so a NaN write is read and refused. A body row on a part, which no
/// step reads, is counted changed, as every marked row was.
pub(crate) trait Indexed: exact_game_core::Stored + Copy {
    fn same(p: &Proxy, now: Option<Self>) -> bool;
}

/// The root that owns `e` and the pose of `e` in its frame. A pose on the path
/// is checked only where a root owns it: one no body owns is the collide
/// crate's, which may scale a box.
pub(crate) fn owner(w: &World, e: Entity) -> Result<Option<(Entity, Pose)>, StepError> {
    let mut local = Ok(Pose::IDENTITY);
    let mut root = e;
    while !w.has::<Rigid>(root) {
        let Some(parent) = w.parent(root) else {
            return Ok(None);
        };
        let pose = w.get::<Transform>(root).map_or(Pose::IDENTITY, |p| p.0);
        local = local.and_then(|local| rigid_pose(pose).map(|pose| pose.compose(local)));
        root = parent;
    }
    Ok(Some((root, local?)))
}

fn root(p: &Proxy) -> bool {
    p.id == p.body.id
}

impl Indexed for Transform {
    /// A root's pose is the one the last commit placed, or the row the index
    /// read while that row still places the body there: a valid row stored
    /// with either quaternion sign reads as its canonical pose. A part's own
    /// row is never written by a step.
    fn same(p: &Proxy, now: Option<Self>) -> bool {
        let now = now.map(|row| row.0);
        if !root(p) {
            return now == p.inputs.pose;
        }
        let read = p
            .inputs
            .pose
            .filter(|&raw| check_pose(raw).is_ok_and(|pose| pose == p.body.pose));
        now == Some(p.body.pose) || now.is_some() && now == read
    }
}
impl Indexed for Rigid {
    fn same(p: &Proxy, now: Option<Self>) -> bool {
        root(p) && now.unwrap_or_default() == p.body.rigid
    }
}
impl Indexed for Velocity {
    fn same(p: &Proxy, now: Option<Self>) -> bool {
        root(p) && now.unwrap_or_default() == p.body.saved
    }
}
impl Indexed for Forces {
    fn same(p: &Proxy, now: Option<Self>) -> bool {
        root(p) && now.unwrap_or_default() == p.body.force
    }
}
impl Indexed for Mass {
    fn same(p: &Proxy, now: Option<Self>) -> bool {
        root(p) && now == p.inputs.mass
    }
}
impl Indexed for Collider {
    fn same(p: &Proxy, now: Option<Self>) -> bool {
        now == p.collider
    }
}
impl Indexed for Material {
    fn same(p: &Proxy, now: Option<Self>) -> bool {
        now.unwrap_or_default() == p.material
    }
}
impl Indexed for ShapeRef {
    fn same(p: &Proxy, now: Option<Self>) -> bool {
        now == p.inputs.shape
    }
}
impl Indexed for RollingResistance {
    fn same(p: &Proxy, now: Option<Self>) -> bool {
        now.unwrap_or_default().arm == p.rolling
    }
}
