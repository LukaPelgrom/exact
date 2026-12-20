//! Player-owned settings kept outside the world, its save and its hash.
use crate::{refusal, Bindings, Refusal, Session};
use exact_game_core::Player;
use exact_game_input::BindingError;

const MAGIC: &[u8; 9] = b"EXACT3PS\x01";
const UNBOUND: &str = "#unbound";

/// A player and the name of an action or axis.
pub(crate) type Target = (Player, String);

fn targets(bindings: &Bindings) -> Vec<Target> {
    let mut targets = vec![];
    bindings.each(|player, name, _, _| targets.push((player, name.to_owned())));
    targets
}

/// An older reader treats removal records as comments in the bindings text.
/// Changing the header would make that reader discard the entire saved world.
fn removals(text: &str, bindings: &Bindings) -> Result<Vec<Target>, Refusal> {
    let bad = |why: &str| refusal::settings_invalid(why.into());
    let mut removed = Vec::new();
    for row in text.lines().filter_map(|line| line.strip_prefix(UNBOUND)) {
        let (player, name) = row
            .strip_prefix(" p")
            .and_then(|row| row.split_once(' '))
            .ok_or_else(|| bad("an unbound target needs a player and a name"))?;
        let player = Player(
            player
                .parse()
                .map_err(|_| bad("invalid player in unbound target"))?,
        );
        Bindings::check_target(name).map_err(|_| bad("invalid name in unbound target"))?;
        let target = (player, name.to_owned());
        if removed.last().is_some_and(|last| *last >= target) {
            return Err(bad("unbound targets are not in ascending order"));
        }
        removed.push(target);
    }
    if !removed.is_empty() {
        let mut overlap = false;
        bindings.each(|player, name, _, _| {
            overlap |= removed
                .binary_search_by(|(p, n)| (*p, n.as_str()).cmp(&(player, name)))
                .is_ok();
        });
        if overlap {
            return Err(bad("an unbound target is also bound"));
        }
    }
    Ok(removed)
}

/// A target stays removed until the player assigns a control to it again.
pub(crate) fn unbound_after(
    removed: &[Target],
    current: &Bindings,
    next: &Bindings,
) -> Vec<Target> {
    let mut unbound = targets(current);
    unbound.extend_from_slice(removed);
    unbound.sort_unstable();
    unbound.dedup();
    let mut bound = targets(next);
    bound.sort_unstable();
    unbound.retain(|target| bound.binary_search(target).is_err());
    unbound
}

/// A bus volume in thousandths, independent of simulation state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Volume {
    pub bus: u64,
    pub level: u16,
}

/// A player's whole bindings table, the targets the player removed from it and
/// the bus volumes, restored before the first tick.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlayerSettings {
    bindings: Option<Bindings>,
    volumes: Vec<Volume>,
    // Sorted and distinct, and none is in `bindings`.
    unbound: Vec<Target>,
}

impl PlayerSettings {
    pub fn new(bindings: Option<Bindings>) -> Self {
        Self {
            bindings,
            ..Self::default()
        }
    }

    pub fn bindings(&self) -> Option<&Bindings> {
        self.bindings.as_ref()
    }

    pub fn volumes(&self) -> &[Volume] {
        &self.volumes
    }

    pub fn set_volume(&mut self, bus: u64, level: u16) -> Result<(), Refusal> {
        if level > 1000 {
            return Err(refusal::volume_invalid(bus, level));
        }
        let at = self.volumes.partition_point(|old| old.bus < bus);
        if self.volumes.get(at).is_some_and(|old| old.bus == bus) {
            self.volumes[at].level = level;
        } else {
            self.volumes.insert(at, Volume { bus, level });
        }
        Ok(())
    }

    /// Add free controls for new actions and axes, preserving player choices.
    /// Report each conflict and each target whose kind changed.
    pub fn add_stated(&mut self, stated: &Bindings) -> Vec<String> {
        let Some(kept) = &mut self.bindings else {
            self.bindings = Some(stated.clone());
            return vec![];
        };
        if kept == stated {
            return vec![];
        }
        // Test against the original table so the first key added for a new
        // action does not exclude its other keys.
        let mut old = vec![];
        kept.each(|player, name, _, shaping| {
            old.push(((player, name.to_owned()), shaping.is_some()));
        });
        old.sort_unstable();
        let mut left = vec![];
        stated.each(|player, name, controls, shaping| {
            let compare = |(p, n): &Target| (*p, n.as_str()).cmp(&(player, name));
            if let Ok(i) = old.binary_search_by(|(target, _)| compare(target)) {
                let axis = old[i].1;
                if shaping.is_some() == axis {
                    return;
                }
                let kind = |axis| if axis { "an axis" } else { "an action" };
                let line = format!(
                    "p{} `{name}` is stated as {} and kept as {}, so it is not added; fix: state it under a new name",
                    player.0,
                    kind(shaping.is_some()),
                    kind(axis)
                );
                if !left.contains(&line) {
                    left.push(line);
                }
                return;
            }
            if self.unbound.binary_search_by(compare).is_ok() {
                return;
            }
            let added = match (controls, shaping) {
                (&[up, down, left, right], Some(shaping)) => {
                    kept.bind_composite(player, name, [up, down, left, right], shaping)
                }
                (_, Some(shaping)) => kept.bind_axis(player, name, controls[0], shaping),
                (_, None) => kept.bind_action(player, name, controls[0]),
            };
            let why = match added.map(drop) {
                Ok(()) => return,
                Err(BindingError::Ambiguous(_, a, of_a, b, of_b)) => {
                    let (control, other) = if of_a == name { (b, of_b) } else { (a, of_a) };
                    format!("the kept bindings give `{control}` to `{other}`; fix: rebind `{other}` to free `{control}`, or state `{name}` on another control")
                }
                Err(error) => error.to_string(),
            };
            let controls = controls.join("/");
            left.push(format!(
                "p{} `{name}` is not bound to `{controls}`: {why}",
                player.0
            ));
        });
        left
    }

    pub fn encode(&self) -> Vec<u8> {
        use std::fmt::Write;
        let mut text = self.bindings.as_ref().map(Bindings::to_text);
        if let Some(text) = &mut text {
            for (player, name) in &self.unbound {
                writeln!(text, "{UNBOUND} p{} {name}", player.0).unwrap();
            }
        }
        let binding = text.as_deref().unwrap_or("").as_bytes();
        let mut bytes =
            Vec::with_capacity(MAGIC.len() + 10 + binding.len() + self.volumes.len() * 10);
        bytes.extend_from_slice(MAGIC);
        bytes.push(u8::from(text.is_some()));
        bytes.extend_from_slice(&(binding.len() as u32).to_le_bytes());
        bytes.extend_from_slice(binding);
        bytes.extend_from_slice(&(self.volumes.len() as u32).to_le_bytes());
        for volume in &self.volumes {
            bytes.extend_from_slice(&volume.bus.to_le_bytes());
            bytes.extend_from_slice(&volume.level.to_le_bytes());
        }
        bytes
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, Refusal> {
        let bad = |why: &str| refusal::settings_invalid(why.into());
        if !bytes.starts_with(MAGIC) {
            return Err(bad("the header or version differs"));
        }
        let mut at = MAGIC.len();
        let take = |at: &mut usize, n: usize| -> Result<&[u8], Refusal> {
            let end = at.checked_add(n).ok_or_else(|| bad("a length overflows"))?;
            let found = bytes
                .get(*at..end)
                .ok_or_else(|| bad("the bytes end early"))?;
            *at = end;
            Ok(found)
        };
        let present = take(&mut at, 1)?[0];
        if present > 1 {
            return Err(bad("the bindings flag is neither zero nor one"));
        }
        let n = u32::from_le_bytes(take(&mut at, 4)?.try_into().unwrap()) as usize;
        let text =
            std::str::from_utf8(take(&mut at, n)?).map_err(|_| bad("bindings are not UTF-8"))?;
        let bindings = match present {
            0 if text.is_empty() => None,
            0 => return Err(bad("absent bindings have bytes")),
            _ => Some(Bindings::parse(text).map_err(|e| bad(&e.to_string()))?),
        };
        let count = u32::from_le_bytes(take(&mut at, 4)?.try_into().unwrap()) as usize;
        if count > bytes.len().saturating_sub(at) / 10 {
            return Err(bad("the volume count exceeds the bytes left"));
        }
        let mut settings = Self::new(bindings);
        if let Some(bindings) = &settings.bindings {
            settings.unbound = removals(text, bindings)?;
        }
        for _ in 0..count {
            let bus = u64::from_le_bytes(take(&mut at, 8)?.try_into().unwrap());
            let level = u16::from_le_bytes(take(&mut at, 2)?.try_into().unwrap());
            settings.set_volume(bus, level)?;
        }
        if at != bytes.len() {
            return Err(bad("bytes follow the last volume"));
        }
        Ok(settings)
    }
}

impl<V: crate::ViewStorage> Session<V> {
    /// Restores player settings before input or a tick is admitted.
    pub fn restore_settings(&mut self, settings: PlayerSettings) -> Result<(), Refusal> {
        if let Some(bindings) = settings.bindings {
            self.restore_bindings(bindings, settings.unbound)?;
        }
        self.volumes = settings.volumes;
        Ok(())
    }

    /// Install the validated volumes alone, leaving active input rules untouched.
    pub fn restore_volumes(&mut self, settings: PlayerSettings) {
        self.volumes = settings.volumes;
    }

    /// Levels for a newly attached consumer, including settings restored at launch.
    pub fn volumes(&self) -> &[Volume] {
        &self.volumes
    }

    /// The current player settings, separate from the simulation.
    pub fn settings(&self) -> PlayerSettings {
        let (bindings, unbound) = self.settings_bindings();
        PlayerSettings {
            bindings,
            volumes: self.volumes.clone(),
            unbound,
        }
    }
}
