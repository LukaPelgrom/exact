//! Sample queued input against a single displayed frame (LLP 1197 D1).
use crate::{position, Display, Input, Message};

#[cfg(feature = "paired-arrows")]
pub(crate) fn check_arrows<C: crate::Sources>(plan: &exact_plan::Plan) -> Result<(), String> {
    use exact_core_plan::vocab::NodeType;
    if C::ROOT_HORIZONTAL && (C::ROOT_ARROWS || C::ROOT_GRID.is_some()) {
        return Err("Choose one root arrow policy".into());
    }
    let root_arrows = C::ROOT_HORIZONTAL || C::ROOT_ARROWS;
    if C::BUTTON_KEYS && (!root_arrows || C::ROOT_GRID.is_some()) {
        return Err("BUTTON_KEYS requires ROOT_ARROWS or ROOT_HORIZONTAL without a grid".into());
    }
    if root_arrows || C::ROOT_GRID.is_some() {
        let key = exact_plan::EventKind::Key;
        let mut listeners = exact_core_plan::native_tables::listeners(plan, key);
        let root = listeners.next().filter(|(_, node)| {
            node.parent.is_none() && node.arm.is_none() && node.node_type == NodeType::View as u8
        });
        let Some((id, _)) = root else {
            return Err("Root arrows need a permanent root view with a keydown listener".into());
        };
        let mut actions = plan
            .handlers
            .iter()
            .filter(|h| h.event == key)
            .map(|h| h.action);
        let action = actions.next();
        for (_, row) in listeners {
            if !C::BUTTON_KEYS {
                return Err("Root arrows need one permanent root listener. Enable BUTTON_KEYS to bind its action on buttons".into());
            }
            let button =
                row.node_type == NodeType::Pressable as u8 || exact_core_plan::button(plan, &row);
            let mut parents =
                std::iter::successors(exact_core_plan::enclosing_row(plan, &row), |&n| {
                    exact_core_plan::enclosing_row(plan, &plan.node(n))
                });
            if !button || actions.next() != action || !parents.any(|n| n == id) {
                return Err(
                    "Only buttons under the permanent root can share its keydown action".into(),
                );
            }
        }
        if actions.next().is_some() {
            return Err("Root arrows allow one keydown action per target".into());
        }
    }
    Ok(())
}

impl<C: crate::Sources> Display<C> {
    /// Consume up to 64 wheel turns, eight plain edits or four navigation steps. Keep the first
    /// different message with the identity it had at receipt.
    pub fn sample(
        &mut self,
        mut event: Message,
        pending: &mut Option<Message>,
        mut poll: impl FnMut() -> Option<Message>,
    ) -> Result<Message, String> {
        #[cfg(feature = "fields")]
        if event.field.is_some() && !self.host.stale() {
            return self.sample_edits(event, pending, poll);
        }
        let input = self.view.accept(&event);
        #[cfg(feature = "paired-arrows")]
        if let Some(Input::Stroke(key, held, false)) = input {
            if (C::ROOT_HORIZONTAL || C::ROOT_ARROWS || C::ROOT_GRID.is_some())
                && held == Default::default()
            {
                let next = || {
                    *pending = poll();
                    match self.view.accept(pending.as_ref()?) {
                        Some(Input::Stroke(name, modifiers, false)) if modifiers == held => {
                            Some(name)
                        }
                        _ => None,
                    }
                };
                let moved = if C::ROOT_HORIZONTAL {
                    self.host.sample_horizontal(key, next)?
                } else {
                    self.host.sample_moves(key, C::ROOT_GRID, next)?
                };
                if let Some((after, consumed)) = moved {
                    if consumed {
                        *pending = None;
                    }
                    event.input = match after {
                        display::After::Stay => Input::Tick,
                        _ => Input::Close,
                    };
                }
            }
            return Ok(event);
        }
        let Some(Input::Wheel(x, y, dy)) = input else {
            return Ok(event);
        };
        if self.host.stale() || self.host.deadline().is_some() {
            return Ok(event);
        }
        let more = std::iter::from_fn(|| {
            let next = poll()?;
            match self.view.accept(&next) {
                Some(Input::Wheel(u, v, d))
                    if (x, y) == (u, v) && d.signum() == dy.signum() && d != 0. =>
                {
                    Some(d)
                }
                _ => {
                    *pending = Some(next);
                    None
                }
            }
        });
        let (x, y) = position(&self.host, Some(&self.view), x, y);
        self.host.wheel_series(x, y, dy, more.take(63))?;
        self.view.sampled = self.host.stale();
        event.input = Input::Tick;
        Ok(event)
    }
}
