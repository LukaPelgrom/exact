//! Only durable creation intents and the machine registry authorize device operations.
use exact_apple_tool::{build::Product, simulator};
use exact_session_host::lease::{now_ms, Claim, Holder, Lease, Registry};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs::{self, File, OpenOptions, TryLockError},
    io::{Seek, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

const PREFIX: &str = "exact3-session-pool-v1-";
const LIMIT: usize = 2;
const IDLE_MS: u64 = 600_000;
const LOCK_WAIT: Duration = Duration::from_secs(5);

#[derive(Debug)]
enum TakeError {
    Occupied { message: String, foreign: bool },
    Failed(String),
}

impl From<String> for TakeError {
    fn from(message: String) -> Self {
        Self::Failed(message)
    }
}

impl From<&str> for TakeError {
    fn from(message: &str) -> Self {
        Self::Failed(message.into())
    }
}

impl From<TakeError> for String {
    fn from(error: TakeError) -> Self {
        match error {
            TakeError::Occupied { message, .. } | TakeError::Failed(message) => message,
        }
    }
}

fn wait_for_slot<T>(
    wait: Duration,
    take: impl FnMut() -> Result<T, TakeError>,
) -> Result<T, TakeError> {
    let started = Instant::now();
    wait_for_slot_with_clock(wait, take, || started.elapsed(), std::thread::sleep)
}

fn wait_for_slot_with_clock<T>(
    wait: Duration,
    mut take: impl FnMut() -> Result<T, TakeError>,
    elapsed: impl Fn() -> Duration,
    mut sleep: impl FnMut(Duration),
) -> Result<T, TakeError> {
    loop {
        let result = take();
        let remaining = wait.saturating_sub(elapsed());
        if !matches!(result, Err(TakeError::Occupied { foreign: true, .. })) || remaining.is_zero()
        {
            return result;
        }
        sleep(remaining.min(Duration::from_secs(1)));
    }
}

fn take_with_hourly_wait<T>(
    mut take: impl FnMut() -> Result<T, TakeError>,
) -> Result<T, TakeError> {
    const UNAVAILABLE: i32 = 77;
    const DEFAULT_WAIT_SECONDS: u64 = 60;
    if std::env::var_os("EXACT_HOURLY_SIMULATOR").as_deref() != Some(std::ffi::OsStr::new("1")) {
        return take();
    }
    let seconds = match std::env::var_os("EXACT_IOS_POOL_WAIT_SECONDS") {
        None => DEFAULT_WAIT_SECONDS,
        Some(seconds) => seconds
            .to_str()
            .and_then(|seconds| seconds.parse::<u64>().ok())
            .filter(|seconds| *seconds > 0)
            .ok_or("EXACT_IOS_POOL_WAIT_SECONDS must be a positive integer")?,
    };
    let result = wait_for_slot(Duration::from_secs(seconds), take);
    if let Err(TakeError::Occupied {
        message,
        foreign: true,
    }) = &result
    {
        let _ = writeln!(
            std::io::stderr().lock(),
            "simulator unavailable after {seconds} s (exit {UNAVAILABLE}): {message}"
        );
        std::process::exit(UNAVAILABLE);
    }
    result
}

pub(super) trait Simctl {
    fn run(&self, args: &[&str]) -> Result<String, String>;
}
fn bootstatus(
    mut wait: impl FnMut() -> exact_apple_tool::Result<String>,
) -> exact_apple_tool::Result<String> {
    use exact_apple_tool::Failure;

    match wait() {
        Err(Failure::Environment(first)) => {
            // Each watch is bounded to 90 seconds. Keep the same device migrating.
            eprintln!("{first}; continuing bootstatus on the same simulator");
            wait().map_err(|second| {
                Failure::environment(format!(
                    "simulator boot did not finish in two waits: {first}; {second}"
                ))
            })
        }
        result => result,
    }
}

pub(super) struct Platform;
impl Simctl for Platform {
    fn run(&self, args: &[&str]) -> Result<String, String> {
        if args[0] == "bootstatus" {
            return bootstatus(|| simulator::simctl(args)).map_err(|error| error.to_string());
        }
        if matches!(args[0], "list" | "create" | "boot" | "shutdown" | "delete") {
            return simulator::simctl(args).map_err(|error| error.to_string());
        }
        exact_apple_tool::run(
            "xcrun",
            &exact_apple_tool::strings(&[&["simctl"], args].concat()),
        )
        .map_err(|error| error.to_string())
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Row {
    name: String,
    id: String,
    app: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    alternate: Option<String>,
    container: Option<PathBuf>,
    idle: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    disposable: bool,
}
impl Row {
    fn resource(&self) -> String {
        if self.id.is_empty() {
            format!("simulator:pool:pending:{}", self.name)
        } else {
            format!("simulator:pool:{}", self.id)
        }
    }
}
struct Pool<B> {
    root: PathBuf,
    registry: Registry,
    sim: B,
}
impl Pool<Platform> {
    fn machine() -> Result<Self, String> {
        let home =
            std::env::var_os("HOME").ok_or("HOME is absent; set it to locate simulator leases")?;
        Ok(Self {
            root: PathBuf::from(home).join(".cache/exact3/simulator-pool-v1"),
            registry: Registry::machine()?,
            sim: Platform,
        })
    }
}
#[derive(Debug)]
struct RecordLock(File);

impl Drop for RecordLock {
    fn drop(&mut self) {
        let _ = self.0.set_len(0);
        // A child being spawned on another thread shares this open file until
        // it execs, and the lock with it: closing the file here would leave
        // the lock held for that long. Unlocking releases it for every copy.
        let _ = self.0.unlock();
    }
}

impl<B: Simctl> Pool<B> {
    fn lock(&self, holder: &str) -> Result<RecordLock, String> {
        self.lock_until(holder, LOCK_WAIT)
    }
    fn lock_until(&self, holder: &str, wait: Duration) -> Result<RecordLock, String> {
        fs::create_dir_all(&self.root).map_err(|e| e.to_string())?;
        let mut file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.root.join("lock"))
            .map_err(|e| e.to_string())?;
        let started = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => break,
                Err(TryLockError::Error(error)) => return Err(error.to_string()),
                Err(TryLockError::WouldBlock) if started.elapsed() < wait => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(TryLockError::WouldBlock) => {
                    let recorded = fs::read_to_string(self.root.join("lock")).unwrap_or_default();
                    let recorded = recorded.trim();
                    return Err(format!(
                        "simulator pool lock held by {} exceeded its {wait:?} wait; close that holder",
                        if recorded.is_empty() { "an unrecorded process" } else { recorded }
                    ));
                }
            }
        }
        writeln!(file, "{holder} (pid {})", std::process::id()).map_err(|e| e.to_string())?;
        let end = file.stream_position().map_err(|e| e.to_string())?;
        file.set_len(end).map_err(|e| e.to_string())?;
        Ok(RecordLock(file))
    }
    fn path(&self, row: &Row) -> PathBuf {
        self.root.join(format!("{}.json", row.name))
    }
    fn save(&self, row: &Row) -> Result<(), String> {
        let _lock = self.lock(&row.name)?;
        self.write_row(row)
    }
    fn write_row(&self, row: &Row) -> Result<(), String> {
        let next = self.path(row).with_extension("next");
        fs::write(&next, serde_json::to_vec(row).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        fs::rename(next, self.path(row)).map_err(|e| e.to_string())
    }
    fn rows(&self) -> Result<Vec<Row>, String> {
        let mut rows = vec![];
        for entry in fs::read_dir(&self.root).map_err(|e| e.to_string())? {
            let path = entry.map_err(|e| e.to_string())?.path();
            if path.extension().is_some_and(|e| e == "json") {
                let row: Row = serde_json::from_slice(&fs::read(&path).map_err(|e| e.to_string())?)
                    .map_err(|e| {
                        format!("invalid simulator ownership: {e}; repair the pool record")
                    })?;
                if !row.name.starts_with(PREFIX) || self.path(&row) != path {
                    return Err(
                        "simulator ownership name is invalid; repair the pool record".into(),
                    );
                }
                rows.push(row);
            }
        }
        rows.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(rows)
    }
    fn devices(&self) -> Result<Value, String> {
        serde_json::from_str(&self.sim.run(&["list", "devices", "-j"])?).map_err(|e| e.to_string())
    }
    fn device<'a>(
        &self,
        row: &Row,
        list: &'a Value,
    ) -> Result<Option<(&'a str, &'a Value)>, String> {
        // A test device may only be reaped after its creation returned an id.
        if row.disposable && row.id.is_empty() {
            return Ok(None);
        }
        let found = list["devices"]
            .as_object()
            .ok_or("simulator list has no devices")?
            .iter()
            .find_map(|(runtime, rows)| {
                let device = rows.as_array()?.iter().find(|d| {
                    if row.id.is_empty() {
                        d["name"] == row.name
                    } else {
                        d["udid"] == row.id
                    }
                })?;
                Some((runtime.as_str(), device))
            });
        if found.is_some_and(|(_, d)| d["name"] != row.name) || !row.name.starts_with(PREFIX) {
            return Err(
                "simulator ownership differs from its creation intent; inspect the pool record"
                    .into(),
            );
        }
        Ok(found)
    }
    fn clean(&self, row: &mut Row) -> Result<(), String> {
        for app in row.app.clone().into_iter().chain(row.alternate.clone()) {
            // A crash can precede install or follow uninstall. Only an absent app is benign.
            match self.sim.run(&["get_app_container", &row.id, &app, "data"]) {
                Ok(path) => {
                    let path = PathBuf::from(path);
                    self.container(row, &path)?;
                    row.container = Some(path);
                    self.save(row)?;
                    self.sim.run(&["uninstall", &row.id, &app])?;
                }
                Err(e) if e.contains("No such file or directory") => {}
                Err(e) => return Err(e),
            }
            if let Some(path) = &row.container {
                self.container(row, path)?;
                if path.exists() {
                    fs::remove_dir_all(path).map_err(|e| e.to_string())?;
                }
            }
        }
        if row.app.is_some() {
            self.sim.run(&["keychain", &row.id, "reset"])?;
            self.sim.run(&["pbcopy", &row.id])?;
            row.app = None;
            row.alternate = None;
            row.container = None;
            self.save(row)?;
        }
        Ok(())
    }
    fn container(&self, row: &Row, path: &Path) -> Result<(), String> {
        let suffix = format!("{}/data/Containers/Data/Application/", row.id);
        if !path.is_absolute()
            || !path.to_string_lossy().contains(&suffix)
            || path
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return Err(
                "app container is outside the leased simulator; inspect its ownership".into(),
            );
        }
        Ok(())
    }
    fn inventory(&self) -> Result<(Vec<Row>, Value, Vec<Lease>), String> {
        let rows = {
            let _lock = self.lock("pool inventory")?;
            self.rows()?
        };
        // A registry claim protects a row while simulator commands run.
        // Take the records before the tool's snapshot so a newer intent cannot be reaped.
        let list = self.devices()?;
        let leases = self.registry.list()?;
        Ok((rows, list, leases))
    }

    fn claim_row(&self, row: &Row, holder: Holder) -> Result<Option<Claim>, String> {
        let resource = row.resource();
        let claim = match self.registry.claim(&resource, holder.clone(), None) {
            Ok(claim) => claim,
            Err(error) => {
                if self
                    .registry
                    .list()?
                    .iter()
                    .any(|l| l.resource == resource && l.alive)
                {
                    return Ok(None);
                }
                // The conflicting claim can have been released before the inventory.
                self.registry
                    .claim(&resource, holder, None)
                    .map_err(|_| error)?
            }
        };
        let current = {
            let _lock = self.lock(&row.name)?;
            self.rows()?.contains(row)
        };
        Ok(current.then_some(claim))
    }

    fn forget(&self, row: &Row) -> Result<(), String> {
        let _lock = self.lock(&row.name)?;
        fs::remove_file(self.path(row)).map_err(|e| e.to_string())
    }

    fn delete(&self, row: &Row, device: Option<(&str, &Value)>) -> Result<(), String> {
        if let Some((_, device)) = device {
            let id = device["udid"].as_str().ok_or("simulator id is missing")?;
            let shutdown = if device["state"] != "Shutdown" {
                self.sim.run(&["shutdown", id]).map(drop)
            } else {
                Ok(())
            };
            self.sim
                .run(&["delete", id])
                .map_err(|delete| match shutdown {
                    Ok(()) => delete,
                    Err(shutdown) => format!("{shutdown}; {delete}"),
                })?;
        }
        self.forget(row)
    }

    fn reaping(&self, row: &Row, device: Option<(&str, &Value)>) -> Result<bool, String> {
        let holder = Holder::current("pool-cleanup", &self.root)?;
        let Some(_claim) = self.claim_row(row, holder.clone())? else {
            return Ok(false);
        };
        // A recovered creation intent is keyed by name until it acquires its device id.
        let _device_claim = if let Some((_, device)) = device.filter(|_| row.id.is_empty()) {
            let id = device["udid"].as_str().ok_or("simulator id is missing")?;
            Some(
                self.registry
                    .claim(&format!("simulator:pool:{id}"), holder, None)?,
            )
        } else {
            None
        };
        self.delete(row, device)?;
        Ok(true)
    }

    fn reserve(
        &self,
        holder: &Holder,
        now: u64,
        disposable: bool,
        fresh: bool,
        pin: simulator::SimulatorPin<'_>,
    ) -> Result<(Row, Claim, Option<Value>), TakeError> {
        let mut started = Instant::now();
        loop {
            if started.elapsed() >= LOCK_WAIT {
                return Err("simulator pool ownership kept changing; retry the open".into());
            }
            let (rows, list, leases) = self.inventory()?;
            let mut free = Vec::new();
            let mut busy = Vec::new();
            let mut foreign = false;
            let mut changed = false;
            for row in &rows {
                if let Some(lease) = leases
                    .iter()
                    .find(|l| l.resource == row.resource() && l.alive)
                {
                    busy.push(lease.contention());
                    foreign |= lease.holder.pid != holder.pid;
                    continue;
                }
                let device = self.device(row, &list)?;
                if let Some((runtime, device)) = device {
                    if runtime == pin.runtime
                        && device["deviceTypeIdentifier"] == pin.device_type
                        && device["isAvailable"] == true
                        && !row.disposable
                        && !Self::expired(row, now)
                    {
                        free.push((row, runtime, device));
                        continue;
                    }
                }
                changed |= self.reaping(row, device)?;
            }
            if changed {
                started = Instant::now();
                continue;
            }
            // Prefer a clean idle record, then prefer avoiding a boot.
            free.sort_by_key(|(r, _, d)| {
                u8::from(r.idle == 0) + 2 * u8::from(d["state"] != "Booted")
            });
            if let Some((row, runtime, device)) = free.first() {
                if !disposable && !fresh {
                    if let Some(claim) = self.claim_row(row, holder.clone())? {
                        return Ok(((*row).clone(), claim, Some((*device).clone())));
                    }
                    continue;
                }
                if rows.len() >= LIMIT {
                    if self.reaping(row, Some((runtime, device)))? {
                        started = Instant::now();
                    }
                    continue;
                }
            }
            if rows.len() >= LIMIT {
                if busy.is_empty() && !disposable && !fresh {
                    continue;
                }
                let reason = if busy.is_empty() {
                    "idle devices remain; wait for their cleanup".into()
                } else {
                    format!(
                        "{}; close existing iOS hosts to free a device slot",
                        busy.join("; ")
                    )
                };
                return Err(TakeError::Occupied {
                    message: format!("simulator pool limit {LIMIT}: {reason}"),
                    foreign: foreign || busy.is_empty(),
                });
            }
            let stamp = SystemTime::UNIX_EPOCH
                .elapsed()
                .map_err(|e| e.to_string())?
                .as_nanos();
            let row = Row {
                name: format!("{PREFIX}{}-{stamp}", std::process::id()),
                id: String::new(),
                app: None,
                alternate: None,
                container: None,
                idle: 0,
                disposable,
            };
            let claim = self.registry.claim(&row.resource(), holder.clone(), None)?;
            {
                let _lock = self.lock(&holder.session)?;
                if self.rows()?.len() >= LIMIT {
                    continue;
                }
                self.write_row(&row)?;
            }
            return Ok((row, claim, None));
        }
    }

    fn expired(row: &Row, now: u64) -> bool {
        row.idle != 0 && now.saturating_sub(row.idle) >= IDLE_MS
    }

    fn boot(
        &self,
        row: &Row,
        booted: bool,
        stage: &mut impl FnMut(&str) -> Result<(), String>,
    ) -> Result<Result<(), String>, String> {
        if !booted {
            stage("simulator boot")?;
            if row.app.is_some() {
                self.sim.run(&["erase", &row.id])?;
            }
            if let Err(error) = self.sim.run(&["boot", &row.id]) {
                return Ok(Err(error));
            }
        }
        // Only assignment or a cleaned idle record witnesses a completed boot.
        if !booted || row.app.is_none() && row.idle == 0 {
            stage("simulator bootstatus")?;
            return Ok(self.sim.run(&["bootstatus", &row.id, "-b"]).map(drop));
        }
        Ok(Ok(()))
    }

    fn take(
        &self,
        holder: Holder,
        app: &str,
        now: u64,
        disposable: bool,
        mut stage: impl FnMut(&str) -> Result<(), String>,
    ) -> Result<(Row, Claim), TakeError> {
        let pin = simulator::pin();
        let selection = pin
            .validate(&self.sim.run(simulator::INVENTORY_ARGS)?)
            .map_err(|error| error.to_string())?;
        for retry in [false, true] {
            let (mut row, mut claim, device) =
                self.reserve(&holder, now, disposable, retry, pin)?;
            let created = device.is_none();
            let pending = row.id.is_empty();
            let booted = if let Some(device) = device {
                if row.id.is_empty() {
                    row.id = device["udid"]
                        .as_str()
                        .ok_or("simulator id is missing")?
                        .into();
                }
                device["state"] == "Booted"
            } else {
                if let Err(error) = stage("simulator create") {
                    self.forget(&row)?;
                    return Err(error.into());
                }
                row.id = self
                    .sim
                    .run(&["create", &row.name, pin.device_type, pin.runtime])?;
                false
            };
            if pending {
                let real = self.registry.claim(&row.resource(), holder.clone(), None)?;
                self.save(&row)?;
                claim = real;
            }
            match self.boot(&row, booted, &mut stage) {
                Ok(Ok(())) => {
                    self.clean(&mut row)?;
                    row.app = Some(app.into());
                    row.idle = 0;
                    self.save(&row)?;
                    eprintln!("{selection}");
                    return Ok((row, claim));
                }
                Err(error) if !created => return Err(error.into()),
                result => {
                    let (error, retryable) = match result {
                        Ok(Err(error)) => (error, true),
                        Err(error) => (error, false),
                        Ok(Ok(())) => unreachable!(),
                    };
                    let cleanup = || {
                        let list = self.devices()?;
                        self.delete(&row, self.device(&row, &list)?)
                    };
                    cleanup().map_err(|cleanup| format!("{error}; cleanup failed: {cleanup}"))?;
                    if retry || !retryable {
                        return Err(error.into());
                    }
                }
            }
        }
        unreachable!("the second attempt returns")
    }

    fn release(&self, row: &mut Row, claim: &mut Claim, now: u64) -> Result<(), String> {
        if claim.is_released() {
            return Ok(());
        }
        if row.disposable {
            let list = self.devices()?;
            self.delete(row, self.device(row, &list)?)?;
        } else {
            self.clean(row)?;
            row.idle = now;
            self.save(row)?;
        }
        claim.release()?;
        self.reap_idle(now)
    }

    fn reap_idle(&self, now: u64) -> Result<(), String> {
        let (rows, list, leases) = self.inventory()?;
        let live = leases.iter().any(|l| {
            l.resource.starts_with("simulator:pool:")
                && l.alive
                && l.holder.session != "pool-cleanup"
        });
        let mut errors = Vec::new();
        for row in rows {
            if !live || Self::expired(&row, now) {
                if !leases
                    .iter()
                    .any(|l| l.resource == row.resource() && l.alive)
                {
                    if let Err(error) = self
                        .device(&row, &list)
                        .and_then(|device| self.reaping(&row, device).map(drop))
                    {
                        errors.push(error);
                    }
                }
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("; "))
        }
    }
}

pub(super) struct Device<S: Simctl = Platform> {
    pub id: String,
    pool: Pool<S>,
    row: Row,
    claim: Claim,
    pids: Vec<i32>,
    closed: bool,
    borrowed: bool,
}
impl Device<Platform> {
    pub fn lease(
        holder: Holder,
        app: &str,
        disposable: bool,
        stage: impl FnMut(&str) -> Result<(), String>,
    ) -> Result<Self, String> {
        let mut stage = stage;
        #[cfg(test)]
        if std::env::var_os("EXACT_TEST_BOOTED_SIMULATOR").is_some() {
            let device =
                simulator::Simulator::named("session-tests").map_err(|error| error.to_string())?;
            let borrowed = Self::borrow_ready(holder, &device.id)?;
            stage("simulator bootstatus")?;
            borrowed.pool.sim.run(&["bootstatus", &device.id, "-b"])?;
            return Ok(borrowed);
        }
        let pool = Pool::machine()?;
        let (row, claim) = take_with_hourly_wait(|| {
            pool.take(holder.clone(), app, now_ms(), disposable, &mut stage)
        })?;
        Ok(Self::leased(pool, row, claim))
    }

    pub(super) fn lease_isolated(
        root: &Path,
        holder: Holder,
        app: &str,
        stage: impl FnMut(&str) -> Result<(), String>,
    ) -> Result<Self, String> {
        let pool = Pool {
            root: root.join("simulator"),
            registry: Registry::at(root.join("simulator-leases")),
            sim: Platform,
        };
        let (row, claim) = pool.take(holder, app, now_ms(), true, stage)?;
        Ok(Self::leased(pool, row, claim))
    }

    #[cfg(test)]
    pub(super) fn borrow_ready(holder: Holder, id: &str) -> Result<Self, String> {
        let pool = Pool::machine()?;
        let pin = simulator::pin();
        let devices = pool.devices()?;
        if devices["devices"][pin.runtime]
            .as_array()
            .into_iter()
            .flatten()
            .any(|device| {
                device["udid"] == id
                    && device["name"]
                        .as_str()
                        .is_some_and(|name| name.starts_with(PREFIX))
            })
        {
            return Err("a borrowed simulator must be outside the session pool".into());
        }
        let claim = pool
            .registry
            .claim(&format!("simulator:test:{id}"), holder, None)?;
        let row = Row {
            name: format!("{PREFIX}borrowed-{id}"),
            id: id.into(),
            app: None,
            alternate: None,
            container: None,
            idle: 0,
            disposable: false,
        };
        Ok(Self {
            id: id.into(),
            pool,
            row,
            claim,
            pids: vec![],
            closed: false,
            borrowed: true,
        })
    }
}

impl<S: Simctl> Device<S> {
    fn leased(pool: Pool<S>, row: Row, claim: Claim) -> Self {
        Self {
            id: row.id.clone(),
            pool,
            row,
            claim,
            pids: vec![],
            closed: false,
            borrowed: false,
        }
    }

    pub fn install(&mut self, product: &Product) -> Result<(), String> {
        if self.borrowed {
            return self.install_borrowed(product);
        }
        if self.row.app.as_ref() != Some(&product.identifier)
            && self.row.alternate.as_ref() != Some(&product.identifier)
        {
            if self.row.alternate.is_some() {
                return Err(
                    "the lease holds two bundle slots; retire the edit before installing".into(),
                );
            }
            self.row.alternate = Some(product.identifier.clone());
            self.pool.save(&self.row)?;
        }
        self.install_bundle(product)
    }

    fn install_bundle(&self, product: &Product) -> Result<(), String> {
        self.pool
            .sim
            .run(&[
                "install",
                &self.id,
                product.bundle.to_str().ok_or("bundle is not UTF-8")?,
            ])
            .map(|_| ())
    }

    fn install_borrowed(&mut self, product: &Product) -> Result<(), String> {
        let identifier = &product.identifier;
        match self.pool.sim.run(&["get_app_container", &self.id, identifier, "app"]) {
            Ok(_) => return Err(format!(
                "bundle {identifier} is already installed on the borrowed simulator; choose a different session or app identifier"
            )),
            Err(error) if error.contains("No such file or directory") => {}
            Err(error) => return Err(error),
        }
        if self.row.app.is_some() && self.row.alternate.is_some() {
            return Err(
                "the lease holds two bundle slots; retire the edit before installing".into(),
            );
        }
        self.install_bundle(product)?;
        let slot = if self.row.app.is_none() {
            &mut self.row.app
        } else {
            &mut self.row.alternate
        };
        *slot = Some(identifier.clone());
        Ok(())
    }

    fn forget_borrowed_install(&mut self, identifier: &str) {
        if self.borrowed {
            for slot in [&mut self.row.app, &mut self.row.alternate] {
                if slot.as_deref() == Some(identifier) {
                    *slot = None;
                }
            }
        }
    }

    pub fn uninstall(&mut self, identifier: &str, pid: i32) -> Result<(), String> {
        if ![&self.row.app, &self.row.alternate]
            .into_iter()
            .any(|app| app.as_deref() == Some(identifier))
        {
            return Err(
                "bundle is outside the leased simulator slots; inspect its ownership".into(),
            );
        }
        self.pool.sim.run(&["uninstall", &self.id, identifier])?;
        self.forget_borrowed_install(identifier);
        self.pids.retain(|&p| p != pid);
        Ok(())
    }
    pub fn ensure_uninstalled(&mut self, identifier: &str, pid: i32) -> Result<(), String> {
        match self.uninstall(identifier, pid) {
            Ok(()) => Ok(()),
            Err(error) => {
                match self
                    .pool
                    .sim
                    .run(&["get_app_container", &self.id, identifier, "data"])
                {
                    Err(absent) if absent.contains("No such file or directory") => {
                        self.forget_borrowed_install(identifier);
                        self.pids.retain(|&p| p != pid);
                        Ok(())
                    }
                    _ => Err(error),
                }
            }
        }
    }
    pub fn live(&self, pid: i32) -> Result<(), String> {
        if self.pids.contains(&pid)
            && exact_session_host::lease::process_identity(pid as u32)?.is_some()
        {
            Ok(())
        } else {
            Err("the recorded process has exited".into())
        }
    }
    #[cfg(test)]
    pub fn documents(&self, product: &Product) -> Result<PathBuf, String> {
        self.pool
            .sim
            .run(&["get_app_container", &self.id, &product.identifier, "data"])
            .map(|p| PathBuf::from(p).join("Documents"))
    }
    fn launch(&self, identifier: &str, args: &[&str]) -> Result<i32, String> {
        let output = self
            .pool
            .sim
            .run(&[&["launch", &self.id, identifier], args].concat())?;
        output
            .rsplit(':')
            .next()
            .ok_or("launch returned no PID")?
            .trim()
            .parse()
            .map_err(|_| "launch returned an invalid PID".into())
    }
    pub fn start(&mut self, product: &Product, args: &[&str]) -> Result<i32, String> {
        let pid = self.launch(&product.identifier, args)?;
        self.pids.push(pid);
        Ok(pid)
    }
    pub fn foreground(&mut self, identifier: &str, pid: i32, args: &[&str]) -> Result<(), String> {
        self.live(pid)?;
        let resumed = self.launch(identifier, args)?;
        if resumed == pid {
            return self.live(pid);
        }
        self.pids.push(resumed);
        self.stop(resumed)?;
        Err("the previous process exited before it could return to the foreground".into())
    }
    pub fn stop(&mut self, pid: i32) -> Result<(), String> {
        let index = self
            .pids
            .iter()
            .position(|p| *p == pid)
            .ok_or("refusing to stop an unrecorded PID")?;
        exact_apple_tool::terminate(pid).map_err(|e| e.to_string())?;
        self.pids.remove(index);
        Ok(())
    }
    fn release_lease(&mut self) -> Result<(), String> {
        if self.borrowed {
            if self.claim.is_released() {
                return Ok(());
            }
            for identifier in self
                .row
                .app
                .clone()
                .into_iter()
                .chain(self.row.alternate.clone())
            {
                self.ensure_uninstalled(&identifier, 0)?;
            }
            return self.claim.release();
        }
        self.pool.release(&mut self.row, &mut self.claim, now_ms())
    }

    pub fn is_closed(&self) -> bool {
        self.closed
    }

    pub fn delete(&mut self) -> Result<(), String> {
        if self.closed {
            return Ok(());
        }
        let result = self.release_lease();
        if self.claim.is_released() {
            self.pids.clear(); // Uninstall ends the host; a future PID reuse carries no authority.
            self.closed = true;
        }
        result
    }
}
impl<S: Simctl> Drop for Device<S> {
    fn drop(&mut self) {
        if !self.closed {
            let _ = self.delete();
        }
    }
}

#[cfg(test)]
pub(super) mod tests;
