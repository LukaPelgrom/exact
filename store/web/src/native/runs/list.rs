//! The run-file list past the root slot (LLP 1172.026.004.002.000 §2.6). A store whose
//! run files outgrow the slot keeps the entries of sealed files in a tree of immutable
//! 4 KiB list pages appended to its run files, as table pages are: leaves list entries in
//! number order, each page above them lists its children's first numbers and references,
//! and the slot names the root and the count of entries beneath it. A rewrite writes the
//! pages whose entries changed and their ancestors, and keeps every other page at its
//! address.
//!
//! A page is its level with bit 6 set (a table page's level is at most 32), a zero byte,
//! its count of entries, the store's identity, its entries, zeros, and a checksum of
//! everything before it in its last four bytes. A leaf entry is a slot's: number,
//! identity, published end and referenced bytes, 28 bytes. An inner entry is the child's
//! first number, then its file, offset and checksum, 20 bytes. A reference carries the
//! page's checksum and the page the store's identity, so a page of another store, an older
//! page of this one and a torn page are each refused.
//!
//! A file's referenced bytes count its parts and table pages; the bytes of list pages in
//! it are counted from the tree, which both decoders read whole. A list page dying so
//! changes no entry, and a page lies only in a file a stream appends to, whose entry the
//! slot holds, so no rewrite reaches past the entries a publication changed.
use super::super::parts::table::{seal_page, Ref};
use super::RunFile;
use crate::format::{checksum, damage};
use exact_store_api::Refusal;
use std::io::Write;

pub const PAGE: usize = 4096;
const HEAD: usize = 20;
const LEAF_ENTRY: usize = 28;
const INNER_ENTRY: usize = 20;
/// Entries a leaf holds, and children an inner page holds.
pub const LEAF: usize = (PAGE - HEAD - 4) / LEAF_ENTRY;
const INNER: usize = (PAGE - HEAD - 4) / INNER_ENTRY;
const LEVEL: u8 = 0x40;

/// An entry of a page: a run file in a leaf, a child above.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    File(RunFile),
    Child { first: u32, at: Ref },
}

impl Item {
    fn key(&self) -> u32 {
        match self {
            Self::File(f) => f.number,
            Self::Child { first, .. } => *first,
        }
    }
}

/// A list page where it lies, and its entries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    pub at: Ref,
    pub items: Vec<Item>,
}

impl Page {
    fn first(&self) -> u32 {
        self.items[0].key()
    }
}

/// The list's overflow: the root the slot names and the entries beneath it, and, once read,
/// every page by level, leaves first, each level in number order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tree {
    pub root: Option<Ref>,
    pub count: u32,
    pub levels: Vec<Vec<Page>>,
}

impl Tree {
    /// The run files the leaves list, in number order.
    pub fn files(&self) -> impl Iterator<Item = RunFile> + '_ {
        let leaves = self.levels.first().into_iter().flatten();
        leaves.flat_map(|p| p.items.iter()).filter_map(|i| match i {
            Item::File(f) => Some(*f),
            Item::Child { .. } => None,
        })
    }

    /// Whether a leaf lists run file `number`.
    pub fn holds(&self, number: u32) -> bool {
        let Some(leaves) = self.levels.first() else {
            return false;
        };
        let at = leaves.partition_point(|p| p.first() <= number);
        let Some(page) = at.checked_sub(1).map(|at| &leaves[at]) else {
            return false;
        };
        page.items.binary_search_by_key(&number, Item::key).is_ok()
    }

    /// Every page's place.
    pub fn pages(&self) -> impl Iterator<Item = Ref> + '_ {
        self.levels.iter().flatten().map(|p| p.at)
    }
}

fn encode_into(level: u8, items: &[Item], store: u128, b: &mut [u8; PAGE]) -> u32 {
    b[4..HEAD].copy_from_slice(&store.to_le_bytes());
    let mut out = &mut b[HEAD..];
    for item in items {
        match *item {
            Item::File(f) => {
                out.write_all(&f.number.to_le_bytes()).unwrap();
                out.write_all(&f.id.to_le_bytes()).unwrap();
                out.write_all(&f.stated_end().to_le_bytes()).unwrap();
                out.write_all(&f.referenced.to_le_bytes()).unwrap();
            }
            Item::Child { first, at } => {
                out.write_all(&first.to_le_bytes()).unwrap();
                at.write_into(&mut out);
            }
        }
    }
    let used = PAGE - out.len();
    seal_page(b, LEVEL | level, items.len() as u16, used)
}

/// Seals a page whose entries a check changed, as `encode_into` seals it.
#[cfg(any(test, feature = "observe"))]
pub fn reseal(page: &mut [u8]) {
    let sum = checksum(&[&page[..PAGE - 4]]);
    page[PAGE - 4..].copy_from_slice(&sum.to_le_bytes());
}

/// How a read of the list may be wrong, kept so its check is seen to refuse it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Trust {
    #[default]
    Sound,
    /// A page is taken by its own sum alone: neither the store's identity nor the
    /// reference's checksum is compared.
    #[cfg(any(test, feature = "observe"))]
    SumOnly,
}

fn decode(b: &[u8], at: Ref, level: u8, store: u128, trust: Trust) -> Result<Vec<Item>, Refusal> {
    let bad = || damage("a run-file list page is damaged or not this store's");
    if b.len() != PAGE || b[PAGE - 4..] != checksum(&[&b[..PAGE - 4]]).to_le_bytes() {
        return Err(bad());
    }
    let sum = u32::from_le_bytes(b[PAGE - 4..].try_into().expect("4 bytes"));
    #[allow(unused_mut)]
    let mut bound = sum == at.checksum && b[4..20] == store.to_le_bytes();
    #[cfg(any(test, feature = "observe"))]
    if trust == Trust::SumOnly {
        bound = true;
    }
    let _ = trust;
    let count = usize::from(u16::from_le_bytes([b[2], b[3]]));
    let (entry, most) = match level {
        0 => (LEAF_ENTRY, LEAF),
        _ => (INNER_ENTRY, INNER),
    };
    let end = HEAD + count * entry;
    if !bound || b[0] != LEVEL | level || b[1] != 0 || count == 0 || count > most {
        return Err(bad());
    }
    if b[end..PAGE - 4].iter().any(|&x| x != 0) {
        return Err(bad());
    }
    let u32_at = |at: usize| u32::from_le_bytes(b[at..at + 4].try_into().expect("4 bytes"));
    let u64_at = |at: usize| u64::from_le_bytes(b[at..at + 8].try_into().expect("8 bytes"));
    let items: Vec<Item> = (HEAD..end)
        .step_by(entry)
        .map(|e| match level {
            0 => Item::File(RunFile::stated(
                u32_at(e),
                u64_at(e + 4),
                u64_at(e + 12),
                u64_at(e + 20),
            )),
            _ => Item::Child {
                first: u32_at(e),
                at: Ref {
                    file: u32_at(e + 4),
                    offset: u64_at(e + 8),
                    checksum: u32_at(e + 16),
                },
            },
        })
        .collect();
    if items.windows(2).any(|w| w[0].key() >= w[1].key()) {
        return Err(bad());
    }
    Ok(items)
}

/// Reads the tree under `root`, each page through `read`: every page is this store's and
/// sealed by the checksum its reference states, each child's first number is its own
/// first, numbers ascend across each level, and the leaves list `count` entries.
pub fn read(
    root: Ref,
    count: u32,
    store: u128,
    trust: Trust,
    read: &mut dyn FnMut(Ref) -> Result<Vec<u8>, Refusal>,
) -> Result<Tree, Refusal> {
    let bad = || damage("a run-file list does not hold what its root names");
    let top = read(root)?;
    let level = top.first().map_or(0, |b| b & !LEVEL);
    if level > 8 {
        return Err(bad());
    }
    let mut levels = vec![vec![Page {
        at: root,
        items: decode(&top, root, level, store, trust)?,
    }]];
    for below in (0..level).rev() {
        let mut pages = Vec::new();
        let above = levels.last().expect("a level");
        for item in above.iter().flat_map(|p| p.items.iter()) {
            let Item::Child { first, at } = *item else {
                return Err(bad());
            };
            let items = decode(&read(at)?, at, below, store, trust)?;
            if items[0].key() != first {
                return Err(bad());
            }
            pages.push(Page { at, items });
        }
        levels.push(pages);
    }
    levels.reverse();
    let tree = Tree {
        root: Some(root),
        count,
        levels,
    };
    let mut seen = 0usize;
    let files = tree.files().inspect(|_| seen += 1);
    if !files.is_sorted_by(|a, b| a.number < b.number) || seen != count as usize {
        return Err(bad());
    }
    Ok(tree)
}

/// The tree listing `files`, in number order, from `old`: each page whose entries are
/// unchanged and that lies in no file `moving` names is kept; the rest are written through
/// `write`, with every ancestor of a page written. Pages written together are filled
/// evenly, and a stretch of them under a quarter of a page takes a kept neighbour.
pub fn rebuild(
    old: &Tree,
    files: Vec<RunFile>,
    store: u128,
    moving: &dyn Fn(u32) -> bool,
    write: &mut dyn FnMut(&[u8]) -> Result<(u32, u64), Refusal>,
) -> Result<Tree, Refusal> {
    if files.is_empty() {
        return Ok(Tree::default());
    }
    let count = files.len() as u32;
    let mut items: Vec<Item> = files.into_iter().map(Item::File).collect();
    let mut levels = Vec::new();
    for level in 0u8.. {
        let kept = old
            .levels
            .get(usize::from(level))
            .map_or(&[][..], |l| &l[..]);
        let pages = regroup(kept, items, level, store, moving, write)?;
        if pages.len() == 1 {
            levels.push(pages);
            break;
        }
        items = pages
            .iter()
            .map(|p| Item::Child {
                first: p.first(),
                at: p.at,
            })
            .collect();
        levels.push(pages);
    }
    let root = levels.last().map(|l| l[0].at);
    Ok(Tree {
        root,
        count,
        levels,
    })
}

/// One level of a rebuild: `items` split by the number ranges of the pages `old` held.
fn regroup(
    old: &[Page],
    items: Vec<Item>,
    level: u8,
    store: u128,
    moving: &dyn Fn(u32) -> bool,
    write: &mut dyn FnMut(&[u8]) -> Result<(u32, u64), Refusal>,
) -> Result<Vec<Page>, Refusal> {
    let most = if level == 0 { LEAF } else { INNER };
    let (mut out, mut pool) = (Vec::with_capacity(old.len().max(1)), Vec::new());
    let mut rest = items.as_slice();
    for (at, page) in old.iter().enumerate() {
        let below = old.get(at + 1).map(Page::first);
        let belongs = |i: &&Item| below.is_none_or(|b| i.key() < b);
        let len = rest.iter().take_while(belongs).count();
        let mine = rest.split_off(..len).unwrap();
        let small = !pool.is_empty() && pool.len() < most / 4;
        if page.items.as_slice() == mine && !moving(page.at.file) && !small {
            pack(&mut pool, &mut out, level, store, most, write)?;
            out.push(page.clone());
        } else {
            pool.extend_from_slice(mine);
        }
    }
    pool.extend_from_slice(rest);
    // A short stretch at the end takes the kept page before it.
    if !pool.is_empty() && pool.len() < most / 4 && !out.is_empty() {
        let page: Page = out.pop().expect("a kept page");
        pool.splice(0..0, page.items);
    }
    pack(&mut pool, &mut out, level, store, most, write)?;
    Ok(out)
}

/// Writes `pool` as the fewest pages that hold it, filled evenly.
fn pack(
    pool: &mut Vec<Item>,
    out: &mut Vec<Page>,
    level: u8,
    store: u128,
    most: usize,
    write: &mut dyn FnMut(&[u8]) -> Result<(u32, u64), Refusal>,
) -> Result<(), Refusal> {
    if pool.is_empty() {
        return Ok(());
    }
    let pages = pool.len().div_ceil(most);
    let each = pool.len().div_ceil(pages);
    let mut bytes = [0u8; PAGE];
    for items in pool.chunks(each) {
        let sum = encode_into(level, items, store, &mut bytes);
        let (file, offset) = write(&bytes)?;
        let at = Ref {
            file,
            offset,
            checksum: sum,
        };
        out.push(Page {
            at,
            items: items.to_vec(),
        });
    }
    pool.clear();
    Ok(())
}

/// Sealed files the slot lists inline that pass to the overflow together, once the slot's
/// inline entries outgrow it: a half leaf, so a file made after costs no list page until
/// 64 more are made.
const DEMOTED: usize = 64;

impl super::Parts {
    /// The list a publication names past the slot, from the files it keeps and the list
    /// last published: entries whose values changed and pages in a file `dead` retires or
    /// cleaning empties are written again through `out`. Where every file fits the slot the
    /// list has no overflow, and nothing is written.
    pub(crate) fn relist<F: exact_store_files::FileLayer + super::RunFiles>(
        &self,
        files: &mut F,
        out: &mut super::write::Appends,
        dead: &[u32],
    ) -> Result<Tree, Refusal> {
        let live = self.files.values().filter(|f| !dead.contains(&f.number));
        let kept_len = live.clone().count();
        let most = crate::native::SLOT_FILES;
        #[cfg(any(test, feature = "observe"))]
        let most = if self.slot == 0 { most } else { self.slot };
        let slot = kept_len <= most;
        #[cfg(any(test, feature = "observe"))]
        let slot = slot || self.seed == super::Seed::SlotOnly;
        if slot {
            return Ok(Tree::default());
        }
        let mut kept = Vec::with_capacity(kept_len);
        kept.extend(live.copied());
        let mut over: std::collections::BTreeSet<u32> = (self.listed.files())
            .map(|f| f.number)
            .filter(|n| !dead.contains(n))
            .collect();
        let inline = kept.len() - over.len();
        let most = most - (crate::native::SLOT_FILES - crate::native::LISTED_FILES);
        if inline > most {
            let sealed = kept.iter().map(|f| f.number);
            let sealed = sealed.filter(|n| !over.contains(n) && !self.in_use(*n));
            let keep = most - DEMOTED.min(most / 2);
            let sealed: Vec<u32> = sealed.take(inline - keep).collect();
            over.extend(sealed);
        }
        let listed: Vec<RunFile> = kept
            .into_iter()
            .filter(|f| over.contains(&f.number))
            .collect();
        let emptying = self.emptying();
        let moving = |file: u32| dead.contains(&file) || emptying == Some(file);
        // Seeded: a publication that changes the list writes all of it again.
        #[cfg(any(test, feature = "observe"))]
        let whole = self.seed == super::Seed::WholeList && {
            let mut pages = 0;
            let count = &mut |_: &[u8]| {
                pages += 1;
                Ok((0, 0))
            };
            rebuild(&self.listed, listed.clone(), self.store, &moving, count)?;
            pages > 0
        };
        #[cfg(not(any(test, feature = "observe")))]
        let whole = false;
        let moving = |file: u32| whole || moving(file);
        let write = &mut |page: &[u8]| out.append(files, page, super::write::Cause::Table);
        #[allow(unused_mut)]
        let mut tree = rebuild(&self.listed, listed, self.store, &moving, write)?;
        #[cfg(any(test, feature = "observe"))]
        if self.seed == super::Seed::ListInPlace {
            self.in_place(files, out, &mut tree)?;
        }
        Ok(tree)
    }

    /// Seeded: a new root page is written over the previous root's page.
    #[cfg(any(test, feature = "observe"))]
    fn in_place<F: exact_store_files::FileLayer>(
        &self,
        files: &mut F,
        out: &mut super::write::Appends,
        tree: &mut Tree,
    ) -> Result<(), Refusal> {
        let (Some(old), Some(new)) = (self.listed.root, tree.root) else {
            return Ok(());
        };
        if old == new || self.files.get(&old.file).is_none() {
            return Ok(());
        }
        let level = (tree.levels.len() - 1) as u8;
        let top = &mut tree.levels.last_mut().expect("a level")[0];
        let mut page = [0u8; PAGE];
        encode_into(level, &top.items, self.store, &mut page);
        files
            .write(old.file, old.offset, &page)
            .map_err(crate::format::file_error)?;
        top.at = Ref {
            checksum: new.checksum,
            ..old
        };
        tree.root = Some(top.at);
        out.touched.push((old.file, self.files[&old.file].end));
        Ok(())
    }

    /// The bytes reachable in a run file: its parts and table pages, and the published
    /// list's pages in it.
    pub(crate) fn live(&self, f: &RunFile) -> u64 {
        f.referenced + self.list_bytes.get(&f.number).copied().unwrap_or(0)
    }

    /// Counts the list's bytes a publication wrote, and the files it synced only for them.
    pub(crate) fn count_list(&self, _bytes: u64, _files: usize) {
        #[cfg(any(test, feature = "observe"))]
        {
            let mut counts = self.counts.get();
            counts.list[0] += _bytes;
            counts.list[1] = counts.list[1].max(_bytes);
            counts.list[2] += u64::from(_bytes > 0);
            counts.list[3] += _files as u64;
            self.counts.set(counts);
        }
    }

    /// Takes `tree` as the published list.
    pub(crate) fn listed(&mut self, tree: Tree) {
        self.list_bytes.clear();
        for at in tree.pages() {
            *self.list_bytes.entry(at.file).or_default() += PAGE as u64;
        }
        self.listed = tree;
    }
}
