//! A capability's boundary hook (`Registration::capability_with_boundary`) runs
//! once at every boundary a save can observe, after the tick number; it reads
//! the world and cannot write it; and a hook that panics leaves every
//! capability in the world, none dropped by the unwinding.

use exact_game_core::data::{DecodeError, Reader, Writer};
use exact_game_core::{
    components, Capability, Cost, Data, Game, Identity, Input, Registration, Sim, World,
};
use std::any::Any;
use std::cell::Cell;
use std::panic::{catch_unwind, AssertUnwindSafe};

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
#[data(name = "boundary-test.Counter")]
struct Counter {
    n: u32,
}

components! { resources: [Counter] }

/// What the hook saw: the tick at each call. With `write` set, the next call
/// writes a resource; with `panic` set, it panics.
#[derive(Default)]
struct Probe {
    ticks: Vec<u64>,
    write: bool,
    panic: bool,
}

impl Probe {
    fn hook(capability: &mut dyn Capability, w: &World) {
        let probe = capability.as_any_mut().downcast_mut::<Probe>().unwrap();
        probe.ticks.push(w.tick().0);
        if probe.write {
            w.resource_mut::<Counter>().n += 1;
        }
        if probe.panic {
            panic!("the hook panics");
        }
    }
}

thread_local! {
    /// How many `Dropper`s have been dropped on this thread.
    static DROPS: Cell<u32> = const { Cell::new(0) };
    /// Whether a `Dropper` dropped during a panic panics too.
    static ARMED: Cell<bool> = const { Cell::new(false) };
}

/// A capability whose drop is counted, and, armed, panics while a panic
/// unwinds: dropped by the hook's unwinding, it would abort the process.
struct Dropper;

impl Drop for Dropper {
    fn drop(&mut self) {
        DROPS.with(|d| d.set(d.get() + 1));
        if std::thread::panicking() && ARMED.with(Cell::get) {
            panic!("a capability dropped while the hook unwinds");
        }
    }
}

macro_rules! stateless {
    ($t:ty, $name:literal) => {
        impl Capability for $t {
            fn name(&self) -> &'static str {
                $name
            }
            fn checkpoint(&self) -> Box<dyn Any> {
                Box::new(())
            }
            fn checkpoint_cost(&self) -> Cost {
                Cost::Bytes(0)
            }
            fn restore(&mut self, _: &dyn Any) {}
            fn save(&self, _: &mut Writer) {}
            fn load(&mut self, _: &mut Reader) -> Result<(), DecodeError> {
                Ok(())
            }
            fn as_any(&self) -> &dyn Any {
                self
            }
            fn as_any_mut(&mut self) -> &mut dyn Any {
                self
            }
        }
    };
}
stateless!(Probe, "boundary-probe");
stateless!(Dropper, "boundary-dropper");

struct Hooked;

impl Game for Hooked {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .capability_with_boundary(None, |_| Box::<Probe>::default(), Probe::hook)
            .capability(None, |_| Box::new(Dropper))
    }
    fn setup(w: &mut World, _: &()) {
        w.insert_resource(Counter::default());
    }
    fn tick(w: &mut World, _: &Input, _: &()) {
        w.resource_mut::<Counter>().n += 1;
    }
}

fn hooked() -> Sim {
    Sim::new::<Hooked>((), 0, Identity::default()).unwrap()
}

/// The ticks the probe has seen, read without a boundary of its own.
fn seen(sim: &mut Sim) -> Vec<u64> {
    let mut ticks = sim.edit(|w| w.capability::<Probe>().ticks.clone());
    ticks.push(u64::MAX);
    ticks
}

#[test]
fn the_hook_runs_once_at_each_boundary_after_the_tick_number() {
    let mut sim = hooked();
    sim.hold_confirmation();
    sim.step(2);
    // Setup, then each tick, seeing the tick number a save holds.
    assert_eq!(seen(&mut sim), [0, 1, 2, u64::MAX]);
    let mut loaded = Sim::load::<Hooked>(&sim.save()).unwrap();
    assert_eq!(seen(&mut loaded), [2, u64::MAX], "a load calls it once");
    loaded.rebuild_derived();
    assert_eq!(seen(&mut loaded), [2, 2, 2, u64::MAX]);
    let checkpoint = sim.checkpoint();
    sim.step(1);
    sim.restore(&checkpoint).unwrap();
    let ticks = seen(&mut sim);
    assert_eq!(
        ticks[ticks.len() - 3..],
        [3, 2, u64::MAX],
        "a restore calls it"
    );
}

#[test]
fn a_hook_that_writes_the_world_is_refused() {
    let mut sim = hooked();
    let refused = catch_unwind(AssertUnwindSafe(|| {
        sim.edit(|w| w.capability_mut::<Probe>().write = true)
    }));
    let message = refused.unwrap_err();
    let message = message.downcast_ref::<String>().unwrap();
    assert!(
        message.contains("read-only") && message.contains(std::any::type_name::<Counter>()),
        "{message}"
    );
}

#[test]
fn a_panicking_hook_drops_no_capability() {
    let mut sim = hooked();
    DROPS.with(|d| d.set(0));
    ARMED.with(|a| a.set(true));
    let panicked = catch_unwind(AssertUnwindSafe(|| {
        sim.edit(|w| w.capability_mut::<Probe>().panic = true)
    }));
    assert!(panicked.is_err());
    ARMED.with(|a| a.set(false));
    assert_eq!(
        DROPS.with(Cell::get),
        0,
        "the unwinding dropped a capability"
    );
    drop(sim);
    assert_eq!(DROPS.with(Cell::get), 1);
}
