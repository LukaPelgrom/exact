use super::require;
use crate::*;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::Arc;

#[derive(Default)]
pub(super) struct FastHasher(u64);
impl Hasher for FastHasher {
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u32(u32::from(b));
        }
    }
    #[inline]
    fn write_u32(&mut self, v: u32) {
        self.0 = (self.0.rotate_left(32) ^ u64::from(v)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
    #[inline]
    fn finish(&self) -> u64 {
        self.0 ^ (self.0 >> 32)
    }
}
type FastMap<K, V> = HashMap<K, V, BuildHasherDefault<FastHasher>>;
type FastSet<K> = HashSet<K, BuildHasherDefault<FastHasher>>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct RetiredTable {
    dense: [Vec<u64>; Kind::ComputePipeline as usize + 1],
    sparse: FastSet<(u32, u32)>,
}
impl RetiredTable {
    #[inline]
    fn contains(&self, &(k, i): &(u32, u32)) -> bool {
        if u16::try_from(i).is_ok()
            && let Some(words) = self.dense.get(k as usize)
        {
            words
                .get(i as usize >> 6)
                .is_some_and(|w| w & (1 << (i & 63)) != 0)
        } else {
            self.sparse.contains(&(k, i))
        }
    }
    fn insert(&mut self, (k, i): (u32, u32)) {
        if u16::try_from(i).is_ok()
            && let Some(words) = self.dense.get_mut(k as usize)
        {
            let w = i as usize >> 6;
            if w >= words.len() {
                words.resize(w + 1, 0);
            }
            words[w] |= 1 << (i & 63);
        } else {
            self.sparse.insert((k, i));
        }
    }
    #[cfg(all(test, debug_assertions))]
    pub(crate) fn len(&self) -> usize {
        self.sparse.len()
            + self
                .dense
                .iter()
                .flatten()
                .map(|w| w.count_ones() as usize)
                .sum::<usize>()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct IndexedLayout {
    pub kinds: BTreeMap<u32, BindingKind>,
    pub declared: Box<[BindingLayout]>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Live {
    Buffer(BufferDesc),
    Texture(TextureDesc, u32),
    View(Handle<Texture>, u32, u32, bool),
    Sampler,
    Shader,
    Layout(Box<IndexedLayout>),
    Group(Handle<BindGroupLayout>, Box<[Binding]>),
    PipelineLayout(Box<[Handle<BindGroupLayout>]>),
    Pipeline(Arc<PipelineDesc>),
    ComputePipeline(Arc<ComputePipelineDesc>),
}
/// Retained metadata, owned by a device generation. Ended generations have no live handles.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResourceTable {
    pub generation: u32,
    pub capabilities: Capabilities,
    pub(super) adapter: Option<AdapterIdentity>,
    pub(super) surfaces: BTreeSet<SurfaceId>,
    pub(super) live: FastMap<(u32, u32), Live>,
    pub(super) retired: RetiredTable,
}
impl ResourceTable {
    pub fn new(generation: u32, capabilities: Capabilities) -> Self {
        Self {
            generation,
            capabilities,
            adapter: None,
            surfaces: BTreeSet::new(),
            live: FastMap::default(),
            retired: RetiredTable::default(),
        }
    }
    /// Discards live and retired handles without detaching surfaces.
    pub fn reset(&mut self, generation: u32) {
        self.generation = generation;
        self.live = FastMap::default();
        self.retired = RetiredTable::default();
    }
    /// Supplies the producer adapter identity required by completed-image presentation.
    pub fn with_adapter(mut self, adapter: AdapterIdentity) -> Self {
        self.adapter = Some(adapter);
        self
    }
    /// Records a host attachment; the host drives this from Lifecycle actions.
    pub fn attach(&mut self, surface: SurfaceId) {
        self.surfaces.insert(surface);
    }
    /// Removes a host attachment; subsequent presentation names the missing surface.
    pub fn detach(&mut self, surface: SurfaceId) {
        self.surfaces.remove(&surface);
    }
    /// Commits only the validated frame's changes. Apply before validating the next frame.
    pub fn commit(&mut self, changes: ResourceChanges) {
        assert_eq!(
            self.generation, changes.generation,
            "commit in the validated generation"
        );
        self.live
            .reserve(changes.entries.values().filter(|v| v.is_some()).count());
        for (key, value) in changes.entries {
            if let Some(value) = value {
                self.live.insert(key, value);
            } else {
                self.live.remove(&key);
                self.retired.insert(key);
            }
        }
        if self.live.capacity() > 64 && self.live.len() * 4 < self.live.capacity() {
            self.live.shrink_to(self.live.len().max(32));
        }
    }
}
/// A frame's metadata changes; dropping it commits nothing. Retained entries are borrowed.
#[derive(Debug)]
pub struct ResourceChanges {
    pub(super) generation: u32,
    pub(super) entries: BTreeMap<(u32, u32), Option<Live>>,
    #[cfg(debug_assertions)]
    pub(super) visited: std::cell::Cell<u64>,
    #[cfg(debug_assertions)]
    pub(super) kept: std::cell::Cell<u64>,
}
impl ResourceChanges {
    /// Development-only count of the metadata entries the frame's checks read or copied,
    /// excluding tree key comparisons. A draw or a bind that a run answers counts the
    /// entries its answer read.
    #[cfg(debug_assertions)]
    pub fn entries_visited(&self) -> u64 {
        self.visited.get()
    }
    /// Development-only: of those, the entries a run's answer stood for, read once.
    #[cfg(debug_assertions)]
    pub fn entries_kept(&self) -> u64 {
        self.kept.get()
    }
}
/// The same commit and, in development, the same count of entries visited.
impl PartialEq for ResourceChanges {
    fn eq(&self, other: &Self) -> bool {
        #[cfg(debug_assertions)]
        if self.visited != other.visited {
            return false;
        }
        self.generation == other.generation && self.entries == other.entries
    }
}
pub(crate) struct TableView<'a> {
    pub(super) base: &'a ResourceTable,
    pub(super) changes: ResourceChanges,
    #[cfg(test)]
    pub(super) skip_bounds: bool,
}
impl std::ops::Deref for TableView<'_> {
    type Target = ResourceTable;
    fn deref(&self) -> &ResourceTable {
        self.base
    }
}
impl TableView<'_> {
    /// A layer's bound; the seeded validator skips it as it skips buffer bounds.
    pub(super) fn layer(&self, yes: bool, reason: &str) -> Result<(), String> {
        #[cfg(test)]
        if self.skip_bounds {
            return Ok(());
        }
        require(yes, reason)
    }
    fn visit(&self) {
        #[cfg(debug_assertions)]
        self.changes.visited.set(self.changes.visited.get() + 1);
    }
    /// The entries visited so far, where they are counted.
    pub(super) fn visited(&self) -> u64 {
        #[cfg(debug_assertions)]
        return self.changes.visited.get();
        #[cfg(not(debug_assertions))]
        0
    }
    /// Counts the entries a run's answer read, which nothing reads again.
    pub(super) fn keep(&self, _entries: u64) {
        #[cfg(debug_assertions)]
        {
            self.changes
                .visited
                .set(self.changes.visited.get() + _entries);
            self.changes.kept.set(self.changes.kept.get() + _entries);
        }
    }
    #[inline]
    pub(crate) fn get<K>(&self, kind: Kind, h: &Handle<K>) -> Result<&Live, String> {
        if h.generation != self.generation {
            return Err(format!(
                "stale generation {} for {kind:?}; fix: rebuild in generation {}",
                h.generation, self.generation
            ));
        }
        self.visit();
        let key = (kind as u32, h.index);
        self.changes
            .entries
            .get(&key)
            .map_or_else(|| self.base.live.get(&key), Option::as_ref)
            .ok_or_else(|| {
                format!(
                    "unknown {kind:?} handle {}; fix: create it before use",
                    h.index
                )
            })
    }
    pub(crate) fn add<K>(&mut self, kind: Kind, h: &Handle<K>, value: Live) -> Result<(), String> {
        if h.generation != self.generation {
            return Err(format!(
                "stale generation {}; fix: rebuild in generation {}",
                h.generation, self.generation
            ));
        }
        let key = (kind as u32, h.index);
        self.visit();
        if self.changes.entries.contains_key(&key)
            || self.live.contains_key(&key)
            || self.retired.contains(&key)
        {
            return Err("duplicate or retired handle; fix: allocate a fresh index".into());
        }
        self.changes.entries.insert(key, Some(value));
        Ok(())
    }
    pub(crate) fn binding_layout(
        &self,
        h: &Handle<BindGroupLayout>,
    ) -> Result<&IndexedLayout, String> {
        let Live::Layout(layout) = self.get(Kind::BindGroupLayout, h)? else {
            unreachable!()
        };
        Ok(layout)
    }
    pub(crate) fn texture(&self, h: &Handle<Texture>) -> Result<&TextureDesc, String> {
        self.texture_levels(h).map(|(d, _)| d)
    }
    pub(crate) fn texture_levels(
        &self,
        h: &Handle<Texture>,
    ) -> Result<(&TextureDesc, u32), String> {
        let Live::Texture(d, levels) = self.get(Kind::Texture, h)? else {
            unreachable!()
        };
        Ok((d, *levels))
    }
    pub(crate) fn view(&self, h: &Handle<TextureView>) -> Result<Handle<Texture>, String> {
        self.view_info(h).map(|(t, ..)| t)
    }
    pub(crate) fn view_mip(
        &self,
        h: &Handle<TextureView>,
    ) -> Result<(Handle<Texture>, u32, u32), String> {
        self.view_info(h).map(|(t, b, c, ..)| (t, b, c))
    }
    pub(crate) fn view_info(
        &self,
        h: &Handle<TextureView>,
    ) -> Result<(Handle<Texture>, u32, u32, bool, &TextureDesc), String> {
        let Live::View(texture, base, count, explicit) = self.get(Kind::TextureView, h)? else {
            unreachable!()
        };
        Ok((*texture, *base, *count, *explicit, self.texture(texture)?))
    }
    pub(crate) fn buffer(
        &self,
        h: &Handle<Buffer>,
        usage: BufferUsage,
        offset: u64,
        size: u64,
    ) -> Result<(), String> {
        #[cfg(test)]
        if self.skip_bounds {
            return Ok(());
        }
        let Live::Buffer(d) = self.get(Kind::Buffer, h)? else {
            unreachable!()
        };
        if d.usage.contains(usage) && offset.checked_add(size).is_some_and(|end| end <= d.size) {
            return Ok(());
        }
        Err(format!(
            "buffer usage or bounds for handle {} in generation {}: requested usage {:#x}, declared usage {:#x}, \
             offset {offset}, length {size}, capacity {}; fix: declare usage and keep the range inside the buffer",
            h.index, h.generation, usage.0, d.usage.0, d.size
        ))
    }
}
