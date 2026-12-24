use super::{encode_chrome_spec, fact, insert, side, ChromeItem, Navigation, Sides};

const TOOL: u32 = 1 << 6;
const SPACE: u32 = 1 << 7;

impl Navigation {
    pub(super) fn find_back_control(&self, route: u32, back_name: &str, sides: &Sides) -> u32 {
        if !self.names.contains_key(back_name) {
            return 0;
        }
        let mut stack = vec![route];
        while let Some(cur) = stack.pop() {
            let Some(node) = self.nodes.get(&cur) else {
                continue;
            };
            if cur != route
                && (self.routes.contains_key(&cur) || node.props.facts & fact::HIDDEN != 0)
            {
                continue;
            }
            if node.props.name.as_deref() == Some(back_name)
                && (node.props.facts & fact::PRESS != 0
                    || (cfg!(exact_invokers)
                        && self.modal_back
                        && super::modal_target(&sides.invocations, cur).is_some()))
            {
                return cur;
            }
            stack.extend(node.children.iter().rev().copied());
        }
        0
    }

    pub(super) fn publish_toolbar(&self, sides: &mut Sides, route: u32) {
        let Some(&bar) = self.nodes[&route].children.last() else {
            return;
        };
        let row = &self.nodes[&bar];
        if !row.props.bottom_toolbar || row.props.facts & (fact::HIDDEN | fact::AUTHORED) != 0 {
            return;
        }
        // Cover the row only when UIKit can represent every visible child.
        let mut items = Vec::new();
        for (ordinal, &id) in row.children.iter().enumerate() {
            if self.nodes[&id].props.facts & fact::HIDDEN != 0 {
                continue;
            }
            let Some(item) = self.bar_item(sides, id, route, bar, ordinal, TOOL) else {
                return;
            };
            items.push(item);
        }
        if items.iter().any(|(item, _)| item.flags & SPACE == 0) {
            side(sides, exact_scene::Covered::new(bar, 1));
            for (item, spec) in items {
                insert(sides, item, spec);
            }
        }
    }

    pub(super) fn bar_item(
        &self,
        sides: &Sides,
        id: u32,
        route: u32,
        bar: u32,
        ordinal: usize,
        flags: u32,
    ) -> Option<(ChromeItem, String)> {
        let node = self.nodes.get(&id)?;
        let facts = node.props.facts;
        let item = |bits| ChromeItem::new(id, route, bar, ordinal as u32, flags | bits, 0);
        let action = facts & (fact::PRESS | fact::OPENS | fact::DISABLED | fact::LINK) != 0;
        let readout = flags != TOOL
            && node.props.readout_kind
            && node.children.is_empty()
            && facts & fact::STATUS != 0
            && !action;
        if !action && !readout {
            return (flags == TOOL && facts == fact::BOX && node.children.is_empty())
                .then(|| (item(SPACE), String::new()));
        }
        let (title, symbol, label) = self.chrome_item_spec(id, sides);
        if !readout && title.is_empty() && symbol.is_empty() && label.is_empty() {
            return None;
        }
        let disabled = node.props.disabled
            || (!readout
                && facts & (fact::PRESS | fact::OPENS) == 0
                && !sides.hrefs.contains_key(&u64::from(id)));
        Some((
            item((u32::from(disabled) << 1) | (u32::from(readout) << 5)),
            encode_chrome_spec(&title, &symbol, &label),
        ))
    }
}
