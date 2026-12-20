use super::*;
use serde_json::json;
use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

#[test]
fn a_slow_boot_gets_another_wait_on_the_same_device() {
    use exact_apple_tool::Failure;

    let mut attempts = 0;
    let settled = bootstatus(|| {
        attempts += 1;
        if attempts == 1 {
            Err(Failure::environment(
                "simulator bootstatus exceeded its 90s deadline",
            ))
        } else {
            Ok("boot completed".into())
        }
    });
    assert_eq!(settled.unwrap(), "boot completed");
    assert_eq!(attempts, 2);

    let mut attempts = 0;
    let failed = bootstatus(|| {
        attempts += 1;
        Err(Failure::Internal(
            "bootstatus refused the simulator id".into(),
        ))
    });
    assert!(failed
        .unwrap_err()
        .to_string()
        .contains("refused the simulator id"));
    assert_eq!(attempts, 1);
}

#[derive(Default)]
struct World {
    devices: BTreeMap<String, Value>,
    effects: Vec<Vec<String>>,
    boot_failures: usize,
    missing_runtime: bool,
    containers: BTreeMap<String, PathBuf>,
    clipboards: BTreeMap<String, String>,
    fail_delete: std::collections::BTreeSet<String>,
}
#[derive(Clone)]
struct Fake(Rc<RefCell<World>>);
impl Simctl for Fake {
    fn run(&self, a: &[&str]) -> Result<String, String> {
        let mut w = self.0.borrow_mut();
        let pin = simulator::pin();
        if a == simulator::INVENTORY_ARGS {
            let types = json!([{"identifier":pin.device_type}]);
            let runtimes = if w.missing_runtime {
                json!([])
            } else {
                json!([{"identifier":pin.runtime,"isAvailable":true,"version":"fixture",
                    "buildversion":"fixture","supportedDeviceTypes":types}])
            };
            return Ok(json!({"runtimes":runtimes,"devicetypes":types}).to_string());
        }
        if a[0] == "list" {
            assert_eq!(a, ["list", "devices", "-j"]);
            let mut devices = BTreeMap::<&str, Vec<_>>::new();
            for device in w.devices.values() {
                let runtime = device["runtime"].as_str().unwrap_or(pin.runtime);
                devices.entry(runtime).or_default().push(device);
            }
            return Ok(json!({"devices":devices}).to_string());
        }
        w.effects.push(a.iter().map(|a| a.to_string()).collect());
        match a[0] {
            "create" => {
                let id = format!("device-{}", w.effects.len());
                w.devices.insert(
                    id.clone(),
                    json!({"name":a[1],"udid":id,
                    "deviceTypeIdentifier":a[2],"runtime":a[3],"isAvailable":true,
                    "state":"Shutdown"}),
                );
                return Ok(id);
            }
            "get_app_container" => {
                return w
                    .containers
                    .get(a[1])
                    .map(|p| p.display().to_string())
                    .ok_or("No such file or directory".into())
            }
            "delete" => {
                if w.fail_delete.contains(a[1]) {
                    return Err(format!("simctl delete {} refused", a[1]));
                }
                w.devices.remove(a[1]);
            }
            "boot" => {
                w.devices.get_mut(a[1]).unwrap()["state"] = json!("Booted");
            }
            "shutdown" => {
                w.devices.get_mut(a[1]).unwrap()["state"] = json!("Shutdown");
            }
            "pbcopy" => {
                w.clipboards.remove(a[1]);
            }
            "bootstatus" if w.boot_failures > 0 => {
                w.boot_failures -= 1;
                return Err(format!(
                    "simulator bootstatus {} exceeded its deadline",
                    a[1]
                ));
            }
            "bootstatus" | "erase" | "uninstall" | "keychain" => {}
            _ => panic!("undeclared fake command {a:?}"),
        }
        Ok(String::new())
    }
}
struct Fixture {
    pool: Pool<Fake>,
    root: PathBuf,
}
impl Fixture {
    fn new(label: &str) -> Self {
        let root = std::env::temp_dir().join(format!("exact-pool-{}-{label}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let sim = Fake(Rc::new(RefCell::new(World::default())));
        sim.0.borrow_mut().devices.insert(
            "foreign".into(),
            json!({"udid":"foreign",
            "name":"another-simulator","state":"Booted","deviceTypeIdentifier":"model"}),
        );
        let pool = Pool {
            root: root.join("pool"),
            registry: Registry::at(root.join("registry")),
            sim,
        };
        Self { pool, root }
    }
    fn take(&self, name: &str, now: u64) -> (Row, Claim) {
        self.pool
            .take(
                Holder::current(name, Path::new("fixture")).unwrap(),
                "host.app",
                now,
                false,
                |_| Ok(()),
            )
            .unwrap()
    }
    fn effects(&self, command: &str) -> usize {
        self.pool
            .sim
            .0
            .borrow()
            .effects
            .iter()
            .filter(|a| a[0] == command)
            .count()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn creation_uses_the_pin_without_an_existing_device_of_that_type() {
    let f = Fixture::new("pinned-create");
    let (row, _claim) = f.take("first", 1);
    let world = f.pool.sim.0.borrow();
    let pin = simulator::pin();
    assert_eq!(
        world.effects[0],
        ["create", &row.name, pin.device_type, pin.runtime]
    );
}

#[test]
fn a_missing_pinned_runtime_leaves_no_pool_record_or_simulator_effect() {
    let f = Fixture::new("missing-runtime");
    f.pool.sim.0.borrow_mut().missing_runtime = true;
    let result = f.pool.take(
        Holder::current("refused", Path::new("app")).unwrap(),
        "app",
        1,
        false,
        |_| Ok(()),
    );
    let error = match result {
        Err(TakeError::Failed(message)) => message,
        _ => panic!("expected a missing runtime refusal"),
    };
    assert!(
        error.contains(simulator::pin().runtime) && error.contains("install"),
        "{error}"
    );
    assert!(!f.pool.root.exists());
    assert!(f.pool.sim.0.borrow().effects.is_empty());
}

#[test]
fn stale_owned_devices_are_replaced_without_touching_the_foreign_device() {
    for (label, key) in [
        ("old-runtime", "runtime"),
        ("old-model", "deviceTypeIdentifier"),
    ] {
        let f = Fixture::new(label);
        let (old, claim) = f.take("first", 1);
        drop(claim);
        f.pool.sim.0.borrow_mut().devices.get_mut(&old.id).unwrap()[key] = json!("obsolete");
        let (next, _claim) = f.take("next", 2);
        assert_ne!(next.id, old.id);
        let world = f.pool.sim.0.borrow();
        assert!(!world.devices.contains_key(&old.id));
        assert!(world.devices.contains_key("foreign"));
        let pin = simulator::pin();
        assert_eq!(world.devices[&next.id]["runtime"], pin.runtime);
        assert_eq!(
            world.devices[&next.id]["deviceTypeIdentifier"],
            pin.device_type
        );
    }
}

#[test]
fn seeded_boot_wait_does_not_hold_the_pool_lock_or_reuse_the_failed_device() {
    let f = Fixture::new("boot-timeout");
    f.pool.sim.0.borrow_mut().boot_failures = 1;
    let (mut row, mut claim) = f
        .pool
        .take(
            Holder::current("booting", Path::new("fixture")).unwrap(),
            "host.app",
            1,
            false,
            |stage| {
                if stage == "simulator bootstatus" {
                    let file = File::open(f.pool.root.join("lock")).unwrap();
                    assert!(file.try_lock().is_ok(), "bootstatus holds the pool lock");
                    drop(file);
                }
                Ok(())
            },
        )
        .unwrap();
    assert_eq!(f.effects("create"), 2, "one fresh retry only");
    assert_eq!(f.effects("shutdown"), 1);
    assert_eq!(f.effects("delete"), 1);
    assert_eq!(f.effects("bootstatus"), 2);
    f.pool.release(&mut row, &mut claim, 3).unwrap();
}

#[test]
fn seeded_second_boot_timeout_names_the_failed_device() {
    let f = Fixture::new("second-timeout");
    f.pool.sim.0.borrow_mut().boot_failures = 2;
    let error = f
        .pool
        .take(
            Holder::current("booting", Path::new("fixture")).unwrap(),
            "host.app",
            1,
            false,
            |_| Ok(()),
        )
        .err()
        .unwrap();
    let world = f.pool.sim.0.borrow();
    let attempts: Vec<_> = world
        .effects
        .iter()
        .filter(|a| a[0] == "bootstatus")
        .collect();
    assert_eq!(attempts.len(), 2);
    assert_ne!(attempts[0][1], attempts[1][1]);
    let error = String::from(error);
    assert!(
        error.contains("bootstatus") && error.contains(&attempts[1][1]),
        "{error}"
    );
    assert_eq!(world.devices.len(), 1, "only the foreign device remains");
}

#[test]
fn a_pending_create_and_an_active_boot_count_toward_the_cap() {
    let f = Fixture::new("pending");
    let mut keeper = None;
    let (_, _claim) = f.pool.take(
        Holder::current("pending", Path::new("fixture")).unwrap(),
        "host.app",
        1,
        false,
        |stage| {
            if stage == "simulator create" {
                keeper = Some(f.take("other", 2));
            }
            if stage == "simulator create" || stage == "simulator bootstatus" {
                let leases = f.pool.registry.list().unwrap();
                let held = leases.iter().find(|lease| lease.holder.session == "pending").unwrap();
                assert_eq!(held.resource.contains(":pending:"), stage == "simulator create");
                let third = f.pool.take(
                    Holder::current("third", Path::new("fixture")).unwrap(),
                    "third.app",
                    3,
                    false,
                    |_| Ok(()),
                );
                assert!(matches!(third, Err(TakeError::Occupied { message, .. }) if
                    message.contains("held by session pending") && message.contains("held by session other")));
            }
            Ok(())
        },
    ).unwrap();
    assert_eq!(f.effects("create"), 2);
}

#[test]
fn a_stuck_record_lock_names_the_holder() {
    let f = Fixture::new("record-lock");
    let _lock = f.pool.lock("seeded-holder").unwrap();
    let error = f
        .pool
        .lock_until("waiter", Duration::from_millis(30))
        .unwrap_err();
    assert!(
        error.contains("lock held by seeded-holder (pid") && error.contains("30ms"),
        "{error}"
    );
}

#[test]
fn abort_during_a_fresh_boot_releases_the_claim_and_creation_record() {
    let f = Fixture::new("abort");
    let result = f.pool.take(
        Holder::current("aborted", Path::new("fixture")).unwrap(),
        "host.app",
        1,
        false,
        |stage| {
            if stage == "simulator bootstatus" {
                Err("aborted by caller".into())
            } else {
                Ok(())
            }
        },
    );
    assert!(matches!(result, Err(TakeError::Failed(message)) if message == "aborted by caller"));
    assert!(f.pool.registry.list().unwrap().is_empty());
    assert!(f.pool.rows().unwrap().is_empty());
    assert_eq!(f.effects("create"), 1);
    assert_eq!(f.effects("delete"), 1);
}

#[test]
fn pool_stage_acceptance_and_kept_boot_seed() {
    let f = Fixture::new("stages");
    let (mut keeper, mut kc) = f.take("keeper", 1);
    let (mut row, mut claim) = f.take("first", 2);
    let id = row.id.clone();
    f.pool.release(&mut row, &mut claim, 3).unwrap();
    keeper.app = None; // A dead creator leaves a boot in progress beside the clean device.
    f.pool.save(&keeper).unwrap();
    kc.release().unwrap();
    let mut stages = vec![];
    let (mut next, mut nc) = f
        .pool
        .take(
            Holder::current("next", Path::new("app")).unwrap(),
            "next.app",
            4,
            false,
            |s| {
                stages.push(s.to_owned());
                Ok(())
            },
        )
        .unwrap();
    let accepts = |id: &str, stages: &[String]| id == row.id && stages.is_empty();
    assert!(accepts(&next.id, &stages));
    stages.push("simulator boot".into());
    assert!(!accepts(&id, &stages), "a seeded boot stage is refused");
    f.pool.release(&mut next, &mut nc, 5).unwrap();
    assert_eq!(f.effects("create"), 2);
    assert_eq!(f.effects("boot"), 2);
    assert_eq!(f.effects("delete"), 2);
    assert!(f.pool.sim.0.borrow().devices.contains_key("foreign"));
    assert!(f.pool.registry.list().unwrap().is_empty());
}

#[test]
fn seeded_previous_holder_data_is_removed_before_reuse() {
    let f = Fixture::new("data");
    let (_keeper, _kc) = f.take("keeper", 1);
    let (row, claim) = f.take("previous", 2);
    let container = f.root.join(format!(
        "{}/data/Containers/Data/Application/container",
        row.id
    ));
    fs::create_dir_all(&container).unwrap();
    let marker = container.join("private-data");
    fs::write(&marker, "previous holder").unwrap();
    f.pool
        .sim
        .0
        .borrow_mut()
        .containers
        .insert(row.id.clone(), container);
    f.pool
        .sim
        .0
        .borrow_mut()
        .clipboards
        .insert(row.id.clone(), "previous holder".into());
    drop(claim); // The dead holder leaves a dirty, durable row.
    assert!(marker.exists(), "the retained seed starts readable");
    let (next, _claim) = f.take("next", 3);
    assert_eq!(row.id, next.id);
    assert!(
        !marker.exists(),
        "cleanup must refuse readable previous data"
    );
    assert_eq!(f.effects("uninstall"), 1);
    assert!(!f.pool.sim.0.borrow().clipboards.contains_key(&row.id));
    assert_eq!(f.effects("keychain"), 1);
}

#[test]
fn seeded_duplicate_session_and_unbounded_pool_are_refused() {
    let f = Fixture::new("bound");
    let (first, _a) = f.take("first", 1);
    let (second, b) = f.take("second", 2);
    assert_ne!(
        first.id, second.id,
        "two live sessions cannot share a device"
    );
    let take = || {
        f.pool.take(
            Holder::current("third", Path::new("app")).unwrap(),
            "app",
            3,
            false,
            |_| Ok(()),
        )
    };
    let error = wait_for_slot(Duration::ZERO, &take).err().unwrap();
    let TakeError::Occupied {
        message: error,
        foreign: false,
    } = error
    else {
        panic!("live holders must be reported as unavailable: {error:?}");
    };
    assert!(
        error.contains("limit 2") && error.contains("first") && error.contains("second"),
        "{error}"
    );
    drop(b);
    let (reused, _claim) = wait_for_slot(Duration::ZERO, take).unwrap();
    assert_eq!(reused.id, second.id);
    assert_eq!(f.effects("create"), LIMIT);
}

#[test]
fn waiting_retries_a_foreign_holder_but_refuses_its_own_holders() {
    let wait = Duration::from_millis(10);
    let occupied = |foreign| {
        Err(TakeError::Occupied {
            message: "slot held".into(),
            foreign,
        })
    };
    let run = |attempts: Vec<_>, expected_wait| {
        let mut attempts = attempts.into_iter();
        let elapsed = std::cell::Cell::new(Duration::ZERO);
        let result = wait_for_slot_with_clock(
            wait,
            || attempts.next().expect("unexpected retry"),
            || elapsed.get(),
            |delay| elapsed.set(elapsed.get() + delay),
        );
        assert_eq!(attempts.len(), 0);
        assert_eq!(elapsed.get(), expected_wait);
        result
    };

    let taken = run(vec![occupied(true), Ok("released slot")], wait);
    assert_eq!(taken.unwrap(), "released slot");
    let expired = run(vec![occupied(true), occupied(true)], wait);
    assert!(matches!(
        expired,
        Err(TakeError::Occupied { foreign: true, .. })
    ));
    let own = run(vec![occupied(false)], Duration::ZERO);
    assert!(matches!(
        own,
        Err(TakeError::Occupied { foreign: false, .. })
    ));
}

#[test]
fn a_disposable_waiter_can_take_the_slot_released_by_a_cached_device() {
    let f = Fixture::new("disposable-after-release");
    let (_keeper, _kc) = f.take("keeper", 1);
    let (mut cached, mut cached_claim) = f.take("cached", 2);
    f.pool.release(&mut cached, &mut cached_claim, 3).unwrap();
    let (mut fresh, mut claim) = f
        .pool
        .take(
            Holder::current("fresh", Path::new("fixture")).unwrap(),
            "fresh.app",
            4,
            true,
            |_| Ok(()),
        )
        .unwrap();
    assert_ne!(fresh.id, cached.id);
    assert_eq!(f.effects("delete"), 1);
    f.pool.release(&mut fresh, &mut claim, 5).unwrap();
    assert_eq!(f.effects("delete"), 2);
}

#[test]
fn seeded_dead_holder_is_reclaimed_by_process_identity() {
    let f = Fixture::new("dead");
    let (mut row, mut claim) = f.take("old", 1);
    row.app = None; // The creation record survives, but bootstatus has not completed.
    f.pool.save(&row).unwrap();
    claim.release().unwrap();
    let mut dead = Holder::current("dead", Path::new("app")).unwrap();
    dead.process.push_str("-stale");
    let stale = f.pool.registry.claim(&row.resource(), dead, None).unwrap();
    let (next, claim) = f.take("new", 2);
    assert_eq!(next.id, row.id);
    assert!(claim.reclaimed);
    assert_eq!(f.effects("boot"), 1);
    assert_eq!(f.effects("bootstatus"), 2);
    drop(stale); // An old token must not release the replacement.
    assert!(f
        .pool
        .registry
        .list()
        .unwrap()
        .iter()
        .any(|l| l.holder.session == "new" && l.alive));
}

#[test]
fn seeded_foreign_device_and_forged_container_are_never_touched() {
    let f = Fixture::new("foreign");
    let (mut row, _claim) = f.take("holder", 1);
    row.id = "foreign".into();
    f.pool.save(&row).unwrap();
    let error = f
        .pool
        .take(
            Holder::current("new", Path::new("app")).unwrap(),
            "app",
            IDLE_MS + 2,
            false,
            |_| Ok(()),
        )
        .err()
        .unwrap();
    assert!(String::from(error).contains("ownership differs"));
    assert!(!f
        .pool
        .sim
        .0
        .borrow()
        .effects
        .iter()
        .any(|a| a.iter().any(|a| a == "foreign")));
    assert!(f
        .pool
        .container(&row, Path::new("/outside/private"))
        .is_err());
}

#[test]
fn seeded_idle_device_is_deleted_on_the_next_pool_operation() {
    let f = Fixture::new("idle");
    let (_keeper, _kc) = f.take("keeper", 1);
    let (mut idle, mut ic) = f.take("idle", 2);
    f.pool.release(&mut idle, &mut ic, 3).unwrap();
    let (next, _nc) = f.take("next", IDLE_MS + 3);
    assert_ne!(next.id, idle.id);
    assert_eq!(f.effects("delete"), 1);
    assert!(!f.pool.sim.0.borrow().devices.contains_key(&idle.id));
}

#[test]
fn a_booted_free_device_precedes_a_shutdown_device() {
    let f = Fixture::new("booted-first");
    let (first, a) = f.take("first", 1);
    let (second, b) = f.take("second", 2);
    drop((a, b));
    f.pool
        .sim
        .0
        .borrow_mut()
        .devices
        .get_mut(&first.id)
        .unwrap()["state"] = json!("Shutdown");
    let (next, _claim) = f.take("next", 3);
    assert_eq!(next.id, second.id);
    assert_eq!(f.effects("boot"), 2);
}

#[test]
fn an_unavailable_device_still_counts_toward_the_bound() {
    let f = Fixture::new("unavailable");
    let (first, _a) = f.take("first", 1);
    let (_second, _b) = f.take("second", 2);
    f.pool
        .sim
        .0
        .borrow_mut()
        .devices
        .get_mut(&first.id)
        .unwrap()["isAvailable"] = json!(false);
    assert!(f
        .pool
        .take(
            Holder::current("third", Path::new("app")).unwrap(),
            "app",
            3,
            false,
            |_| Ok(())
        )
        .is_err());
    assert_eq!(f.effects("create"), 2);
    assert_eq!(f.pool.rows().unwrap().len(), 2);
}

#[test]
fn last_close_recovers_an_interrupted_device_id_record() {
    let f = Fixture::new("intent");
    let (mut keeper, mut kc) = f.take("keeper", 1);
    let (mut row, claim) = f.take("interrupted", 2);
    drop(claim);
    row.id.clear();
    f.pool.save(&row).unwrap();
    f.pool.release(&mut keeper, &mut kc, 3).unwrap();
    assert_eq!(f.effects("delete"), 2);
    assert!(f.pool.rows().unwrap().is_empty());
    assert!(f.pool.registry.list().unwrap().is_empty());
}

#[test]
fn a_test_creation_intent_without_an_id_cannot_adopt_a_same_name_device() {
    let f = Fixture::new("test-intent");
    let (mut row, claim) = f.take("previous", 1);
    drop(claim);
    let outside = std::mem::take(&mut row.id);
    row.disposable = true;
    f.pool.save(&row).unwrap();
    let (mut next, mut claim) = f.take("next", 2);
    assert_ne!(next.id, outside);
    f.pool.release(&mut next, &mut claim, 3).unwrap();
    assert!(f.pool.sim.0.borrow().devices.contains_key(&outside));
    assert_eq!(f.effects("delete"), 1);
}

#[test]
fn second_release_after_reap_failure_does_not_overwrite_next_holder() {
    let f = Fixture::new("release-retry");
    let (_keeper, _kc) = f.take("keeper", 1);
    let (mut row, mut claim) = f.take("first", 2);
    let record = f.pool.path(&row);
    // Corrupt an unrelated sibling row so post-release inventory fails after claim.release().
    let corrupt = f.pool.root.join("exact-sim-corrupt.json");
    fs::write(&corrupt, "{not-json").unwrap();
    let err = f.pool.release(&mut row, &mut claim, 3).unwrap_err();
    assert!(!err.is_empty());
    assert!(claim.is_released(), "claim must be marked released");
    fs::remove_file(&corrupt).unwrap();

    // A second holder claims the released simulator and records its own app.
    let (next, _nc) = f
        .pool
        .take(
            Holder::current("second", Path::new("fixture")).unwrap(),
            "second.app",
            4,
            false,
            |_| Ok(()),
        )
        .unwrap();
    assert_eq!(next.id, row.id);
    let effects_before = f.pool.sim.0.borrow().effects.len();
    let saved_before = fs::read(&record).unwrap();

    // A second release with the stale row and already-released claim must be a no-op.
    f.pool.release(&mut row, &mut claim, 5).unwrap();
    assert_eq!(f.pool.sim.0.borrow().effects.len(), effects_before);
    assert_eq!(fs::read(&record).unwrap(), saved_before);
    let current: Row = serde_json::from_slice(&fs::read(&record).unwrap()).unwrap();
    assert_eq!(current.app.as_deref(), Some("second.app"));
    assert_eq!(current.idle, 0);
}

#[test]
fn device_delete_is_idempotent_after_lease_release() {
    let f = Fixture::new("device-delete-idempotent");
    let (_keeper, _kc) = f.take("keeper", 1);
    let (row, claim) = f.take("first", 2);
    let record = f.pool.path(&row);
    let device_pool = Pool {
        root: f.pool.root.clone(),
        registry: f.pool.registry.clone(),
        sim: f.pool.sim.clone(),
    };
    let mut device = Device::leased(device_pool, row.clone(), claim);

    // Cause post-release inventory to fail after claim.release().
    let corrupt = f.pool.root.join("exact-sim-corrupt.json");
    fs::write(&corrupt, "{not-json").unwrap();
    assert!(device.delete().is_err());
    assert!(
        device.is_closed(),
        "device must be closed once its lease was released"
    );
    fs::remove_file(&corrupt).unwrap();

    // A new holder claims the same simulator.
    let (next, _nc) = f
        .pool
        .take(
            Holder::current("second", Path::new("fixture")).unwrap(),
            "second.app",
            4,
            false,
            |_| Ok(()),
        )
        .unwrap();
    assert_eq!(next.id, row.id);
    let effects_before = f.pool.sim.0.borrow().effects.len();
    let saved_before = fs::read(&record).unwrap();

    // Calling delete() again and dropping the device must do nothing.
    device.delete().unwrap();
    drop(device);
    assert_eq!(f.pool.sim.0.borrow().effects.len(), effects_before);
    assert_eq!(fs::read(&record).unwrap(), saved_before);

    // Clean delete() followed by a second delete() is also a no-op.
    drop(_nc);
    let (row2, claim2) = f.take("third", 5);
    let record2 = f.pool.path(&row2);
    let device_pool2 = Pool {
        root: f.pool.root.clone(),
        registry: f.pool.registry.clone(),
        sim: f.pool.sim.clone(),
    };
    let mut device2 = Device::leased(device_pool2, row2, claim2);
    device2.delete().unwrap();
    assert!(device2.is_closed());
    let effects_after_first = f.pool.sim.0.borrow().effects.len();
    let saved_after_first = fs::read(&record2).unwrap();
    device2.delete().unwrap();
    assert_eq!(f.pool.sim.0.borrow().effects.len(), effects_after_first);
    assert_eq!(fs::read(&record2).unwrap(), saved_after_first);
}

#[path = "../../tests/support/shard_list.rs"]
mod shard_list;

#[test]
fn reap_idle_continues_reaping_remaining_rows_after_a_row_error() {
    for mode in ["delete-error", "ownership-mismatch"] {
        let f = Fixture::new(&format!("reap-continue-{mode}"));
        let (mut first, mut first_claim) = f.take("first", 1);
        let (second, second_claim) = f.take("second", 2);
        assert!(
            first.name < second.name,
            "first row must sort before second row"
        );
        // Release first while second is live so first remains idle in the pool.
        f.pool.release(&mut first, &mut first_claim, 3).unwrap();
        assert_eq!(f.pool.rows().unwrap().len(), 2);

        match mode {
            "delete-error" => {
                f.pool
                    .sim
                    .0
                    .borrow_mut()
                    .fail_delete
                    .insert(first.id.clone());
            }
            "ownership-mismatch" => {
                f.pool
                    .sim
                    .0
                    .borrow_mut()
                    .devices
                    .get_mut(&first.id)
                    .unwrap()["name"] = json!("foreign-simulator");
            }
            _ => unreachable!(),
        }

        let device_pool = Pool {
            root: f.pool.root.clone(),
            registry: f.pool.registry.clone(),
            sim: f.pool.sim.clone(),
        };
        let mut device = Device::leased(device_pool, second.clone(), second_claim);
        let err = device.delete().unwrap_err();
        assert!(!err.is_empty(), "{mode}: expected reap error");
        assert!(device.is_closed(), "{mode}: device must be closed");

        // The healthy second simulator must still be reaped despite the first row failing.
        assert!(
            !f.pool.sim.0.borrow().devices.contains_key(&second.id),
            "{mode}: healthy second simulator was leaked"
        );
        let remaining: Vec<String> = f.pool.rows().unwrap().into_iter().map(|r| r.id).collect();
        assert_eq!(
            remaining,
            vec![first.id],
            "{mode}: only failing row remains"
        );
    }
}

#[test]
fn ignored_ios_library_shards_cover_the_harness() {
    if !module_path!().starts_with("exact_session_ios::") {
        return; // A UIKit fixture can borrow the pool without owning the iOS library's shards.
    }
    shard_list::assert_ignored_shards(
        &exact_apple_tool::root(),
        "cargo test -p exact-session-ios --lib",
        &[
            "resident_tests::crash_holder_child",
            // The held-capture case still runs on demand.
            "control_session_tests::secure_fields::revealed_held_capture_masks_listener_replies",
        ],
    );
}
