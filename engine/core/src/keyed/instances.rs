//! Lexical state of a keyed arm. A render constructs the next set of live
//! frames alongside the scene. Discarding it also discards its local writes.
use crate::{scene_delta::Field, Directory, Ordered, SlotId};
use alloc::{collections::BTreeMap, rc::Rc, string::String, vec::Vec};
use core::cell::{Cell, Ref, RefCell};

pub type LocalWrites<V> = BTreeMap<String, BTreeMap<u32, V>>;

pub struct Context<V>(Option<Rc<Frame<V>>>);
impl<V> Clone for Context<V> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}
/// Retained handlers and window sites can outlive an enclosing render. Share
/// unchanged slots with them. A render that writes a slot gets a fresh cell,
/// so dropping the candidate leaves the committed value intact.
struct Local<V> {
    value: RefCell<V>,
    rendered: Cell<bool>,
}

impl<V> Local<V> {
    fn new(value: V) -> Rc<Self> {
        Rc::new(Self {
            value: RefCell::new(value),
            rendered: Cell::new(false),
        })
    }
}

type Locals<V> = Option<Rc<[(u32, Rc<Local<V>>)]>>;

fn local_slot<V>(locals: &Locals<V>, id: u32) -> Option<&Local<V>> {
    let entries = locals.as_deref()?;
    entries
        .binary_search_by_key(&id, |(k, _)| *k)
        .ok()
        .map(|i| &*entries[i].1)
}

struct Frame<V> {
    region: Option<u32>,
    outer: Context<V>,
    address: Option<Rc<str>>,
    value: Option<V>,
    index: Option<usize>,
    locals: Locals<V>,
    /// Optional mounted `component_uses` id and captured value-prop arguments for framed
    /// component action/handler dispatch (`LLP 1243.002` D1/D2).
    component_use: Option<(u32, u32, Rc<[V]>)>,
}
impl<V> Default for Frame<V> {
    fn default() -> Self {
        Self {
            region: None,
            outer: Context::default(),
            address: None,
            value: None,
            index: None,
            locals: None,
            component_use: None,
        }
    }
}
impl<V> Default for Context<V> {
    fn default() -> Self {
        Self(None)
    }
}
impl<V> Context<V> {
    /// Number of frames between this occurrence and the requested lexical owner.
    pub fn cut(&self, region: Option<u32>) -> Option<u16> {
        let mut frame = self.0.as_deref();
        let mut depth = 0u16;
        while let Some(f) = frame {
            if region.is_some() && region == f.region {
                return Some(depth);
            }
            depth = depth.checked_add(1)?;
            frame = f.outer.0.as_deref();
        }
        region.is_none().then_some(depth)
    }
    fn find_slot(&self, id: u32) -> Option<(&str, &Local<V>)> {
        let mut frame = self.0.as_deref();
        while let Some(f) = frame {
            if let Some(v) = local_slot(&f.locals, id) {
                return Some((f.address.as_deref().expect("a frame with locals"), v));
            }
            frame = f.outer.0.as_deref();
        }
        None
    }
    pub fn owner_slot(&self, id: u32) -> Option<(&str, Ref<'_, V>)> {
        self.find_slot(id)
            .map(|(address, local)| (address, local.value.borrow()))
    }

    /// Render reads include conditional arms, component arguments and list
    /// rows. A speculative read can conservatively require another render.
    pub fn render_slot(&self, id: u32) -> Option<Ref<'_, V>> {
        let (_, local) = self.find_slot(id)?;
        local.rendered.set(true);
        Some(local.value.borrow())
    }

    pub fn stage(
        &self,
        changes: &mut LocalWrites<V>,
        slot: u32,
        value: V,
        equal: impl FnOnce(&V, &V) -> bool,
    ) -> Result<(), crate::CoreFault> {
        let (address, old) = self.owner_slot(slot).ok_or(crate::CoreFault::StaleScope)?;
        if !equal(&old, &value) {
            if let Some(slots) = changes.get_mut(address) {
                slots.insert(slot, value);
            } else {
                changes.insert(address.into(), BTreeMap::from([(slot, value)]));
            }
        }
        Ok(())
    }
    fn frame(&self, depth: u16) -> Option<&Frame<V>> {
        let mut frame = self.0.as_deref()?;
        for _ in 0..depth {
            frame = frame.outer.0.as_deref()?;
        }
        Some(frame)
    }
    pub fn item(&self, depth: u16) -> Option<(&V, usize)> {
        let frame = self.frame(depth)?;
        Some((frame.value.as_ref()?, frame.index?))
    }
    pub fn bound(&self, depth: u16) -> Option<&V> {
        let frame = self.frame(depth)?;
        frame.value.as_ref().filter(|_| frame.index.is_none())
    }
    fn component_frames(&self) -> impl Iterator<Item = (u32, u32, &[V], &Self)> {
        core::iter::successors(self.0.as_deref(), |f| f.outer.0.as_deref()).filter_map(|f| {
            let (id, start, args) = f.component_use.as_ref()?;
            Some((*id, *start, args.as_ref(), &f.outer))
        })
    }
    /// A window can replay a fill that reads an argument from any enclosing call.
    pub fn same_component_props(&self, other: &Self, same: impl Fn(&V, &V) -> bool) -> bool {
        let mut right = other.component_frames();
        for (id, start, args, _) in self.component_frames() {
            let Some((other_id, other_start, values, _)) = right.next() else {
                return false;
            };
            if (id, start) != (other_id, other_start)
                || args.len() != values.len()
                || !args.iter().zip(values).all(|(a, b)| same(a, b))
            {
                return false;
            }
        }
        right.next().is_none()
    }
    /// Look up the nearest captured value prop (LLP 1243.002 D2).
    pub fn component_prop(&self, derive: u32) -> Option<&V> {
        self.component_frames()
            .find_map(|(_, start, args, _)| args.get(derive.checked_sub(start)? as usize))
    }
    /// The enclosing use and its caller resolve action props (LLP 1243.002 D1).
    pub fn enclosing_component_use(&self) -> Option<(u32, Context<V>)> {
        self.component_frames()
            .next()
            .map(|(id, _, _, outer)| (id, outer.clone()))
    }
}

/// Only frames with locals and sites that take input need an index. Each index is
/// persistent: a clone shares it, and installing a render into a clone copies only the
/// paths that render writes. A turn stages the next instances beside those that stand and
/// commits them by a move, which allocates nothing.
pub struct Instances<V> {
    fields: Directory<Vec<(Field, Option<V>)>>,
    frames: Ordered<Rc<str>, Rc<Frame<V>>>,
    sites: Ordered<Rc<str>, (u32, Context<V>)>,
}
impl<V> Default for Instances<V> {
    fn default() -> Self {
        Self {
            fields: Directory::default(),
            frames: Ordered::default(),
            sites: Ordered::default(),
        }
    }
}
impl<V> Clone for Instances<V> {
    fn clone(&self) -> Self {
        Self {
            fields: self.fields.clone(),
            frames: self.frames.clone(),
            sites: self.sites.clone(),
        }
    }
}
impl<V> Instances<V> {
    /// The fields cached for a row, as its last render evaluated them.
    pub fn fields(&self, id: SlotId) -> &[(Field, Option<V>)] {
        self.fields.get(id.bits()).map_or(&[], |fields| fields)
    }
    pub(super) fn has_fields(&self) -> bool {
        !self.fields.is_empty()
    }
    pub(super) fn set_fields(&mut self, id: SlotId, fields: Vec<(Field, Option<V>)>)
    where
        V: Clone,
    {
        self.fields.put(id.bits(), fields);
    }
    pub fn is_empty(&self) -> bool {
        self.fields.is_empty() && self.frames.is_empty() && self.sites.is_empty()
    }
    /// Whether a site that takes input is bound: its handler runs in the context its
    /// render captured.
    pub fn binds(&self) -> bool {
        !self.sites.is_empty()
    }
    /// The frames and sites held.
    pub fn len(&self) -> usize {
        self.frames.len() + self.sites.len()
    }
    /// The frame and site index nodes these instances hold that `before` does not: what
    /// staging them from a clone of `before` copied or made. A work count for tests.
    pub fn copied_from(&self, before: &Self) -> usize {
        self.frames.copied_from(&before.frames) + self.sites.copied_from(&before.sites)
    }
}
impl<V: Clone> Instances<V> {
    fn locals<E>(
        &self,
        address: String,
        writes: &LocalWrites<V>,
        init: impl FnOnce() -> Result<BTreeMap<u32, V>, E>,
    ) -> Result<(Option<Rc<str>>, Locals<V>), E> {
        let previous = self.frames.get_key_value(address.as_str());
        let changes = writes.get(&address).filter(|c| !c.is_empty());
        let locals = match (previous, changes) {
            (Some((_, frame)), None) => frame.locals.clone(),
            (Some((_, frame)), Some(changes)) => {
                let old = frame.locals.as_deref().unwrap_or(&[]);
                let mut merged = Vec::with_capacity(old.len() + changes.len());
                let (mut oi, mut ci) = (0, changes.iter().peekable());
                while oi < old.len() {
                    let (ok, ov) = &old[oi];
                    match ci.peek() {
                        Some(&(&ck, cv)) if ck <= *ok => {
                            merged.push((ck, Local::new(cv.clone())));
                            ci.next();
                            oi += usize::from(ck == *ok);
                        }
                        _ => {
                            merged.push((*ok, ov.clone()));
                            oi += 1;
                        }
                    }
                }
                merged.extend(ci.map(|(&ck, cv)| (ck, Local::new(cv.clone()))));
                Some(merged.into())
            }
            (None, changes) => {
                let mut initial = init()?;
                if let Some(changes) = changes {
                    initial.extend(changes.iter().map(|(&k, v)| (k, v.clone())));
                }
                (!initial.is_empty()).then(|| {
                    initial
                        .into_iter()
                        .map(|(k, v)| (k, Local::new(v)))
                        .collect()
                })
            }
        };
        // A patch replaces the value at an existing key and retains that key.
        let key = locals.is_some().then(|| match previous {
            Some((key, _)) => key.clone(),
            None => Rc::from(address),
        });
        Ok((key, locals))
    }

    /// A missing owner (including a window's own frame) needs normal settlement.
    pub fn unread(&self, writes: &LocalWrites<V>) -> bool {
        writes.iter().all(|(address, slots)| {
            self.frames.get(address.as_str()).is_some_and(|frame| {
                slots
                    .keys()
                    .all(|&id| local_slot(&frame.locals, id).is_some_and(|v| !v.rendered.get()))
            })
        })
    }

    /// Apply a checked set of unread writes only after the turn has committed.
    pub fn install_unread(&mut self, writes: LocalWrites<V>) {
        for (address, slots) in writes {
            let frame = self.frames.get(address.as_str()).expect("checked owner");
            for (id, value) in slots {
                local_slot(&frame.locals, id)
                    .expect("checked slot")
                    .value
                    .replace(value);
            }
        }
    }

    fn push_frame(&mut self, frame: Frame<V>) -> Context<V> {
        let key = frame.address.clone();
        let frame = Rc::new(frame);
        if let Some(key) = key {
            self.frames.insert(key, frame.clone());
        }
        Context(Some(frame))
    }

    pub fn enter<E>(
        &mut self,
        previous: &Self,
        writes: &LocalWrites<V>,
        outer: &Context<V>,
        address: String,
        item: Option<V>,
        index: usize,
        init: impl FnOnce() -> Result<BTreeMap<u32, V>, E>,
    ) -> Result<Context<V>, E> {
        self.enter_in(previous, writes, outer, address, item, index, None, init)
    }
    #[allow(clippy::too_many_arguments)]
    pub fn enter_in<E>(
        &mut self,
        previous: &Self,
        writes: &LocalWrites<V>,
        outer: &Context<V>,
        address: String,
        value: Option<V>,
        index: impl Into<Option<usize>>,
        region: Option<u32>,
        init: impl FnOnce() -> Result<BTreeMap<u32, V>, E>,
    ) -> Result<Context<V>, E> {
        let (address, locals) = previous.locals(address, writes, init)?;
        Ok(self.push_frame(Frame {
            region,
            outer: outer.clone(),
            address,
            value,
            index: index.into(),
            locals,
            ..Frame::default()
        }))
    }
    /// Enter a mounted `component_uses` frame: persists local slots (if any) under `address`,
    /// records `(use_id, props_start, prop_values)` for event/action dispatch, and chains `outer`
    /// as the caller's context (`LLP 1243.002` D2).
    #[allow(clippy::too_many_arguments)]
    pub fn enter_component<E>(
        &mut self,
        previous: &Self,
        writes: &LocalWrites<V>,
        outer: &Context<V>,
        address: String,
        region: u32,
        use_id: u32,
        props_start: u32,
        prop_values: Rc<[V]>,
        init: impl FnOnce() -> Result<BTreeMap<u32, V>, E>,
    ) -> Result<Context<V>, E> {
        let (address, locals) = previous.locals(address, writes, init)?;
        Ok(self.push_frame(Frame {
            region: Some(region),
            outer: outer.clone(),
            address,
            locals,
            component_use: Some((use_id, props_start, prop_values)),
            ..Frame::default()
        }))
    }
    /// Each mounted component use with a frame of its own, by address: its use id and the
    /// context its def's code runs in, reading its own locals as `writes` leave them
    /// (`LLP 1243.002` D1).
    pub fn component_uses<'a>(
        &'a self,
        writes: &'a LocalWrites<V>,
    ) -> impl Iterator<Item = (&'a str, u32, Context<V>)> + 'a {
        self.frames.iter().filter_map(move |(address, frame)| {
            let (id, _, _) = frame.component_use.as_ref()?;
            let frame = if writes.get(&**address).is_some_and(|w| !w.is_empty()) {
                let init = || Ok::<_, ()>(BTreeMap::new());
                let (_, locals) = self.locals(String::from(&**address), writes, init).ok()?;
                Rc::new(Frame {
                    region: frame.region,
                    outer: frame.outer.clone(),
                    address: frame.address.clone(),
                    value: frame.value.clone(),
                    index: frame.index,
                    locals,
                    component_use: frame.component_use.clone(),
                })
            } else {
                frame.clone()
            };
            Some((&**address, *id, Context(Some(frame))))
        })
    }
    /// Enumerate the mounted frames that own a slot, with their enclosing row.
    pub fn row_owners(&self, slot: u32) -> impl Iterator<Item = (&V, Context<V>)> {
        self.frames.iter().filter_map(move |(_, frame)| {
            local_slot(&frame.locals, slot)?;
            Some((frame.outer.item(0)?.0, Context(Some(frame.clone()))))
        })
    }

    pub fn bind(&mut self, key: String, site: u32, context: &Context<V>) {
        self.sites.insert(Rc::from(key), (site, context.clone()));
    }
    pub fn site(&self, key: &str) -> Option<&(u32, Context<V>)> {
        self.sites.get(key)
    }
    /// Install a render of some occurrences: every frame and site at or under each of
    /// `replaced`'s prefixes and every field of `dropped` go, but for those the render
    /// holds, then `render`'s come in. Its work is O(k log n) for the k entries it removes
    /// or writes among n.
    pub fn patch(&mut self, replaced: &[String], dropped: &[SlotId], render: Self) {
        for prefix in replaced {
            drop_under(&mut self.frames, prefix, &render.frames, false);
            drop_under(&mut self.sites, prefix, &render.sites, false);
        }
        for id in dropped {
            if render.fields.get(id.bits()).is_none() {
                self.fields.remove(id.bits());
            }
        }
        fn overlay<T: Clone>(target: &mut Ordered<Rc<str>, T>, incoming: Ordered<Rc<str>, T>) {
            if target.is_empty() {
                *target = incoming;
            } else {
                incoming.for_each(|key, value| {
                    target.insert(key.clone(), value.clone());
                });
            }
        }
        self.fields.overlay(render.fields);
        overlay(&mut self.frames, render.frames);
        overlay(&mut self.sites, render.sites);
    }
    /// A static site owns both its direct node path and every keyed arm
    /// at that position. A colon can also occur *inside* a key, so this
    /// broader match is valid only along a path of decimal positions.
    pub(super) fn staged_sites(
        &self,
        replaced: &[String],
        dropped: &[SlotId],
        render: Self,
    ) -> Self {
        let mut next = self.clone();
        for prefix in replaced {
            drop_under(&mut next.frames, prefix, &render.frames, true);
            drop_under(&mut next.sites, prefix, &render.sites, true);
        }
        next.patch(&[], dropped, render);
        next
    }
    /// These instances with every index node copied, sharing none: what staging a turn
    /// costs an index that is not persistent. A seed for work checks.
    #[doc(hidden)]
    pub fn copied(&self) -> Self {
        let mut copy = Self::default();
        for (id, fields) in self.fields.iter() {
            copy.fields.put(id, fields.clone());
        }
        self.frames
            .for_each(|k, f| _ = copy.frames.insert(k.clone(), f.clone()));
        self.sites
            .for_each(|k, s| _ = copy.sites.insert(k.clone(), s.clone()));
        copy
    }
    /// These instances with `render` installed over them as [`Instances::patch`] installs
    /// it, built beside these, which stand: installing the result is a move.
    pub fn staged(&self, replaced: &[String], dropped: &[SlotId], render: Self) -> Self {
        let mut next = self.clone();
        next.patch(replaced, dropped, render);
        next
    }
}

/// Remove `prefix` and every key that continues it with a path separator, but for the
/// keys `stays` holds.
fn drop_under<T: Clone>(
    map: &mut Ordered<Rc<str>, T>,
    prefix: &str,
    stays: &Ordered<Rc<str>, T>,
    root: bool,
) {
    if map.is_empty() {
        return;
    }
    let mut inline: [Option<Rc<str>>; 4] = [None, None, None, None];
    let mut inline_len = 0usize;
    let mut overflow = Vec::new();
    map.for_each_from(prefix, |k, _| {
        if !k.starts_with(prefix) {
            return core::ops::ControlFlow::Break(());
        }
        let sep = k.len() == prefix.len()
            || k.as_bytes()[prefix.len()] == b'/'
            || (root && k.as_bytes()[prefix.len()] == b':');
        if sep && !stays.contains_key(&**k) {
            if inline_len < inline.len() {
                inline[inline_len] = Some(k.clone());
                inline_len += 1;
            } else {
                overflow.push(k.clone());
            }
        }
        core::ops::ControlFlow::Continue(())
    });
    for k in inline.into_iter().flatten().chain(overflow) {
        map.remove(&*k);
    }
}

impl<V: Clone> Instances<V> {
    /// A tab panel whose contents were made at `address`, its node's site. It is held as a
    /// frame without locals, so it lasts while a render keeps the panel and goes with it.
    pub fn make(&mut self, address: String) {
        self.frames
            .insert(Rc::from(address), Rc::new(Frame::default()));
    }
    /// Whether the contents of the tab panel at `address` were made.
    pub fn made(&self, address: &str) -> bool {
        self.frames.contains_key(address)
    }
}

#[cfg(test)]
#[path = "instances_tests.rs"]
mod tests;
