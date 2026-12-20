//! Machine resources have one registry across worktrees (LLP 1172.025 A7).
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io,
    path::{Path, PathBuf},
    process::Command,
    time::SystemTime,
};

pub fn now_ms() -> u64 {
    let elapsed = SystemTime::UNIX_EPOCH.elapsed().expect("clock after epoch");
    elapsed.as_millis() as u64
}

/// Keep the start time printed by `ps` independent of the caller's language and time zone.
pub const PROCESS_START_ENV: [(&str, &str); 2] = [("LC_ALL", "C"), ("TZ", "UTC0")];

/// The process start identity distinguishes a reused process id from a live holder.
pub fn process_identity(pid: u32) -> Result<Option<String>, String> {
    ps_field(pid, "lstart=")
}

fn ps_field(pid: u32, field: &str) -> Result<Option<String>, String> {
    let out = Command::new("ps")
        .args(["-p", &pid.to_string(), "-o", field])
        .envs(PROCESS_START_ENV)
        .output()
        .map_err(|e| format!("cannot inspect lease holder: {e}; restore ps"))?;
    if !out.status.success() && out.status.code() != Some(1) {
        return Err("cannot inspect lease holder; check ps".into());
    }
    let text = std::str::from_utf8(&out.stdout).map_err(|e| e.to_string())?;
    let text = text.trim();
    Ok((out.status.success() && !text.is_empty()).then(|| text.to_owned()))
}

// ps etime prints [[days-]hours:]minutes:seconds.
fn elapsed_seconds(elapsed: &str) -> Result<u64, &'static str> {
    let invalid = "cannot read the lease holder's elapsed time. Check ps -o etime";
    let number = |s: &str| s.parse::<u32>().map(u64::from).map_err(|_| invalid);
    let (days, clock) = elapsed.split_once('-').unwrap_or(("0", elapsed));
    let (prefix, seconds) = clock.rsplit_once(':').ok_or(invalid)?;
    let (hours, minutes) = prefix.split_once(':').unwrap_or(("0", prefix));
    let hours = number(days)? * 24 + number(hours)?;
    Ok((hours * 60 + number(minutes)?) * 60 + number(seconds)?)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Holder {
    pub session: String,
    pub app: String,
    pub pid: u32,
    pub process: String,
}
impl Holder {
    pub fn current(session: &str, app: &Path) -> Result<Self, String> {
        let pid = std::process::id();
        let process = process_identity(pid)?.ok_or("cannot identify lease holder; check ps")?;
        Ok(Self {
            session: session.into(),
            app: app.display().to_string(),
            pid,
            process,
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Lease {
    pub resource: String,
    pub holder: Holder,
    pub taken_at_ms: u64,
    pub expires_at_ms: Option<u64>,
    pub alive: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Stored {
    #[serde(flatten)]
    lease: Lease,
    token: String,
    #[serde(default)]
    utc_start: bool,
}
impl Lease {
    // Older records lack the writer's time zone and language. Only a younger
    // process can have reused the PID. Sample the lease age before starting ps.
    fn legacy_holder_alive(&self) -> Result<bool, String> {
        let age = now_ms().saturating_sub(self.taken_at_ms) / 1000;
        let Some(elapsed) = ps_field(self.holder.pid, "etime=")? else {
            return Ok(false);
        };
        Ok(elapsed_seconds(&elapsed)? >= age)
    }
    pub fn contention(&self) -> String {
        let wait = self.expires_at_ms.map_or("until released".into(), |t| {
            format!("{} ms to expiry", t.saturating_sub(now_ms()))
        });
        format!(
            "{} held by session {} ({}, pid {}); wait {wait}",
            self.resource, self.holder.session, self.holder.app, self.holder.pid
        )
    }
}

#[derive(Clone)]
pub struct Registry(PathBuf);
impl Registry {
    pub fn at(root: PathBuf) -> Self {
        Self(root)
    }
    pub fn machine() -> Result<Self, String> {
        let home =
            std::env::var_os("HOME").ok_or("HOME is absent; set it to locate machine leases")?;
        Ok(Self(PathBuf::from(home).join(".cache/exact3/leases")))
    }
    fn lock(&self) -> io::Result<File> {
        fs::create_dir_all(&self.0)?;
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.0.join("lock"))?;
        file.lock()?;
        Ok(file)
    }
    fn path(&self, resource: &str) -> PathBuf {
        let key = resource.bytes().fold(0xcbf29ce484222325u64, |h, b| {
            (h ^ b as u64).wrapping_mul(0x100000001b3)
        });
        self.0.join(format!("{key:016x}.json"))
    }
    fn read(path: &Path) -> Result<Stored, String> {
        let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        serde_json::from_slice(&bytes)
            .map_err(|e| format!("{}: {e}; repair this lease", path.display()))
    }
    fn read_live(path: &Path) -> Result<Lease, String> {
        let record = Self::read(path)?;
        let mut lease = record.lease;
        lease.alive = if record.utc_start {
            process_identity(lease.holder.pid)?.as_ref() == Some(&lease.holder.process)
        } else {
            lease.legacy_holder_alive()?
        };
        Ok(lease)
    }
    pub fn list(&self) -> Result<Vec<Lease>, String> {
        let _lock = self.lock().map_err(|e| e.to_string())?;
        let mut leases = vec![];
        for entry in fs::read_dir(&self.0).map_err(|e| e.to_string())? {
            let path = entry.map_err(|e| e.to_string())?.path();
            if path.extension().is_some_and(|e| e == "json") {
                leases.push(Self::read_live(&path)?);
            }
        }
        leases.sort_by(|a, b| a.resource.cmp(&b.resource));
        Ok(leases)
    }
    pub fn claim(
        &self,
        resource: &str,
        holder: Holder,
        ttl_ms: Option<u64>,
    ) -> Result<Claim, String> {
        let _lock = self.lock().map_err(|e| e.to_string())?;
        let path = self.path(resource);
        let reclaimed = path.exists();
        if reclaimed {
            let old = Self::read_live(&path)?;
            if old.resource != resource {
                return Err("lease key collision; use another resource name".into());
            }
            if old.alive && old.expires_at_ms.is_none_or(|t| t > now_ms()) {
                return Err(old.contention());
            }
        }
        let taken_at_ms = now_ms();
        let token = format!("{}-{:?}", std::process::id(), SystemTime::now());
        let lease = Lease {
            resource: resource.into(),
            holder,
            taken_at_ms,
            expires_at_ms: ttl_ms.map(|t| taken_at_ms.saturating_add(t)),
            alive: true,
        };
        let lease = Stored {
            lease,
            token,
            utc_start: true,
        };
        let next = path.with_extension("next");
        let bytes = serde_json::to_vec(&lease).map_err(|e| e.to_string())?;
        fs::write(&next, bytes).map_err(|e| e.to_string())?;
        fs::rename(next, path).map_err(|e| e.to_string())?;
        Ok(Claim {
            registry: self.clone(),
            lease,
            reclaimed,
            released: false,
        })
    }
}

/// Release compares the ownership token under the same lock as claim and reclaim.
pub struct Claim {
    registry: Registry,
    lease: Stored,
    pub reclaimed: bool,
    released: bool,
}
impl Claim {
    pub fn resource(&self) -> &str {
        &self.lease.lease.resource
    }

    pub fn is_released(&self) -> bool {
        self.released
    }

    pub fn release(&mut self) -> Result<(), String> {
        if self.released {
            return Ok(());
        }
        let _lock = self.registry.lock().map_err(|e| e.to_string())?;
        let path = self.registry.path(&self.lease.lease.resource);
        if path.exists() && Registry::read(&path)?.token == self.lease.token {
            fs::remove_file(path).map_err(|e| e.to_string())?;
        }
        self.released = true;
        Ok(())
    }
}
impl Drop for Claim {
    fn drop(&mut self) {
        let _ = self.release();
    }
}

#[cfg(test)]
#[path = "lease_tests.rs"]
mod tests;
