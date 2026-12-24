//! A refusal belongs to the recorded turn. An action keeps the evaluator's diagnostic,
//! including the operand and byte offset when the fault came from its body.
use crate::{data::DataPath, CoreEngine};
use alloc::{format, string::String};
use exact_core::{layout_seam::LayoutRefusalKey, CoreFault};
use exact_core_plan::{ActionError, ReadSite, Trap};
use exact_engine_api::{Refusal, Verdict};
use exact_plan::{ActionsId, Plan};

exact_core::layout_diagnostics! {
    pub(super) fn describe_insets<const DATA: bool, const SELECT: u32>(
        error: &mut String, session: &exact_core_plan::Session<DATA, SELECT>,
    ) {
        use core::fmt::Write;
        let Some(driver) = session.core().layout_driver() else { return };
        for &(id, index, before, after) in driver.inset_changes() {
            let edge = ["top", "right", "bottom", "left", "keyboard"][index];
            match session.display_site(id).1 {
                Some(name) => write!(error, " Reader `{name}`"),
                None => write!(error, " Reader {}.{}", id.slot, id.generation),
            }.unwrap();
            let from = f64::from(before) / 64.;
            let to = f64::from(after) / 64.;
            write!(error, " {edge} {from} → {to} pt.").unwrap();
        }
    }
}

#[derive(Debug)]
pub struct ActionRefusal {
    pub action: Option<ActionsId>,
    pub error: ActionError,
    pub retry: bool,
    #[cfg(feature = "development")]
    pub detail: Option<String>,
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    /// The refusal of the last resize, by the solver's name and with its fix, if it was
    /// refused so: as `open` refuses the same layout at boot.
    pub fn resize_refusal(&self) -> Option<Refusal> {
        self.log.resize_refusal()
    }

    /// The diagnostic key for a recorded action or layout refusal.
    pub fn refusal(&self, turn: u64) -> Option<&'static str> {
        self.log.refusal::<SELECT>(turn)
    }

    /// The mounted handler and its original refusal, for a host to display.
    pub fn action_refusal(&self, turn: u64) -> Option<&ActionRefusal> {
        self.log.action_refusal(turn)
    }

    /// The last recorded turn's inset repair, when the host links it.
    pub fn inset_error(&self) -> Option<String> {
        let CoreFault::LayoutRefused(insets) = LayoutRefusalKey::UNSTABLE_INSETS else {
            return None;
        };
        let key = self.refusal(self.recorded().checked_sub(1)?)?;
        (key == insets.key()).then(|| {
            let error = format!("turn CommitRefused ({key}). {}", insets.fix());
            exact_core::layout_diagnostics! {
                let mut error = error;
                if let Some(session) = &self.session {
                    describe_insets(&mut error, session);
                }
            }
            error
        })
    }

    /// Display a refused input after rollback, even when the host has no turn inspector.
    pub fn turn_error(&self, verdict: Verdict) -> String {
        let styles = SELECT & (exact_core_plan::MOUNTED_STYLE | exact_core_plan::BOUND_STYLE) != 0;
        if verdict == Verdict::CommitRefused {
            if let Some(error) = self.inset_error() {
                return error;
            }
        }
        if (styles || cfg!(not(exact_literal_timers))) && verdict == Verdict::CommitRefused {
            let last = self.action_refusal(self.recorded().saturating_sub(1));
            match last.map(|r| &r.error) {
                Some(ActionError::MalformedStyle { binding }) if styles => {
                    let detail = exact_core_plan::style_refusal(&self.plan, *binding);
                    return format!("turn {verdict:?}. {detail}");
                }
                #[cfg(not(exact_literal_timers))]
                Some(ActionError::TaskInterval) => {
                    return "TaskInterval: use a whole delay from 1 through 4294967295 ms".into();
                }
                _ => {}
            }
        }
        format!("turn {verdict:?}; inspect the engine record")
    }
}

impl ActionRefusal {
    pub(super) fn new(action: Option<ActionsId>, error: ActionError, retry: bool) -> Self {
        #[cfg(feature = "development")]
        let detail = matches!(error, ActionError::RouterRefused)
            .then(crate::routing::take_router_refusal)
            .flatten();
        Self {
            action,
            error,
            retry,
            #[cfg(feature = "development")]
            detail,
        }
    }

    /// Format the recorded failure only when the host asks to display it.
    pub fn message(&self, plan: &Plan) -> String {
        if self.retry {
            return self.action.map_or_else(
                || "The waiting send remains due. Retry when a turn can be reserved.".into(),
                |id| {
                    format!(
                        "Continuation `{}` remains due. Retry when a turn can be reserved.",
                        plan.str(plan.action(id).name)
                    )
                },
            );
        }
        #[cfg(feature = "development")]
        if let Some(detail) = &self.detail {
            return detail.clone();
        }
        let detail = match &self.error {
            ActionError::Trap(trap @ Trap::Reader { .. }) => return trap.message(plan),
            ActionError::Trap(trap) => trap.message(plan),
            ActionError::NonFiniteValue { name } | ActionError::NonFiniteDerive { name } => {
                return format!("NonFiniteValue {{ name: {name:?} }}")
            }
            ActionError::MalformedStyle { binding } => {
                return exact_core_plan::style_refusal(plan, *binding)
            }
            ActionError::SlotType { slot } => format!("the write to `{slot}` has the wrong type"),
            ActionError::ArgumentType { param, .. } => {
                format!("argument `{param}` has the wrong type")
            }
            ActionError::RouterRefused => "the router it writes is refused".into(),
            error => format!("{error:?}"),
        };
        match self.action.and_then(|id| plan.actions.get(id.0 as usize)) {
            Some(row) => format!("Action `{}` refused because {detail}", plan.str(row.name)),
            None => detail,
        }
    }
}

#[derive(Debug)]
pub(super) enum Reason {
    Named(&'static str),
    Message(#[cfg_attr(not(feature = "development"), allow(dead_code))] String),
    Action(ActionRefusal),
}

impl Reason {
    pub(super) fn delivery(
        action: Option<ActionsId>,
        error: ActionError,
    ) -> (Self, exact_engine_api::Verdict) {
        use exact_core::{CoreFault, CoreVerdict, RefusalCause};
        use exact_engine_api::Verdict;
        if let ActionError::Core(CoreVerdict::Refused(RefusalCause::Fault(
            CoreFault::LayoutRefused(key),
        ))) = &error
        {
            return (Self::Named(key.key()), Verdict::CommitRefused);
        }
        let retry = matches!(
            error,
            ActionError::Core(CoreVerdict::ResourceExhausted | CoreVerdict::Door(_))
        );
        (
            Self::Action(ActionRefusal::new(action, error, retry)),
            if retry {
                Verdict::Delayed
            } else {
                Verdict::CommitRefused
            },
        )
    }

    pub(super) fn key<const SELECT: u32>(&self) -> &'static str {
        if const { SELECT & exact_core_plan::WINDOWS != 0 } {
            if let Self::Action(ActionRefusal {
                error: ActionError::Trap(trap),
                ..
            }) = self
            {
                if let Some(constraint) = trap.constraint() {
                    return constraint;
                }
            }
        }
        match self {
            Self::Named(key) => key,
            Self::Message(_) => "reply.refused",
            Self::Action(action) if action.retry => "action.retry",
            Self::Action(action) => match action.error {
                ActionError::Trap(exact_core_plan::Trap::NonFiniteSourceArgument { .. }) => {
                    "action.source-argument"
                }
                ActionError::Trap(Trap::Reader { site, .. }) => match site {
                    ReadSite::Derive(_) => "derive.trap",
                    ReadSite::Resource(_) => "resource.trap",
                    ReadSite::Region(_) => "region.trap",
                    ReadSite::Binding(_) => "binding.trap",
                },
                ActionError::Trap(_) => "action.trap",
                ActionError::MalformedStyle { .. } => "binding.style",
                ActionError::SlotType { .. } => "action.slot-type",
                ActionError::NonFiniteValue { .. } => "action.non-finite-value",
                ActionError::NonFiniteDerive { .. } => "action.non-finite-derive",
                ActionError::StringTooLong { .. } => "action.string-too-long",
                ActionError::Arity { .. } | ActionError::ArgumentType { .. } => "action.arguments",
                ActionError::Event(_) => "action.event",
                // A solver's refusal crosses the seam under its name (LLP 1190).
                ActionError::Core(exact_core::CoreVerdict::Refused(
                    exact_core::RefusalCause::Fault(exact_core::CoreFault::LayoutRefused(key)),
                )) => key.key(),
                _ => "action.refused",
            },
        }
    }
}
