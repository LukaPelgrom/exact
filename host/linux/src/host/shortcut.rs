//! Resolve a flat shortcut menu in the opener's current visit (LLP 1197 D1).
use super::*;
use exact_core_engine::terminal_menus::Occurrence;

#[derive(Clone, PartialEq)]
pub(super) struct Owner {
    opener: Occurrence,
    root: Occurrence,
    name: String,
}

#[derive(PartialEq)]
pub struct Shortcut {
    owner: Owner,
    revision: u64,
    nodes: Vec<u32>,
    /// Labels and availability in presentation order.
    pub actions: Vec<(String, bool)>,
}

impl Shortcut {
    /// Anchor a keyboard request to the same presented control.
    pub fn opener(&self) -> u32 {
        self.owner.opener.node
    }
}

impl<
        C: Calls,
        H: Http,
        const DATA: bool,
        const EDITS: bool,
        const ROUTES: bool,
        const SELECT: u32,
    > Host<C, H, DATA, EDITS, ROUTES, SELECT>
where
    CoreEngine<DATA, EDITS, ROUTES, SELECT>: DataPath,
{
    pub(super) fn shortcut_owner(&self, node: u32) -> Option<Owner> {
        if !self.enabled(node) || self.inert(node) {
            return None;
        }
        let scene = &self.snapshot;
        let opener = self.companion.mounted(scene, node)?;
        let name = self.companion.nodes.get(&node)?.context_popover.as_ref()?;
        let root = self
            .companion
            .resolve_id(scene, opener, name, |id| self.navigation.covered(scene, id))?;
        let menu = self.companion.nodes.get(&root.node)?;
        (menu.auto_menu && self.companion.menu_root(root.node)).then(|| Owner {
            opener,
            root,
            name: name.clone(),
        })
    }

    pub(super) fn read_shortcut(&self, owner: Owner) -> Option<Shortcut> {
        if self.shortcut_owner(owner.opener.node)? != owner {
            return None;
        }
        let scene = &self.snapshot;
        let nodes = &scene.item(owner.root.node)?.children;
        if !(1..=32).contains(&nodes.len()) {
            return None;
        }
        let mut actions = Vec::new();
        for &node in nodes {
            let meta = self.companion.nodes.get(&node)?;
            let target = meta.popover.as_ref()?;
            let label = scene.name(node)?;
            if scene.item(node)?.node.kind != Kind::Button as u32
                || !meta.has_press
                || !target.hide
                || target.target.as_ref() != Some(&owner.name)
                || meta.dialog_command.is_some()
                || label.trim().is_empty()
                || label.len() > 256
                || label.chars().any(char::is_control)
            {
                return None;
            }
            actions.push((label, self.enabled(node) && !scene.authored_inert(node)));
        }
        Some(Shortcut {
            owner,
            revision: scene.header.revision,
            nodes: nodes.clone(),
            actions,
        })
    }

    pub fn shortcut(&self) -> Option<Arc<Shortcut>> {
        self.shortcut
            .as_ref()
            .filter(|m| m.revision == self.snapshot.header.revision)
            .cloned()
    }

    /// The presenter returns the exact menu it displayed. A refresh, a second
    /// request or a response from a different window invalidates the choice.
    pub fn invoke_shortcut(&mut self, menu: &Arc<Shortcut>, index: usize) -> Result<(), String> {
        if !self.shortcut.as_ref().is_some_and(|m| Arc::ptr_eq(m, menu)) {
            return Ok(());
        }
        self.shortcut = None;
        if !menu.actions.get(index).is_some_and(|(_, enabled)| *enabled)
            || self.read_shortcut(menu.owner.clone()).as_ref() != Some(menu)
        {
            return Ok(());
        }
        self.engine.post(Event::Press {
            node: menu.nodes[index],
        });
        self.settle_from(true)
    }
}
