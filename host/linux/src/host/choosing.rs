//! A select whose list the embedding opens (LLP 1271.002 D5).
use super::*;
pub use exact_core_engine::forms::{Choice, Choices};

impl<C: Calls, H: Http, const D: bool, const E: bool, const R: bool, const S: u32>
    Host<C, H, D, E, R, S>
where
    CoreEngine<D, E, R, S>: DataPath,
{
    /// The options of the select `node`, as the page shows them.
    pub fn choices(&self, node: u32) -> Option<Choices> {
        Choices::read(&self.snapshot, node)
    }

    /// The select that a press or a key has just opened.
    pub fn take_opened(&mut self) -> Option<u32> {
        self.opened.take()
    }

    pub fn choose(&mut self, node: u32, choice: &Choice) -> Result<(), String> {
        if self.enabled(node) && !self.inert(node) {
            self.engine.choose(node, choice)?;
        }
        self.settle_from(true)
    }

    /// A focused select takes the keys that change or open it.
    pub(super) fn choice_key(&mut self, key: &str, held: Held) -> Result<bool, String> {
        let focus = self
            .live_focus()
            .filter(|&n| self.kind(n) == Some(Kind::Select));
        let Some(node) = focus.filter(|&n| self.enabled(n) && !self.inert(n)) else {
            return Ok(false);
        };
        let alt = Held {
            alt: true,
            ..Held::default()
        };
        if key == "F4" && held.types() || held == alt && matches!(key, "ArrowDown" | "ArrowUp") {
            self.opened = Some(node);
            return Ok(true);
        }
        if held != Held::default() {
            return Ok(false);
        }
        let Some(all) = self.choices(node) else {
            return Ok(false);
        };
        let at = all.selected.unwrap_or(0);
        let mut open = all.options.iter().enumerate().filter(|(_, c)| c.enabled);
        let next = match key {
            "ArrowDown" => open.find(|(i, _)| *i > at),
            "ArrowUp" => open.rfind(|(i, _)| *i < at),
            "Home" => open.next(),
            "End" => open.next_back(),
            _ => return Ok(false),
        };
        if let Some((_, choice)) = next.filter(|(i, _)| *i != at) {
            self.choose(node, choice)?;
        }
        Ok(true)
    }
}
