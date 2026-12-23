//! Typed refusals retain their code and plain arguments without formatting a sentence in delivery.
#![allow(unexpected_cfgs)]

use exact_game_core::data::refusal::Fragment;

#[cfg(any(
    exact_delivery_refusals,
    exact_clips_delivery_refusals,
    all(target_arch = "wasm32", not(debug_assertions))
))]
use exact_game_core::data::refusal::{raise_refusal, Argument, Refusal};

#[cfg(any(
    exact_delivery_refusals,
    exact_clips_delivery_refusals,
    all(target_arch = "wasm32", not(debug_assertions))
))]
fn raise(code: &'static str, arguments: Vec<Argument>) -> ! {
    #[cfg(exact_clips_seed_refusal)]
    let arguments = {
        let mut b = arguments;
        b.clear();
        b
    };
    raise_refusal(Refusal { code, arguments })
}

macro_rules! refusals {
    ($( $name:ident ($($arg:ident : $ty:ty),*) = $code:literal : $message:literal; )*) => {
        $( #[cfg_attr(debug_assertions, track_caller)] #[allow(clippy::too_many_arguments)] pub(crate) fn $name($($arg: $ty),*) -> ! {
            let _ = ($(&$arg),*);
            #[cfg(not(any(exact_delivery_refusals, exact_clips_delivery_refusals, all(target_arch = "wasm32", not(debug_assertions)))))]
            panic!($message);
            #[cfg(any(exact_delivery_refusals, exact_clips_delivery_refusals, all(target_arch = "wasm32", not(debug_assertions))))]
            raise($code, vec![$($arg.into()),*]);
        } )*
    };
}

// The web build reads this declaration to emit the same templates and argument names.
refusals! {
    no_clip(id: u64, count: usize) = "E0380": "ClipId({id}) is of no clip in the library, which holds {count}; take an id from `Library::id` or `ClipId::of`";
    no_space(id: u64, count: usize) = "E0381": "SpaceId({id}) is of no blend space in the library, which holds {count}; take an id from `Library::space_id` or `SpaceId::of`";
    fade_missing(index: u32, gen: u32) = "E0382": "Entity {{ index: {index}, generation: {gen} }} has no `Playing` to fade from; insert one, or insert `to` itself";
    blend_fraction(fraction: u64, cycle: u64) = "E0383": "a blend at fraction {fraction:#x}, past one ({cycle:#x}); seek to at most one";
    play_phase(name: String, tick: f64, length: u32) = "E0384": "a run of `{name}` is at tick {tick}, past the clip's {length} ticks; seek to at most its clip's length in 16.16 fixed point";
    missing_transform(index: u32, gen: u32, name: String) = "E0385": "Entity {{ index: {index}, generation: {gen} }} runs `{name}`, whose root channel moves its entity, and has no `Transform`: give it a `Transform`, or run a clip without a root";
    sample_empty() = "E0386": "a sample of no clip: give it a clip that weighs";
    channel_kind(channel: String, clip: String, held: &'static str, read: &'static str) = "E0387": "channel `{channel}` of clip `{clip}` holds a {held}, read as a {read}; read it as the kind it holds";
    space_weights(name: String, l0: f64, l1: f64, l2: f64, p0: f64, p1: f64) = "E0388": "blend space `{name}`: weights [{l0:?}, {l1:?}, {l2:?}] at [{p0:?}, {p1:?}]";
    blend_param(name: String, p0: f32, p1: f32) = "E0389": "blend space `{name}` at [{p0:?}, {p1:?}]: give it a finite parameter";
    advance_blend_param(index: u32, gen: u32, name: String, p0: f32, p1: f32) = "E0390": "Entity {{ index: {index}, generation: {gen} }}'s `Blending`: blend space `{name}` at [{p0:?}, {p1:?}]: give it a finite parameter";
}

macro_rules! fragments {
    ($( $name:ident ($($arg:ident : $ty:ty),*) = $code:literal : $message:literal; )*) => {
        $( #[cold] pub(crate) fn $name($($arg: $ty),*) -> Fragment {
            #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
            { Fragment::new(format!($message), $code, vec![$($arg.into()),*]) }
            #[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
            { Fragment::delivery($code, vec![$($arg.into()),*]) }
        } )*
    };
}

fragments! {
    clip(name: String, why: Fragment) = "E0800": "clip `{name}`: {why}";
    flipbook(name: String) = "E0801": "flipbook `{name}` is too long";
    length(length: u32, max: u32) = "E0802": "a length of {length} ticks; make it 1 to {max}";
    duplicate_channel(name: String) = "E0803": "two channels are named `{name}`; rename one";
    empty_channel(name: String) = "E0804": "channel `{name}` has no keys; give it one";
    key(name: String, k: usize, why: Fragment) = "E0805": "channel `{name}`, key {k}{why}";
    key_tick(tick: u32) = "E0806": " is at tick {tick}; keys are in increasing ticks within the clip";
    finite(kind: &'static str) = "E0807": " holds a value that is not a finite {kind}; build it with `Key::{{step, linear, cubic}}` from a finite value";
    rotation() = "E0808": " is not a unit quaternion; normalize it";
    frame() = "E0809": ": a frame is a whole number from -2^24 to 2^24 that steps; use `Key::step` with a frame in that range";
    cubic(out: Fragment, into: Fragment, why: Fragment) = "E0810": ", a cubic leaving with {out} and arriving with {into}: {why}";
    vector(x: f32, y: f32, z: f32, w: f32) = "E0811": "[{x:?}, {y:?}, {z:?}, {w:?}]";
    cubic_bound(bound: Scientific) = "E0812": "it can reach {bound}, past what an `f32` holds; shorten the tangents";
    cubic_rotation(here: Fixed3, mid: Fixed3, shortest: f64) = "E0813": "a rotation cubic can come within {here} of zero at {mid} of the way, \\below {shortest}, where it turns too fast to read; shorten the tangents";
    marker(name: String, tick: u32) = "E0814": "marker `{name}` is at tick {tick}, past the clip's end";
    root() = "E0815": "its root names no `Vec3` channel; name one that is";
    space(name: String, why: Fragment) = "E0816": "blend space `{name}`: {why}";
    points() = "E0817": "give it at least one point, at finite coordinates";
    point_clip(id: u64) = "E0818": "ClipId({id}) is in no clip of the library";
    rising() = "E0819": "over one parameter, points are at increasing values";
    triangle(x: u32, y: u32, z: u32) = "E0820": "triangle [{x}, {y}, {z}] names a point it does not have";
    thin_triangle(x: u32, y: u32, z: u32, thinnest: f64) = "E0821": "triangle [{x}, {y}, {z}] is too thin to weigh by (twice its area is at most {thinnest} of its longest edge squared); move a point";
    duplicate(what: &'static str, name: String) = "E0822": "two {what} are named `{name}`; rename one";
    collision(what: &'static str, a: String, b: String, kind: &'static str, id: u64) = "E0823": "{what} `{a}` and `{b}` have one id, {kind}({id}); rename one";
    parameter(name: String, x: f32, y: f32) = "E0824": "blend space `{name}` at [{x:?}, {y:?}]: give it a finite parameter";
    spring(k: f32, c: f32, m: f32, hz: u32, why: Fragment) = "E0825": "a spring of stiffness {k}, damping {c} and mass {m} at {hz} ticks a second: {why}";
    spring_finite() = "E0826": "give it finite numbers";
    spring_rate() = "E0827": "give it a tick rate above zero";
    spring_stiffness() = "E0828": "raise its stiffness above zero";
    spring_mass() = "E0829": "raise its mass above zero";
    spring_damping() = "E0830": "raise its damping to zero or more";
    spring_swing() = "E0831": "it can swing past what an `f32` holds; lower its velocity or its mass, or raise its stiffness";
    spring_speed() = "E0832": "it can move faster than an `f32` holds; lower its stiffness or its distance from the target, or raise its mass";
    spring_turns(turns: Scientific) = "E0833": "it turns {turns} times a tick, 2^28 or more, and would lose its phase; lower its stiffness, or raise its mass, its damping or the tick rate";
}

// The host prints plain float arguments; development keeps the constructor's precision.
pub(crate) struct Scientific(pub f64);
pub(crate) struct Fixed3(pub f64);

macro_rules! float_argument {
    ($ty:ident, $format:literal) => {
        impl From<$ty> for exact_game_core::data::refusal::Argument {
            fn from(v: $ty) -> Self {
                v.0.into()
            }
        }
        #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
        impl std::fmt::Display for $ty {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, $format, self.0)
            }
        }
    };
}
float_argument!(Scientific, "{:e}");
float_argument!(Fixed3, "{:.3}");

pub(crate) fn four([x, y, z, w]: [f32; 4]) -> Fragment {
    vector(x, y, z, w)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn internal_clips_refusals_preserve_text_and_values() {
        let e1 = std::panic::catch_unwind(sample_empty).expect_err("empty");
        let e2 =
            std::panic::catch_unwind(|| space_weights("loco".into(), 0.0, 0.0, 0.0, 1.5, -2.0))
                .expect_err("weights");
        #[cfg(not(any(exact_delivery_refusals, exact_clips_delivery_refusals)))]
        {
            assert_eq!(
                e1.downcast_ref::<&str>().copied().unwrap(),
                "a sample of no clip: give it a clip that weighs"
            );
            assert_eq!(
                e2.downcast_ref::<String>().unwrap(),
                "blend space `loco`: weights [0.0, 0.0, 0.0] at [1.5, -2.0]"
            );
        }
        #[cfg(any(exact_delivery_refusals, exact_clips_delivery_refusals))]
        {
            let r1 = e1.downcast_ref::<Refusal>().unwrap();
            assert_eq!(r1.code, "E0386");
            assert!(r1.arguments.is_empty());
            let r2 = e2.downcast_ref::<Refusal>().unwrap();
            assert_eq!(r2.code, "E0388");
            assert_eq!(
                r2.arguments,
                vec![
                    Argument::Owned("loco".into()),
                    Argument::Float64(0.0f64.to_bits()),
                    Argument::Float64(0.0f64.to_bits()),
                    Argument::Float64(0.0f64.to_bits()),
                    Argument::Float64(1.5f64.to_bits()),
                    Argument::Float64((-2.0f64).to_bits()),
                ]
            );
        }
    }
}
