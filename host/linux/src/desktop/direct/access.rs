//! Publish the visible controls only while an assistive client needs the tree.
use super::*;
use accesskit::{
    Action as Request, ActionRequest, Node, NodeId, Role, TreeId, TreeInfo, TreeUpdate,
};
use accesskit_unix::Adapter;
use std::sync::mpsc::Receiver;

const ROOT: NodeId = NodeId(1);
#[derive(Clone)]
struct Notify(Sender<Option<ActionRequest>>, Waker);
impl accesskit::ActivationHandler for Notify {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        let _ = self.0.send(None);
        self.1.wake_by_ref();
        None
    }
}
impl accesskit::ActionHandler for Notify {
    fn do_action(&mut self, r: ActionRequest) {
        let _ = self.0.send(Some(r));
        self.1.wake_by_ref();
    }
}
impl accesskit::DeactivationHandler for Notify {
    fn deactivate_accessibility(&mut self) {}
}

pub(super) struct Bridge {
    adapter: Adapter,
    requests: Receiver<Option<ActionRequest>>,
    seen: HashMap<Hit, NodeId>,
    next: u64,
    name: String,
}
impl Bridge {
    pub fn new(name: &str, waker: Waker) -> Self {
        let (send, requests) = mpsc::channel();
        let n = Notify(send, waker);
        let mut adapter = Adapter::new(n.clone(), n.clone(), n);
        adapter.update_window_focus_state(true);
        Self {
            adapter,
            requests,
            seen: HashMap::new(),
            next: ROOT.0 + 1,
            name: name.to_string(),
        }
    }
    pub fn changed(&mut self, owner: Target, focus: Option<Hit>, next: Option<Hit>) {
        let retained = focus.and_then(|hit| self.seen.get(&hit).copied());
        self.seen
            .retain(|h, _| !matches!(h,Hit::Row(t,_) if *t==owner));
        if let (Some(id), Some(to)) = (retained, next) {
            self.seen.insert(to, id);
        }
    }
    pub fn publish(&mut self, model: &Model) {
        let Self {
            adapter,
            seen,
            next,
            name,
            ..
        } = self;
        adapter.update_if_active(|| {
            let mut root = Node::new(Role::Window);
            root.set_label(name.clone());
            let (w, h) = model.viewport;
            root.set_bounds(accesskit::Rect::new(0., 0., w.into(), h.into()));
            let mut nodes = Vec::new();
            let mut current = HashMap::new();
            let mut focus = ROOT;
            let mut add = |hit: Hit, mut node: Node, r: Rect| {
                let id = *seen.entry(hit).or_insert_with(|| {
                    let id = NodeId(*next);
                    *next += 1;
                    id
                });
                node.set_bounds(accesskit::Rect::new(
                    r.x.into(),
                    r.y.into(),
                    (r.x + r.w).into(),
                    (r.y + r.h).into(),
                ));
                if Some(hit) == model.focused {
                    focus = id;
                }
                root.push_child(id);
                current.insert(hit, id);
                nodes.push((id, node));
            };
            for p in &model.placed {
                if p.clip.w <= 0 || p.clip.h <= 0 {
                    continue;
                }
                let c = &model.frame.controls[p.index];
                if let Some(data) = c.port.as_ref().and_then(|p| p.program.as_ref()) {
                    let h = data.height;
                    let top = model.top(c.target);
                    let start = (top / h) as usize;
                    let end = (((top + p.rect.h + h - 1) / h) as usize).min(data.rows.len());
                    for i in start..end {
                        let mut node = Node::new(Role::Button);
                        node.set_label(data.rows[i].name().to_owned());
                        node.add_action(Request::Focus);
                        node.add_action(Request::Click);
                        node.set_position_in_set(i + 1);
                        node.set_size_of_set(data.rows.len());
                        let r = Rect::new(p.rect.x, p.rect.y + i as i32 * h - top, p.rect.w, h);
                        add(Hit::Row(c.target, i), node, r.intersect(p.clip));
                    }
                    continue;
                }
                let mut node = match c.kind {
                    Kind::Field => {
                        let mut field = Node::new(Role::TextInput);
                        field.set_value(c.title.clone());
                        field.add_action(Request::Focus);
                        field
                    }
                    Kind::Button | Kind::Pressable => {
                        let mut button = Node::new(Role::Button);
                        button.add_action(Request::Focus);
                        button.add_action(Request::Click);
                        button
                    }
                    Kind::Text => Node::new(Role::Label),
                    _ => continue,
                };
                if !c.enabled {
                    node.set_disabled();
                }
                node.set_label(if c.name.is_empty() { &c.title } else { &c.name }.as_str());
                add(Hit::Control(c.target), node, p.clip);
            }
            *seen = current;
            nodes.insert(0, (ROOT, root));
            TreeUpdate {
                nodes,
                tree: Some(TreeInfo::new(ROOT)),
                tree_id: TreeId::ROOT,
                focus,
            }
        });
    }
}
impl Model {
    pub fn accessibility(&mut self) {
        while let Some(request) = self
            .bridge
            .as_ref()
            .and_then(|b| b.requests.try_recv().ok())
        {
            let Some(r) = request else {
                if self.frame.size != (0, 0) {
                    self.dirty = true;
                }
                continue;
            };
            if r.target_tree != TreeId::ROOT {
                continue;
            }
            let Some(hit) = self.bridge.as_ref().and_then(|b| {
                b.seen
                    .iter()
                    .find(|(_, id)| **id == r.target_node)
                    .map(|(h, _)| *h)
            }) else {
                continue;
            };
            if let Hit::Control(t) = hit {
                if !self.frame.controls.iter().any(|c| {
                    c.target == t
                        && c.enabled
                        && !c.hidden
                        && matches!(c.kind, Kind::Field | Kind::Pressable | Kind::Button)
                }) {
                    continue;
                }
            }
            match r.action {
                Request::Focus => {
                    self.keyboard_focus = true;
                    self.focus(Some(hit));
                }
                Request::Click => {
                    self.focus(Some(hit));
                    if self.editor.is_none() {
                        self.activate(hit);
                    }
                }
                _ => {}
            }
        }
    }
}
