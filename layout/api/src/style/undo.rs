//! A node's fields and a removed node, captured for a turn's undo records.
use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::{fills_column, is_full_height, keeps_item_full, may_read_basis, own_reads_block_basis};
use admission::BitmapEdit;
use alloc::rc::Rc;

/// Why a column as tall as its content was laid out without an item's reading of its height.
#[derive(Clone, Copy, Default, PartialEq)]
enum Excuse {
    #[default]
    None,
    /// The item takes the space its siblings leave (`fills_column`).
    Fills,
    /// The only item, it is as tall as the column (`is_full_height`). A sibling that joins it
    /// and has a height gives the column another, so that the boxes above are asked again.
    Full,
}

/// What the boxes above a box know of the lengths in its flow that read a height.
#[derive(Clone, Copy, Default)]
struct HeightReaders {
    /// A length of the box reads the height of the box around it.
    own: bool,
    /// Why that does not count, where it has no other such length.
    excuse: Excuse,
    /// The box, or one inside it, may read the height of a box above it. Hidden and absolute
    /// boxes inside it count too.
    inside: bool,
    /// The same, but not where the box has a height in pixels that its flex basis replaces:
    /// that box may have been taken for one that ends the reading.
    counted: bool,
    /// It is a growing item of a column: beside it, no other is excused.
    grows: bool,
}

pub(crate) enum TextFieldUndo {
    Text(Option<alloc::rc::Rc<StoredText>>),
    TextStyle(alloc::rc::Rc<TextStyle>),
    ParagraphLimit(Option<core::num::NonZeroU32>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StyleChangeKind {
    PlacementOnly,
    SelfOnly,
    AffectsParent,
}

pub(super) struct SharedStyleMeta {
    style: alloc::rc::Weak<BoxStyle>,
    deps: SubtreeDeps,
    hints: SubtreeHints,
    refusal: Option<LayoutRefusal>,
}

impl BoxStyle {
    /// Whether `other` differs only in the pixels of its size (`LayoutTree::natural_gen`).
    fn same_but_for_pixels(&self, other: &Self) -> bool {
        let pixels = |v: LengthValue| v.is_nonneg_finite_px();
        (0..2)
            .all(|i| self.size[i] == other.size[i] || pixels(self.size[i]) && pixels(other.size[i]))
            && self.same_but_for_size(other, false)
            && self.padding == other.padding
            && self.same_inside(other)
    }

    fn same_outer(&self, other: &Self, ignore_inset: bool) -> bool {
        self.size == other.size && self.same_but_for_size(other, ignore_inset)
    }

    fn same_but_for_size(&self, other: &Self, ignore_inset: bool) -> bool {
        self.display == other.display
            && self.writing == other.writing
            && self.text_orientation == other.text_orientation
            && self.box_sizing == other.box_sizing
            && self.leaf_sizing == other.leaf_sizing
            && self.position == other.position
            && self.hypothetical_inline == other.hypothetical_inline
            && self.part == other.part
            && self.min_size == other.min_size
            && self.max_size == other.max_size
            && self.margin == other.margin
            && self.trimmed_margins == other.trimmed_margins
            && (ignore_inset || self.inset == other.inset)
            && self.float == other.float
            && self.clear == other.clear
            && self.overflow == other.overflow
            && self.scrollbar_gutter == other.scrollbar_gutter
            && self.same_flex_factors(other)
            && self.flex_basis == other.flex_basis
            && self.flex_outset == other.flex_outset
            && self.flex_item_keywords == other.flex_item_keywords
            && self.align_self == other.align_self
            && self.order == other.order
            && self.aspect_ratio == other.aspect_ratio
            && self.aspect_ratio_content_box == other.aspect_ratio_content_box
            && self.grid_item == other.grid_item
            && self.block == other.block
            && self.absolute_clearance == other.absolute_clearance
            && self.inset_credit == other.inset_credit
            && self.resolved_deps == other.resolved_deps
    }

    /// Compare every field of two `BoxStyle`s without cloning, optionally ignoring
    /// `inset` or `padding`.
    pub(crate) fn eq_ignoring(
        &self,
        other: &Self,
        ignore_inset: bool,
        ignore_padding: bool,
    ) -> bool {
        self.same_outer(other, ignore_inset)
            && (ignore_padding || self.padding == other.padding)
            && self.same_inside(other)
    }

    fn same_inside(&self, other: &Self) -> bool {
        self.border == other.border
            && self.flex_direction == other.flex_direction
            && self.flex_wrap == other.flex_wrap
            && self.justify_content == other.justify_content
            && self.align_items == other.align_items
            && self.align_content == other.align_content
            && self.gap == other.gap
            && self.grid == other.grid
            && self.grid_container == other.grid_container
    }
}

fn unproven_hint(unproven_natural_height: u32) -> SubtreeHints {
    SubtreeHints {
        unproven_natural_height,
        ..Default::default()
    }
}

fn is_flex_column(s: &BoxStyle) -> bool {
    matches!(s.display, Display::Flex | Display::InlineFlex) && s.flex_direction.is_column()
}

/// Whether a box as tall as its content passes that on to its items, so that one of them can
/// have each excuse from reading its height.
fn excuses(s: &BoxStyle) -> [bool; 2] {
    let fills = is_flex_column(s)
        && s.flex_wrap == FlexWrap::Nowrap
        && (s.flex_basis == LengthValue::Auto || s.flex_basis.is_percentage())
        && (s.size[1] == LengthValue::Auto || is_full_height(s))
        && s.max_size[1] == LengthValue::Auto;
    [fills, fills && keeps_item_full(s)]
}

/// True when `new_s` differs from `old_s` solely in interior container properties that
/// cannot alter the `ConstraintSpace` or placement inputs `parent` constructs for `k`.
fn self_only_style_change(
    old_s: &BoxStyle,
    new_s: &BoxStyle,
    parent_s: &BoxStyle,
    prev_size: Option<LayoutSize>,
    calc: &CalcTable,
) -> bool {
    if old_s.leaf_sizing == crate::LeafSizing::Button
        || old_s.aspect_ratio.is_some()
        // A fieldset reads the legend's alignment when placing it.
        || (old_s.part == Some(BoxPart::RenderedLegend)
            && old_s.grid_container.legacy_text_align != new_s.grid_container.legacy_text_align)
        || (old_s.display != Display::Block && !old_s.display.is_flex_or_grid())
        || !old_s.same_outer(new_s, false)
    {
        return false;
    }
    if old_s.padding == new_s.padding && old_s.border == new_s.border {
        return true;
    }
    // Padding or border changed: only self-contained if `border-box`, non-collapsing
    // with parent, basis-independent px padding, and edges are strictly inside the
    // previous border box so `parent` could not have clamped `k`'s size to its edges.
    let non_collapsing = old_s.display != Display::Block
        || parent_s.display.is_flex_or_grid()
        || old_s.overflow[0] != Overflow::Visible
        || old_s.overflow[1] != Overflow::Visible
        || old_s.position != Position::Static
        || old_s.float != FloatSide::None;
    let Some(sz) = prev_size.filter(|_| old_s.box_sizing == BoxSizing::BorderBox && non_collapsing)
    else {
        return false;
    };
    let edges = |s: &BoxStyle| -> Option<[LayoutUnit; 2]> {
        if !s.padding.iter().all(|l| l.is_nonneg_finite_px()) {
            return None;
        }
        let p = resolve_nonneg_edges(&s.padding, None, calc).ok()?;
        Some([
            p[3] + p[1] + s.border.left + s.border.right,
            p[0] + p[2] + s.border.top + s.border.bottom,
        ])
    };
    let (Some(old_e), Some(new_e)) = (edges(old_s), edges(new_s)) else {
        return false;
    };
    let dims = [sz.width, sz.height];
    for a in 0..2 {
        if new_e[a] > dims[a] || old_e[a] >= dims[a] {
            return false;
        }
        // Edges count in the flex base size of an item, which growing or shrinking hides,
        // unless its basis or size holds them. They always count in how far it shrinks.
        if parent_s.display == Display::Flex
            && a == usize::from(is_flex_column(parent_s))
            && old_e[a] != new_e[a]
        {
            if old_s.flex_shrink != 0. {
                return false;
            }
            let basis = match old_s.flex_basis {
                LengthValue::Auto => old_s.size[a],
                basis => basis,
            };
            if !matches!(resolve_length(basis, None, calc), Ok(Some(held)) if held >= old_e[a].max(new_e[a]))
            {
                return false;
            }
        }
        // A grid reads the edges of an item without a content minimum as its smallest size,
        // unless its size holds them.
        if parent_s.display.is_grid_like()
            && old_e[a] != new_e[a]
            && !matches!(old_s.overflow[a], Overflow::Visible | Overflow::Clip)
            && !matches!(resolve_length(old_s.size[a], None, calc), Ok(Some(_)))
        {
            return false;
        }
        for len in [old_s.size[a], old_s.min_size[a]] {
            if let Ok(Some(bound)) = resolve_length(len, None, calc) {
                if old_e[a] > bound || new_e[a] > bound {
                    return false;
                }
            }
        }
    }
    true
}

#[derive(Default)]
pub(crate) struct AncestorUndo {
    pub(super) bitmap: Option<(NodeKey, BitmapEdit)>,
    refusal: RefusalWalk,
    deps: DependencyWalk,
    keywords: KeywordWalk,
}

impl AncestorUndo {
    #[inline(never)]
    pub(crate) fn advance(&mut self, tree: &mut SimpleTree, left: &mut usize) -> bool {
        if let Some((parent, edit)) = &mut self.bitmap {
            if !tree.advance_bitmap(*parent, edit, left) {
                return false;
            }
            self.bitmap = None;
        }
        tree.advance_refusal(&mut self.refusal, left)
            && tree.advance_deps(&mut self.deps, left)
            && tree.advance_keywords(&mut self.keywords, left)
    }

    pub(crate) fn pending(&self) -> bool {
        self.bitmap.is_some()
            || self.refusal.next.is_some()
            || self.deps.next.is_some()
            || self.keywords.next.is_some()
    }

    #[inline(never)]
    fn record_child(&mut self, node: &TreeNode, parent: NodeKey, attaching: bool) {
        let refusal = if node.style.display == Display::None {
            0
        } else {
            node.unsupported_boxes
        };
        let (kw, next, d, h) = (node.keyword_uses(), Some(parent), node.deps, node.hints);
        let (ed, eh, ek) = (
            SubtreeDeps::default(),
            SubtreeHints::default(),
            KeywordUses::default(),
        );
        if attaching {
            self.deps = DependencyWalk::new(next, ed, d, eh, h);
            self.refusal = RefusalWalk::new(next, 0, refusal);
            self.keywords = KeywordWalk::new(next, ek, kw);
        } else {
            self.deps = DependencyWalk::new(next, d, ed, h, eh);
            self.refusal = RefusalWalk::new(next, refusal, 0);
            self.keywords = KeywordWalk::new(next, kw, ek);
        }
    }
}

impl SimpleTree {
    pub(super) fn is_placement_only(&self, k: NodeKey, p: NodeKey, style: &BoxStyle) -> bool {
        let old_s = self.style(k);
        let ps = self.style(p);
        !self.has_measured_leaf(k)
            && old_s.leaf_sizing != crate::LeafSizing::Button
            && matches!(
                old_s.display,
                Display::Block | Display::Flex | Display::Grid | Display::GridLanes
            )
            && old_s.position == style.position
            && matches!(
                ps.display,
                Display::Block | Display::Flex | Display::Grid | Display::GridLanes
            )
            && match old_s.position {
                Position::Relative => true,
                Position::Absolute => {
                    ps.position != Position::Static
                        && old_s.aspect_ratio.is_none()
                        && old_s.size[0].is_nonneg_finite_px()
                        && old_s.size[1].is_nonneg_finite_px()
                }
                _ => false,
            }
            && old_s.eq_ignoring(style, true, false)
    }

    pub(super) fn text_style_unproven(&self, k: NodeKey) -> u32 {
        let n = self.node(k);
        u32::from(n.text_style.properties.is_some())
            + u32::from(
                n.has_leaf
                    && !self
                        .measured_leaf(k)
                        .is_some_and(|s| s.natural_block_is_final()),
            )
    }

    /// Update ancestor `SubtreeDeps` and `SubtreeHints` and invoke `on_crossed` for any ancestor
    /// whose zero/non-zero summary bitmask changed (the only condition that alters
    /// normalization), and for the parent of the topmost one.
    #[inline(never)]
    fn adjust_crossed_with(
        &mut self,
        mut next: Option<NodeKey>,
        old: SubtreeDeps,
        new: SubtreeDeps,
        old_h: SubtreeHints,
        new_h: SubtreeHints,
        on_crossed: &mut impl FnMut(NodeKey),
    ) {
        let mask = |d: &SubtreeDeps, h: &SubtreeHints| -> u16 {
            u16::from(d.percentage[0] != 0)
                | (u16::from(d.percentage[1] != 0) << 1)
                | (u16::from(d.calc[0] != 0) << 2)
                | (u16::from(d.calc[1] != 0) << 3)
                | (u16::from(d.available_block != 0) << 4)
                | (u16::from(d.clearance != 0) << 5)
                | (u16::from(d.nan_lengths != 0) << 6)
                | (u16::from(h.unproven_natural_height != 0) << 7)
                | (u16::from(h.intrinsic_depends_on_block != 0) << 8)
                | (u16::from(d.viewport != 0) << 9)
        };
        let mut child_changed = false;
        while let Some(k) = next {
            let n = self.node_mut(k);
            let before = mask(&n.deps, &n.hints);
            n.deps.replace(old, new);
            n.hints.replace(old_h, new_h);
            let changed = mask(&n.deps, &n.hints) != before;
            next = n.parent;
            // The parent of a changed box read its summary to choose the box's constraints.
            if changed || child_changed {
                on_crossed(k);
            }
            child_changed = changed;
        }
    }

    fn touch_mode(&mut self, k: NodeKey, local: bool) {
        if local {
            self.touch_local(k);
        } else {
            self.touch(k);
        }
    }

    #[inline]
    fn adjust_maybe_crossed(
        &mut self,
        next: Option<NodeKey>,
        old: SubtreeDeps,
        new: SubtreeDeps,
        old_h: SubtreeHints,
        new_h: SubtreeHints,
        crossed: Option<&mut impl FnMut(NodeKey)>,
    ) {
        if old == new && old_h.counts_equal(new_h) {
            return;
        }
        if let Some(on_crossed) = crossed {
            self.adjust_crossed_with(next, old, new, old_h, new_h, on_crossed);
        } else {
            self.adjust(next, old, new, old_h, new_h);
        }
    }

    fn height_readers(&self, k: NodeKey) -> HeightReaders {
        let s = self.style(k);
        if s.display == Display::None || matches!(s.position, Position::Absolute | Position::Fixed)
        {
            return HeightReaders::default();
        }
        let column = self
            .parent(k)
            .map(|p| self.style(p))
            .filter(|p| is_flex_column(p));
        let own = own_reads_block_basis(s, column.is_some(), &self.calc);
        let excuse = if !own || column.is_none_or(|p| p.flex_wrap != FlexWrap::Nowrap) {
            Excuse::None
        } else if is_full_height(s) {
            Excuse::Full
        } else if fills_column(s, &self.calc) && !own_reads_block_basis(s, false, &self.calc) {
            Excuse::Fills
        } else {
            Excuse::None
        };
        let inside = !self.has_given_height(k) && may_read_basis(self, k, 1);
        HeightReaders {
            own,
            excuse,
            inside,
            counted: inside && !s.size[1].is_nonneg_finite_px(),
            grows: column.is_some() && s.flex_grow > 0.,
        }
    }

    /// Whether `k` is an item whose flex basis gives its height, so that its natural height
    /// was taken not to depend on a length in it (`natural_box`).
    fn has_basis_height(&self, k: NodeKey) -> bool {
        let s = self.style(k);
        s.flex_basis.is_nonneg_finite_px()
            && !s.automatic_content_minimum(1)
            && self
                .parent(k)
                .is_some_and(|p| is_flex_column(self.style(p)))
    }

    /// Whether an item of `k` has a flex basis that decides, by the direction of `k`, whether
    /// a length reads the height of `k`.
    fn direction_decides_readers(&self, k: NodeKey) -> bool {
        self.children(k).iter().any(|&c| {
            let basis = self.style(c).flex_basis;
            basis != LengthValue::Auto
                && (basis.reads_basis(&self.calc) || may_read_basis(self, c, 1))
        })
    }

    /// Whether `k`'s percentage heights inside resolve without the boxes above it.
    fn has_given_height(&self, k: NodeKey) -> bool {
        let s = self.style(k);
        s.size[1].is_nonneg_finite_px()
            && (s.flex_basis == LengthValue::Auto
                || !self
                    .parent(k)
                    .is_some_and(|p| is_flex_column(self.style(p))))
    }

    /// Tells the boxes above `k`, up to the first with a given height, that a length in its
    /// flow, or in that of a box beside it, began to read their heights. One may have kept a
    /// layout at its content height, which the length now changes. The counts of
    /// [`Self::adjust_crossed_with`] miss this where a hidden box already counts, where a flex
    /// basis stops giving a height, and where a length was excused.
    fn notify_block_reader(
        &self,
        k: NodeKey,
        before: HeightReaders,
        crossed: Option<&mut impl FnMut(NodeKey)>,
    ) {
        let Some(on_crossed) = crossed else { return };
        let now = self.height_readers(k);
        let began = now.own
            && (!before.own || before.excuse != Excuse::None && now.excuse != before.excuse)
            || now.inside && !before.counted
            || now.grows && !before.grows && self.may_be_beside_excused(k);
        if !began {
            return;
        }
        let mut next = self.parent(k);
        while let Some(a) = next {
            on_crossed(a);
            next = self.parent(a).filter(|_| !self.has_given_height(a));
        }
    }

    /// Whether an excused item may be the only other growing one beside `k`. Many edits of a
    /// long list look at no more than 64 of its items each, and take one past those for excused.
    fn may_be_beside_excused(&self, k: NodeKey) -> bool {
        const LOOKED_AT: usize = 64;
        let Some(p) = self.parent(k) else {
            return false;
        };
        let deps = self.deps(p);
        if !deps.reads_basis(0, false) && !deps.reads_basis(1, false) {
            return false;
        }
        let items = self.children(p);
        let mut growing = items
            .iter()
            .take(LOOKED_AT)
            .filter(|&&c| c != k && self.style(c).flex_grow > 0.)
            .map(|&c| self.height_readers(c))
            .filter(|readers| readers.grows);
        match growing.next() {
            Some(readers) => readers.excuse == Excuse::Fills && growing.next().is_none(),
            None => items.len() > LOOKED_AT,
        }
    }

    fn notify_ancestors(
        &self,
        mut next: Option<NodeKey>,
        crossed: Option<&mut impl FnMut(NodeKey)>,
    ) {
        if let Some(on_crossed) = crossed {
            while let Some(anc) = next {
                on_crossed(anc);
                next = self.parent(anc);
            }
        }
    }

    pub(super) fn detach_parent(&mut self, k: NodeKey, crossed: Option<&mut impl FnMut(NodeKey)>) {
        let Some(p) = self.parent(k) else {
            return;
        };
        let local = crossed.is_some();
        self.detach_at(p, k, None);
        self.adjust_unsupported(Some(p), self.unsupported_boxes(k), 0);
        self.adjust_keywords(Some(p), self.node(k).keyword_uses(), KeywordUses::default());
        self.adjust_maybe_crossed(
            Some(p),
            *self.deps(k),
            SubtreeDeps::default(),
            self.node(k).hints,
            SubtreeHints::default(),
            crossed,
        );
        self.touch_mode(p, local);
        self.node_mut(k).parent = None;
    }

    /// Insert a node at the end of `parent`'s children without walking ancestor epochs.
    /// Appends any ancestors whose normalized dependency mask changed to `crossed`.
    pub fn insert_local(
        &mut self,
        parent: Option<NodeKey>,
        style: BoxStyle,
        crossed: &mut Vec<NodeKey>,
    ) -> NodeKey {
        self.insert_box(parent, Rc::new(style), Some(&mut |k| crossed.push(k)))
    }
    /// As [`Self::insert_local`], the node sharing a style other nodes may hold.
    #[cfg(test)]
    pub(crate) fn insert_shared(
        &mut self,
        parent: Option<NodeKey>,
        style: alloc::rc::Rc<BoxStyle>,
        crossed: &mut Vec<NodeKey>,
    ) -> NodeKey {
        self.insert_box(parent, style, Some(&mut |k| crossed.push(k)))
    }

    pub(crate) fn clear_shared_dependencies(&mut self) {
        self.shared_deps.clear();
    }

    // Only a scan that succeeded with an empty table can populate this cache.
    // Every calculated length reads its entry, so adding entries cannot change a hit.
    fn known_meta(&self, style: &alloc::rc::Rc<BoxStyle>) -> Option<&SharedStyleMeta> {
        let ptr = alloc::rc::Rc::as_ptr(style);
        self.shared_deps
            .iter()
            .rev()
            .find(|meta| meta.style.as_ptr() == ptr)
    }

    fn style_meta(
        &mut self,
        style: &Rc<BoxStyle>,
    ) -> (SubtreeDeps, SubtreeHints, Option<LayoutRefusal>) {
        let cacheable = Rc::strong_count(style) > 1 && self.calc.expressions.is_empty();
        if cacheable {
            if let Some(meta) = self.known_meta(style) {
                return (meta.deps, meta.hints, meta.refusal);
            }
        }
        let deps = style.dependencies(&self.calc);
        let mut hints = Self::style_hints(style, &self.calc, &deps);
        hints.node_flags = Self::compute_node_flags(style, &self.plain_text, &self.calc, &deps);
        let refusal = style.admission(&self.plain_text, None);
        if cacheable {
            if self.shared_deps.len() == 8 {
                self.shared_deps.remove(0);
            }
            self.shared_deps.push(SharedStyleMeta {
                style: Rc::downgrade(style),
                deps,
                hints,
                refusal,
            });
        }
        (deps, hints, refusal)
    }

    pub(crate) fn insert_box(
        &mut self,
        parent: Option<NodeKey>,
        style: alloc::rc::Rc<BoxStyle>,
        mut crossed: Option<&mut impl FnMut(NodeKey)>,
    ) -> NodeKey {
        let style = computed(style);
        if let Some(p) = parent {
            self.node(p);
        }
        let (deps, hints, refusal) = self.style_meta(&style);
        let unsupported_boxes = u32::from(refusal.is_some());
        let has_authored_kw = style.has_flex_item_keywords();
        let n = TreeNode {
            unsupported_boxes,
            refusal: refusal.map(Box::new),
            refusing_children: Default::default(),
            parent,
            keyword_children: KeywordUses::default(),
            children: vec![],
            ordinal: Default::default(),
            anonymous: core::cell::OnceCell::new(),
            style,
            text_style: self.plain_text.clone(),
            text: None,
            paragraph_limit: None,
            epoch: self.turn,
            style_epoch: self.turn,
            deps,
            hints,
            has_leaf: false,
        };
        let index = self.free.pop().unwrap_or_else(|| {
            let i = self.slots.len().try_into().expect("node table exhausted");
            self.slots.push((self.min_generation, None));
            i
        });
        let slot = &mut self.slots[index as usize];
        slot.1 = Some(Box::new(n));
        let key = NodeKey {
            index,
            generation: slot.0,
        };
        if let Some(p) = parent {
            let local = crossed.is_some();
            self.append_child(p, key);
            if unsupported_boxes != 0 {
                self.adjust_unsupported(Some(p), 0, unsupported_boxes);
            }
            if has_authored_kw {
                self.adjust_keywords(
                    Some(p),
                    KeywordUses::default(),
                    self.node(key).keyword_uses(),
                );
            }
            self.adjust_maybe_crossed(
                Some(p),
                SubtreeDeps::default(),
                deps,
                SubtreeHints::default(),
                hints,
                crossed.as_deref_mut(),
            );
            self.notify_block_reader(key, HeightReaders::default(), crossed);
            self.touch_mode(p, local);
        }
        self.bump_natural_gen();
        key
    }
    /// Update `k`'s `BoxStyle` without walking ancestor epochs; touches `k` and its
    /// direct parent (if any) because a parent reads its child's `BoxStyle` directly.
    pub fn set_style_local(&mut self, k: NodeKey, style: BoxStyle, crossed: &mut Vec<NodeKey>) {
        self.set_shared_style_inner(k, Rc::new(style), None, Some(&mut |a| crossed.push(a)));
    }
    /// As [`Self::set_style_local`], the node sharing a style other nodes may hold.
    #[cfg(test)]
    pub(crate) fn set_shared_style(
        &mut self,
        k: NodeKey,
        style: alloc::rc::Rc<BoxStyle>,
        prev_frag_size: Option<LayoutSize>,
        crossed: &mut Vec<NodeKey>,
    ) -> StyleChangeKind {
        self.set_shared_style_inner(k, style, prev_frag_size, Some(&mut |a| crossed.push(a)))
    }
    /// What the tree holds of `k`'s own style must not depend on the pixels of its size.
    #[cfg(debug_assertions)]
    fn assert_same_summary(&self, k: NodeKey, next: &BoxStyle) {
        let node = self.node(k);
        let summary = |s: &BoxStyle| {
            let deps = s.dependencies(&self.calc);
            let mut hints = Self::style_hints(s, &self.calc, &deps);
            hints.node_flags = Self::compute_node_flags(s, &node.text_style, &self.calc, &deps);
            let refusal = s.admission(&node.text_style, node.text_class());
            (deps, hints, refusal, excuses(s), s.has_flex_item_keywords())
        };
        #[cfg(test)]
        let scans = self.calc.box_scans.get();
        assert_eq!(summary(&node.style), summary(next));
        #[cfg(test)]
        self.calc.box_scans.set(scans);
    }

    pub(crate) fn set_shared_style_inner(
        &mut self,
        k: NodeKey,
        style: alloc::rc::Rc<BoxStyle>,
        prev_frag_size: Option<LayoutSize>,
        mut crossed: Option<&mut impl FnMut(NodeKey)>,
    ) -> StyleChangeKind {
        let style = computed(style);
        let local = crossed.is_some();
        let resized = self.style(k).same_but_for_pixels(&style);
        // Where a flex basis stands in for a pixel height, `notify_block_reader` has more to do.
        if resized
            && (style.flex_basis == LengthValue::Auto || !style.size[1].is_nonneg_finite_px())
        {
            #[cfg(debug_assertions)]
            self.assert_same_summary(k, &style);
            let turn = self.turn;
            let node = self.node_mut(k);
            node.style = style;
            node.style_epoch = turn;
            self.touch_mode(k, local);
            if let Some(p) = self.parent(k).filter(|_| local) {
                self.touch_local(p);
            }
            return StyleChangeKind::AffectsParent;
        }
        let readers = self.height_readers(k);
        let excused = excuses(self.style(k));
        let kept = local && (0..2).any(|i| excused[i] && !excuses(&style)[i]);
        let basis_height = local && self.has_basis_height(k);
        let turned = local
            && is_flex_column(self.style(k)) != is_flex_column(&style)
            && self.direction_decides_readers(k);
        let old = self.previous_box_deps(k);
        let cached_meta = (alloc::rc::Rc::strong_count(&style) > 1
            && self.calc.expressions.is_empty())
        .then(|| self.style_meta(&style));
        let new = cached_meta.map_or_else(|| style.dependencies(&self.calc), |m| m.0);
        if old == new {
            if let Some(p) = self.parent(k) {
                if self.is_placement_only(k, p, &style) {
                    let turn = self.turn;
                    let node = self.node_mut(k);
                    node.style = style;
                    node.style_epoch = turn;
                    self.touch_mode(p, local);
                    self.bump_natural_gen();
                    return StyleChangeKind::PlacementOnly;
                }
            }
        }
        let old_h = Self::style_hints(self.style(k), &self.calc, &old);
        let new_h =
            cached_meta.map_or_else(|| Self::style_hints(&style, &self.calc, &new), |m| m.1);
        let self_only = local
            && old == new
            && old_h.counts_equal(new_h)
            && !self.has_measured_leaf(k)
            && self.parent(k).is_some_and(|p| {
                self_only_style_change(
                    self.style(k),
                    &style,
                    self.style(p),
                    prev_frag_size,
                    &self.calc,
                )
            });
        let visible = self.unsupported_boxes(k);
        let keywords = self.node(k).keyword_uses();
        let turn = self.turn;
        let plain_no_text = alloc::rc::Rc::ptr_eq(&self.node(k).text_style, &self.plain_text)
            && self.node(k).text.is_none();
        let node = self.node_mut(k);
        let refusal = match cached_meta {
            Some((_, _, r)) if plain_no_text => r,
            _ => style.admission(&node.text_style, node.text_class()),
        };
        node.apply_refusal(refusal);
        node.anonymous = core::cell::OnceCell::new();
        node.style = style;
        node.style_epoch = turn;
        let new_visible = self.unsupported_boxes(k);
        let new_keywords = self.node(k).keyword_uses();
        if keywords != new_keywords {
            self.adjust_keywords(self.parent(k), keywords, new_keywords);
        }
        if visible != new_visible {
            self.adjust_child_refusal(k, visible, new_visible);
            self.notify_ancestors(self.parent(k), crossed.as_deref_mut());
        }
        self.adjust_maybe_crossed(Some(k), old, new, old_h, new_h, crossed.as_deref_mut());
        let before = if kept || turned || basis_height && !self.has_basis_height(k) {
            HeightReaders::default()
        } else {
            readers
        };
        self.notify_block_reader(k, before, crossed);
        match cached_meta {
            Some((_, h, _)) if plain_no_text && !self.node(k).has_leaf => {
                self.node_mut(k).hints.node_flags = h.node_flags;
            }
            _ => self.refresh_node_flags(k, Some(new)),
        }
        let stay_local = self_only && visible == new_visible && keywords == new_keywords;
        self.touch_mode(k, local);
        if let Some(p) = self.parent(k).filter(|_| local && !stay_local) {
            self.touch_local(p);
        }
        if !resized {
            self.bump_natural_gen();
        }
        if stay_local {
            StyleChangeKind::SelfOnly
        } else {
            StyleChangeKind::AffectsParent
        }
    }
    pub(crate) fn set_text_style_inner(
        &mut self,
        k: NodeKey,
        style: TextStyle,
        mut crossed: Option<&mut impl FnMut(NodeKey)>,
    ) {
        let local = crossed.is_some();
        let old = self.text_style(k).dependencies(&self.calc);
        let old_unproven = self.text_style_unproven(k);
        let new = style.dependencies(&self.calc);
        let restyled = *self.text_style(k) != style;
        if let Some(table) = self.leaves.as_mut().filter(|_| restyled) {
            if matches!(table.get(k), Some(Some(_))) {
                table.set(k, Some(None));
            }
        }
        let visible = self.unsupported_boxes(k);
        let n = self.node_mut(k);
        // The fieldset reads this alignment even when the legend keeps its size.
        if n.style.part == Some(BoxPart::RenderedLegend)
            && n.text_style.text_align != style.text_align
        {
            if let (Some(p), Some(on_crossed)) = (n.parent, crossed.as_deref_mut()) {
                on_crossed(p);
            }
        }
        n.apply_refusal(n.style.admission(&style, n.text_class()));
        n.text_style = alloc::rc::Rc::new(style);
        let new_visible = self.unsupported_boxes(k);
        if visible != new_visible {
            self.adjust_child_refusal(k, visible, new_visible);
            self.notify_ancestors(self.parent(k), crossed.as_deref_mut());
        }
        let new_unproven = self.text_style_unproven(k);
        self.adjust_maybe_crossed(
            Some(k),
            old,
            new,
            unproven_hint(old_unproven),
            unproven_hint(new_unproven),
            crossed,
        );
        if old.percentage[0] != new.percentage[0] || old.calc[0] != new.calc[0] {
            self.refresh_node_flags(k, None);
        }
        self.touch_mode(k, local);
        self.bump_natural_gen();
    }
    /// Update `k`'s paragraph line-clamp limit without walking ancestor epochs.
    pub fn set_paragraph_limit_local(
        &mut self,
        key: NodeKey,
        limit: Option<core::num::NonZeroU32>,
    ) {
        self.set_paragraph_limit_inner(key, limit, true);
    }
    pub(super) fn set_paragraph_limit_inner(
        &mut self,
        key: NodeKey,
        limit: Option<core::num::NonZeroU32>,
        local: bool,
    ) {
        let node = self.node_mut(key);
        if node.paragraph_limit != limit {
            node.paragraph_limit = limit;
            self.touch_mode(key, local);
            self.bump_natural_gen();
        }
    }
    pub(crate) fn set_text_inner(
        &mut self,
        k: NodeKey,
        text: String,
        mut crossed: Option<&mut impl FnMut(NodeKey)>,
    ) {
        let local = crossed.is_some();
        let was_nonempty = !self.text(k).is_empty();
        let now_nonempty = !text.is_empty();
        self.replace_text(k, text);
        if was_nonempty != now_nonempty {
            self.adjust_maybe_crossed(
                Some(k),
                SubtreeDeps::default(),
                SubtreeDeps::default(),
                unproven_hint(u32::from(was_nonempty)),
                unproven_hint(u32::from(now_nonempty)),
                crossed.as_deref_mut(),
            );
        }
        let n = self.node_mut(k);
        let (old, new) = n.replace_refusal(n.style.admission(&n.text_style, n.text_class()));
        if old != new {
            self.adjust_unsupported(Some(k), old, new);
            self.notify_ancestors(self.parent(k), crossed);
        }
        self.touch_mode(k, local);
        self.bump_natural_gen();
    }
    pub(crate) fn reparent_inner(
        &mut self,
        k: NodeKey,
        p: NodeKey,
        index: usize,
        mut crossed: Option<&mut impl FnMut(NodeKey)>,
    ) {
        let local = crossed.is_some();
        let mut ancestor = Some(p);
        while let Some(a) = ancestor {
            assert_ne!(a, k, "cycle in layout tree");
            ancestor = self.parent(a);
        }
        let same_parent = self.parent(k) == Some(p);
        assert!(index <= self.children(p).len() - usize::from(same_parent));
        if same_parent {
            self.move_at(p, k, index, None);
            self.touch_mode(p, local);
            self.bump_natural_gen();
            return;
        }
        self.detach_parent(k, crossed.as_deref_mut());
        self.node_mut(k).parent = Some(p);
        self.insert_at(p, index, k, None);
        self.adjust_unsupported(Some(p), 0, self.unsupported_boxes(k));
        self.adjust_keywords(Some(p), KeywordUses::default(), self.node(k).keyword_uses());
        self.adjust_maybe_crossed(
            Some(p),
            SubtreeDeps::default(),
            *self.deps(k),
            SubtreeHints::default(),
            self.node(k).hints,
            crossed.as_deref_mut(),
        );
        self.notify_block_reader(k, HeightReaders::default(), crossed);
        self.touch_mode(p, local);
        self.bump_natural_gen();
    }
    pub(super) fn retire_node_slot(&mut self, k: NodeKey) -> Box<TreeNode> {
        if let Some(table) = &mut self.leaves {
            table.set(k, None);
        }
        let slot = &mut self.slots[k.index as usize];
        let node = slot.1.take().unwrap();
        slot.0 += 1;
        assert!(
            slot.0 < NodeKey::ANONYMOUS_TEXT,
            "node generation exhausted"
        );
        self.free.push(k.index);
        if let Some(removed) = &mut self.removed {
            removed.push(k);
        }
        node
    }
    /// Detach `k` from its parent and promote its direct children to roots, without
    /// walking ancestor epochs. Returns the removed node's former children.
    pub fn remove_one_local(&mut self, k: NodeKey, crossed: &mut Vec<NodeKey>) -> Vec<NodeKey> {
        self.detach_parent(k, Some(&mut |anc| crossed.push(anc)));
        let children = self.retire_node_slot(k).children;
        for &c in &children {
            self.node_mut(c).parent = None;
            self.touch_local(c);
        }
        self.bump_natural_gen();
        children
    }
    /// O(1) snapshot of one node's own mutable fields for transactional rollback.
    pub(crate) fn snapshot_fields(
        &mut self,
        k: NodeKey,
        parent_epoch: Option<(NodeKey, Epoch)>,
    ) -> NodeFieldsSnapshot {
        let has_leaf = self.leaves.as_mut().is_some_and(|table| table.save(k));
        let n = self.node(k);
        NodeFieldsSnapshot {
            style: n.style.clone(),
            text_style: n.text_style.clone(),
            text: n.text.clone(),
            refusal: n.refusal.as_deref().copied(),
            paragraph_limit: n.paragraph_limit,
            epoch: n.epoch,
            style_epoch: n.style_epoch,
            has_leaf,
            parent_epoch,
        }
    }
    pub(crate) fn stored_text(&self, k: NodeKey) -> Option<alloc::rc::Rc<StoredText>> {
        self.node(k).text.clone()
    }
    pub(crate) fn stored_text_style(&self, k: NodeKey) -> alloc::rc::Rc<TextStyle> {
        self.node(k).text_style.clone()
    }
    /// Restore a node's fields and prepare the repair of its ancestor summaries.
    pub(crate) fn restore_fields(
        &mut self,
        k: NodeKey,
        snap: NodeFieldsSnapshot,
        walk: &mut AncestorUndo,
    ) {
        let (old_vert, parent) = (self.unsupported_boxes(k), self.parent(k));
        let same_style = Rc::ptr_eq(&self.node(k).style, &snap.style);
        let cur_bd = self.box_deps_for(k);
        // What the node counts for now, read before its leaf is put back: a removed
        // leaf no longer counts, and the restored one must be counted again.
        let cur_d = self.own_deps_with(k, cur_bd);
        let cur_h = self.own_hints_with(k, &cur_bd);
        let keywords = self.node(k).keyword_uses();
        if let Some(table) = &mut self.leaves {
            table.restore(k, snap.has_leaf);
        }
        let node = self.node_mut(k);
        node.apply_refusal(snap.refusal);
        node.style = snap.style;
        node.anonymous = core::cell::OnceCell::new();
        node.text_style = snap.text_style;
        node.text = snap.text;
        node.paragraph_limit = snap.paragraph_limit;
        node.epoch = snap.epoch;
        node.style_epoch = snap.style_epoch;
        node.has_leaf = snap.has_leaf;
        let new_bd = if same_style {
            cur_bd
        } else {
            self.box_deps_for(k)
        };
        self.refresh_node_flags(k, Some(new_bd));
        let new_d = self.own_deps_with(k, new_bd);
        let new_h = self.own_hints_with(k, &new_bd);
        walk.refusal = RefusalWalk::new(parent, old_vert, self.unsupported_boxes(k)).with_child(k);
        walk.deps = DependencyWalk::new(Some(k), cur_d, new_d, cur_h, new_h);
        walk.keywords = KeywordWalk::new(parent, keywords, self.node(k).keyword_uses());
        self.bump_natural_gen();
    }
    pub(crate) fn restore_text_field(
        &mut self,
        k: NodeKey,
        field: TextFieldUndo,
        old_epoch: Epoch,
        walk: &mut AncestorUndo,
    ) {
        let (old_vert, parent) = (self.unsupported_boxes(k), self.parent(k));
        let (old_d, new_d, old_h, new_h) = match field {
            TextFieldUndo::ParagraphLimit(old_limit) => {
                let node = self.node_mut(k);
                node.paragraph_limit = old_limit;
                node.epoch = old_epoch;
                self.bump_natural_gen();
                return;
            }
            TextFieldUndo::Text(old_text) => {
                let was = u32::from(!self.text(k).is_empty());
                let now = u32::from(old_text.as_deref().is_some_and(|t| !t.bytes.is_empty()));
                self.node_mut(k).text = old_text;
                let z = SubtreeDeps::default();
                (z, z, unproven_hint(was), unproven_hint(now))
            }
            TextFieldUndo::TextStyle(old_ts) => {
                let cur_td = self.text_style(k).dependencies(&self.calc);
                let new_td = old_ts.dependencies(&self.calc);
                let cur_p = u32::from(self.text_style(k).properties.is_some());
                let new_p = u32::from(old_ts.properties.is_some());
                self.node_mut(k).text_style = old_ts;
                if cur_td.percentage[0] != new_td.percentage[0] || cur_td.calc[0] != new_td.calc[0]
                {
                    self.refresh_node_flags(k, None);
                }
                (cur_td, new_td, unproven_hint(cur_p), unproven_hint(new_p))
            }
        };
        let node = self.node_mut(k);
        node.epoch = old_epoch;
        node.apply_refusal(node.style.admission(&node.text_style, node.text_class()));
        walk.refusal = RefusalWalk::new(parent, old_vert, self.unsupported_boxes(k)).with_child(k);
        walk.deps = DependencyWalk::new(Some(k), old_d, new_d, old_h, new_h);
        self.bump_natural_gen();
    }
    fn undo_detach(&mut self, k: NodeKey, walk: &mut AncestorUndo) {
        if let Some(p) = self.parent(k) {
            self.detach_at(p, k, Some(walk));
            self.node_mut(k).parent = None;
            walk.record_child(self.node(k), p, false);
        }
    }

    /// One step of putting a reparented node back; whether it is back. A node given
    /// another parent is detached by one step and attached to its former parent by
    /// the next: the detach's ancestor repairs read child indices in the former
    /// parent, so its children move only once those repairs have finished.
    pub(crate) fn undo_reparent(
        &mut self,
        key: NodeKey,
        former: Option<(NodeKey, usize)>,
        walk: &mut AncestorUndo,
    ) -> bool {
        let parent = self.parent(key);
        match former {
            Some((old, index)) if parent == Some(old) => self.move_at(old, key, index, Some(walk)),
            Some(place) if parent.is_none() => {
                self.node_mut(key).parent = Some(place.0);
                self.undo_attach(key, place, walk);
            }
            _ => {
                self.undo_detach(key, walk);
                self.bump_natural_gen();
                return former.is_none();
            }
        }
        self.bump_natural_gen();
        true
    }

    fn undo_attach(&mut self, key: NodeKey, place: (NodeKey, usize), walk: &mut AncestorUndo) {
        let (parent, index) = place;
        self.insert_at(parent, index, key, Some(walk));
        walk.record_child(self.node(key), parent, true);
    }
    pub(crate) fn compute_node_flags(
        s: &BoxStyle,
        text_style: &TextStyle,
        calc: &CalcTable,
        box_deps: &SubtreeDeps,
    ) -> u8 {
        let own_inline_bases = box_deps.percentage[0] + box_deps.calc[0];
        let summarized = matches!(s.display, Display::Block | Display::Flex | Display::Grid)
            && s.position != Position::Sticky
            && s.writing.mode == WritingMode::HorizontalTb
            && !s.establishes_columns()
            && s.size_containment().is_none()
            && matches!(
                s.leaf_sizing,
                crate::LeafSizing::Intrinsic | crate::LeafSizing::BlockText
            )
            && own_inline_bases <= 1
            && (text_style.properties.is_none() || {
                let td = text_style.dependencies(calc);
                td.percentage[0] == 0 && td.calc[0] == 0
            });
        let no_own_inline_basis = summarized && own_inline_bases == 0;
        let only_width_reads_basis = summarized
            && own_inline_bases == 1
            && s.size[0].reads_basis(calc)
            && s.aspect_ratio.is_none();
        let fixed_px_inline = no_own_inline_basis
            && s.size[0].is_nonneg_finite_px()
            && !matches!(s.min_size[0], LengthValue::Keyword(_))
            && !matches!(s.max_size[0], LengthValue::Keyword(_))
            && s.flex_item_keywords == FlexItemKeywords::default()
            && s.aspect_ratio.is_none();
        let no_own_block_basis = s.display == Display::Flex
            && s.position != Position::Sticky
            && s.writing.mode == WritingMode::HorizontalTb
            && s.size_containment().is_none()
            && !s.uses_stretch(1)
            && box_deps.percentage[1] == 0
            && box_deps.calc[1] == 0;
        (u8::from(no_own_inline_basis) * SubtreeHints::NODE_NO_OWN_INLINE_BASIS)
            | (u8::from(fixed_px_inline) * SubtreeHints::NODE_FIXED_PX_INLINE)
            | (u8::from(no_own_block_basis) * SubtreeHints::NODE_NO_OWN_BLOCK_BASIS)
            | (u8::from(only_width_reads_basis) * SubtreeHints::NODE_ONLY_WIDTH_READS_BASIS)
            | s.cold_flex_flags()
    }

    /// Read before a style edit, while the subtree totals still describe the old box.
    pub(super) fn previous_box_deps(&self, k: NodeKey) -> SubtreeDeps {
        let n = self.node(k);
        if n.children.is_empty() && alloc::rc::Rc::ptr_eq(&n.text_style, &self.plain_text) {
            // A measured leaf contributes one block read. Plain text contributes none.
            let mut deps = n.deps;
            deps.available_block -= u32::from(n.has_leaf);
            return deps;
        }
        self.box_deps_for(k)
    }

    pub(crate) fn refresh_node_flags(&mut self, k: NodeKey, known: Option<SubtreeDeps>) {
        let n = self.node(k);
        let flags = if n.has_leaf {
            n.style.cold_flex_flags() & SubtreeHints::NODE_PLAIN_ITEM
        } else {
            let deps = known.unwrap_or_else(|| n.style.dependencies(&self.calc));
            Self::compute_node_flags(&n.style, &n.text_style, &self.calc, &deps)
        };
        self.node_mut(k).hints.node_flags = flags;
    }

    pub(crate) fn style_hints(s: &BoxStyle, calc: &CalcTable, deps: &SubtreeDeps) -> SubtreeHints {
        let natural_ok = crate::natural::style_natural_ok(s, calc, deps);
        SubtreeHints {
            unproven_natural_height: u32::from(!natural_ok),
            intrinsic_depends_on_block: u32::from(
                s.aspect_ratio.is_some()
                    || s.writing.mode != WritingMode::HorizontalTb
                    || s.block.is_some()
                    || s.leaf_sizing.is_replaced()
                        && s.size[0].is_auto_or_intrinsic()
                        && deps.reads_basis(1, false)
                    || (matches!(s.display, Display::Flex | Display::InlineFlex)
                        && s.flex_direction.is_column()
                        && s.flex_wrap != FlexWrap::Nowrap),
            ),
            node_flags: 0,
        }
    }

    fn box_deps_for(&self, k: NodeKey) -> SubtreeDeps {
        let n = self.node(k);
        self.known_meta(&n.style)
            .map_or_else(|| n.style.dependencies(&self.calc), |m| m.deps)
    }

    fn own_deps_with(&self, k: NodeKey, mut d: SubtreeDeps) -> SubtreeDeps {
        let n = self.node(k);
        d.replace(
            SubtreeDeps::default(),
            n.text_style.dependencies(&self.calc),
        );
        if self.has_measured_leaf(k) {
            d.available_block += 1;
        }
        d
    }

    fn own_hints_with(&self, k: NodeKey, bd: &SubtreeDeps) -> SubtreeHints {
        let n = self.node(k);
        let mut h = Self::style_hints(&n.style, &self.calc, bd);
        h.unproven_natural_height += self.text_style_unproven(k)
            + u32::from(n.text.as_deref().is_some_and(|t| !t.bytes.is_empty()));
        h
    }
    /// Undo `insert_local` in O(depth + siblings), restoring exact slot/free-list state
    /// without advancing generation.
    pub(crate) fn undo_insert(&mut self, k: NodeKey, grew_slots: bool, walk: &mut AncestorUndo) {
        self.undo_detach(k, walk);
        if let Some(table) = &mut self.leaves {
            table.set(k, None);
        }
        self.slots[k.index as usize].1 = None;
        if grew_slots {
            debug_assert_eq!(k.index as usize + 1, self.slots.len());
            self.slots.pop();
        } else {
            self.free.push(k.index);
        }
        self.bump_natural_gen();
    }
    pub(crate) fn slot_count(&self) -> usize {
        self.slots.len()
    }
    pub(crate) fn will_grow_slots(&self) -> bool {
        self.free.is_empty()
    }
    /// Rebuild the free list from high to low so the next insert takes the
    /// lowest hole. Only a committed turn can change the order of reuse.
    pub(crate) fn trim_post_burst(&mut self, start: bool, commit: bool) -> bool {
        if start && commit && !self.free.is_empty() {
            self.free.clear();
            self.trim_cursor = self.slots.len() as u32;
        }
        if !start && self.trim_cursor == 0 {
            return true;
        }
        let stop = self.trim_cursor.saturating_sub(256);
        while self.trim_cursor > stop {
            self.trim_cursor -= 1;
            let i = self.trim_cursor as usize;
            let (generation, node) = &self.slots[i];
            if node.is_none() {
                if i + 1 == self.slots.len() {
                    self.min_generation = self.min_generation.max(*generation);
                    self.slots.pop();
                } else {
                    self.free.push(self.trim_cursor);
                }
            }
        }
        if stop != 0 {
            return false;
        }
        fn shrink<T>(buffer: &mut Vec<T>) {
            let keep = (buffer.len() + 32).max(64);
            if buffer.capacity() > keep * 2 {
                buffer.shrink_to(keep);
            }
        }
        shrink(&mut self.slots);
        shrink(&mut self.free);
        true
    }
    /// Remove a single node while capturing everything needed for exact O(1) rollback.
    /// Its children are orphaned after, by `orphan_children`.
    pub(crate) fn remove_one_capturing(
        &mut self,
        k: NodeKey,
        crossed: &mut Vec<NodeKey>,
        save_leaf: bool,
    ) -> RemovedNode {
        let parent = self.parent(k);
        let index = self.child_index(k);
        let parent_epoch = parent.map(|p| self.epoch(p));
        self.detach_parent(k, Some(&mut |anc| crossed.push(anc)));
        let has_leaf = save_leaf && self.leaves.as_mut().is_some_and(|table| table.save(k));
        let mut node = self.retire_node_slot(k);
        // Its children keep it for a parent until `orphan_children` has taken each.
        let child_epochs = Vec::with_capacity(node.children.len());
        node.parent = parent;
        self.bump_natural_gen();
        RemovedNode {
            key: k,
            parent,
            parent_epoch,
            index,
            node,
            child_epochs,
            has_leaf,
        }
    }
    /// Leaves up to 64 more children of a removed box without a parent, each at the
    /// turn's epoch, and returns them.
    pub(crate) fn orphan_children<'a>(&mut self, removed: &'a mut RemovedNode) -> &'a [NodeKey] {
        let from = removed.child_epochs.len();
        let children = &removed.node.children[from..];
        let children = &children[..children.len().min(64)];
        for &c in children {
            let child = self.node(c);
            removed.child_epochs.push((c, child.epoch, child.ordinal));
            self.node_mut(c).parent = None;
            self.touch_local(c);
        }
        children
    }
    /// Gives up to 64 children of a removed box their parent, place and epoch back,
    /// before the box itself is restored; whether more remain.
    pub(crate) fn restore_children(&mut self, removed: &mut RemovedNode) -> bool {
        for _ in 0..64 {
            let Some((c, epoch, ordinal)) = removed.child_epochs.pop() else {
                return false;
            };
            let child = self.node_mut(c);
            child.ordinal = ordinal;
            child.parent = Some(removed.key);
            child.epoch = epoch;
        }
        !removed.child_epochs.is_empty()
    }
    /// Exact inverse of `remove_one_capturing`, once `restore_children` has restored
    /// every child.
    pub(crate) fn restore_removed(&mut self, removed: RemovedNode, walk: &mut AncestorUndo) {
        debug_assert!(removed.child_epochs.is_empty());
        let popped = self.free.pop();
        debug_assert_eq!(popped, Some(removed.key.index));
        let slot = &mut self.slots[removed.key.index as usize];
        slot.0 -= 1;
        debug_assert_eq!(slot.0, removed.key.generation);
        slot.1 = Some(removed.node);
        if let Some(table) = &mut self.leaves {
            table.restore(removed.key, removed.has_leaf);
        }
        slot.1.as_mut().unwrap().has_leaf = removed.has_leaf;
        if let (Some(p), Some(idx)) = (removed.parent, removed.index) {
            self.undo_attach(removed.key, (p, idx), walk);
            if let Some(ep) = removed.parent_epoch {
                self.node_mut(p).epoch = ep;
            }
        }
        self.bump_natural_gen();
    }
}

pub(crate) struct NodeFieldsSnapshot {
    style: alloc::rc::Rc<BoxStyle>,
    text_style: alloc::rc::Rc<TextStyle>,
    text: Option<alloc::rc::Rc<StoredText>>,
    refusal: Option<LayoutRefusal>,
    paragraph_limit: Option<core::num::NonZeroU32>,
    epoch: Epoch,
    style_epoch: Epoch,
    has_leaf: bool,
    pub(crate) parent_epoch: Option<(NodeKey, Epoch)>,
}

impl RemovedNode {
    /// Whether `orphan_children` has taken every child.
    pub(crate) fn orphaned(&self) -> bool {
        self.child_epochs.len() == self.node.children.len()
    }
}

pub(crate) struct RemovedNode {
    pub(crate) key: NodeKey,
    pub(crate) parent: Option<NodeKey>,
    parent_epoch: Option<Epoch>,
    pub(crate) index: Option<usize>,
    node: Box<TreeNode>,
    child_epochs: Vec<(NodeKey, Epoch, order::Ordinal)>,
    has_leaf: bool,
}
