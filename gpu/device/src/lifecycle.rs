use crate::{Scalar, Size};
/// Attachment and idle reasons are independent; only loss requires resource rebuilding.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SurfaceState {
    pub attached: Option<(Size, Scalar)>,
    pub resting: bool,
    pub hidden: bool,
    pub interrupted: bool,
    pub lost: bool,
}
/// Host events. Resize retains its dimensions through every idle reason.
/// Setting an already set reason, clearing an absent reason, or capturing while idle is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Attach(Size, Scalar),
    Resize(Size, Scalar),
    Rest,
    Wake,
    Hide,
    Show,
    Interrupt,
    Restore,
    Lose,
    Recover,
    Capture,
    Detach,
}
/// Client work required by a successful transition. Detach preserves all GPU resources.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Configure { size: Size, scale: Scalar },
    None,
    Capture,
    DropResources,
    Rebuild { generation: u32 },
}
/// Pure surface lifecycle initialized from the device's generation.
/// Hosts send Lose/Recover with device loss/recovery; other events never end a generation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lifecycle {
    state: SurfaceState,
    generation: u32,
    #[cfg(test)]
    fault: u8,
}
impl Lifecycle {
    pub fn new(generation: u32) -> Self {
        Self {
            state: SurfaceState::default(),
            generation,
            #[cfg(test)]
            fault: 0,
        }
    }
    pub fn state(&self) -> SurfaceState {
        self.state
    }
    pub fn generation(&self) -> u32 {
        self.generation
    }
    /// Submission and capture require attachment with no idle reason.
    pub fn may_submit(&self) -> bool {
        let s = self.state;
        s.attached.is_some() && !s.resting && !s.hidden && !s.interrupted && !s.lost
    }
    pub fn apply(&mut self, event: Event) -> Result<Action, String> {
        use Event::*;
        let refusal = || {
            format!(
                "illegal transition {:?} + {event:?}; fix: attach for size, clear the matching idle reason, and recover only after loss",
                self.state
            )
        };
        if let Attach(size, scale) | Resize(size, scale) = event
            && (size.width == 0
                || size.height == 0
                || !scale.value().is_finite()
                || scale.value() <= 0.)
        {
            return Err(format!(
                "invalid {event:?}; fix: supply positive finite dimensions and scale"
            ));
        }
        let s = &self.state;
        let legal = match event {
            Attach(..) => s.attached.is_none(),
            Resize(..) | Detach => s.attached.is_some(),
            Rest => !s.resting,
            Wake => s.resting,
            Hide => !s.hidden,
            Show => s.hidden,
            Interrupt => !s.interrupted,
            Restore => s.interrupted,
            Lose => !s.lost,
            Recover => s.lost,
            Capture => self.may_submit(),
        };
        if !legal {
            return Err(refusal());
        }
        let was_active = self.may_submit();
        match event {
            Attach(size, scale) | Resize(size, scale) => self.state.attached = Some((size, scale)),
            Detach => self.state.attached = None,
            Rest => self.state.resting = true,
            Wake => self.state.resting = false,
            Hide => self.state.hidden = true,
            Show => self.state.hidden = false,
            Interrupt => self.state.interrupted = true,
            Restore => {
                self.state.interrupted = false;
                #[cfg(test)]
                if self.fault == 1 {
                    self.state.hidden = false;
                }
            }
            Lose => {
                self.state.lost = true;
                return Ok(Action::DropResources);
            }
            Recover => {
                let generation = self
                    .generation
                    .checked_add(1)
                    .ok_or("generation exhausted; fix: create a new session")?;
                self.generation = generation;
                #[cfg(test)]
                if self.fault == 2 {
                    self.generation -= 1;
                }
                self.state.lost = false;
                return Ok(Action::Rebuild {
                    generation: self.generation,
                });
            }
            Capture => return Ok(Action::Capture),
        }
        if self.may_submit() && (!was_active || matches!(event, Resize(..))) {
            let (size, scale) = self.state.attached.expect("active surface is attached");
            Ok(Action::Configure { size, scale })
        } else {
            Ok(Action::None)
        }
    }
}
#[cfg(test)]
#[path = "lifecycle_tests.rs"]
mod tests;
