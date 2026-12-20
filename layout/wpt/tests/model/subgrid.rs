use super::*;
use exact_layout_grid::{project_subgrid_axis, GridPlacement};

mod standalone;

#[derive(Clone, Copy)]
pub(super) struct SharedTracks {
    axes: [bool; 2],
    normal_gap: [bool; 2],
}

pub(super) fn shared_tracks(
    rules: &BTreeMap<String, String>,
    grid_item: bool,
) -> Result<Option<SharedTracks>, String> {
    let get = |key: &str| rules.get(key).map(String::as_str);
    match ["grid-template-columns", "grid-template-rows"].map(|key| get(key) == Some("subgrid")) {
        [false, false] => Ok(None),
        axes if grid_item => Ok(Some(SharedTracks {
            axes,
            normal_gap: ["column-gap", "row-gap"]
                .map(|key| matches!(get(key), None | Some("normal"))),
        })),
        _ => Err("subgrid axes".into()),
    }
}

fn pixels(value: LengthValue) -> Result<LayoutUnit, String> {
    match value {
        LengthValue::Px(px) => {
            LayoutUnit::from_f32(px, Rounding::Trunc).map_err(|_| "subgrid length".into())
        }
        _ => Err("subgrid length".into()),
    }
}

type Lines = [[i64; 2]; 2];

fn pin(style: &mut BoxStyle, lines: Lines) {
    style.grid_item.placement = lines.map(|pair| pair.map(|n| GridLine::Line(n as i32 + 1)));
}

fn named(lines: &[String; 2]) -> bool {
    lines
        .iter()
        .flat_map(|v| v.split_ascii_whitespace())
        .any(|t| !matches!(t, "auto" | "span") && t.parse::<i32>().is_err())
}

struct Area {
    lines: Lines,
    edges: [LayoutUnit; 4],
    gap: [LayoutUnit; 2],
    writing: Writing,
}

impl Area {
    fn new(
        lines: Lines,
        style: &BoxStyle,
        shared: SharedTracks,
        parent_gap: [LayoutUnit; 2],
    ) -> Result<Self, String> {
        let mut gap = parent_gap;
        for axis in 0..2 {
            if !shared.normal_gap[axis] {
                gap[axis] = pixels(style.gap[axis])?;
            }
        }
        let b = style.border;
        let mut edges = [b.top, b.right, b.bottom, b.left];
        for (side, edge) in edges.iter_mut().enumerate() {
            *edge = *edge + pixels(style.margin[side])? + pixels(style.padding[side])?;
        }
        Ok(Self {
            lines,
            edges,
            gap,
            writing: style.writing,
        })
    }

    fn automatic(&self, outer: &BoxStyle, axis: usize) -> Result<bool, String> {
        let [first, last] = self.lines[axis];
        let explicit = [&outer.grid.columns, &outer.grid.rows][axis];
        let implicit = &outer.grid_container.auto_tracks[axis];
        let span = explicit
            .iter()
            .chain(implicit.iter().cycle())
            .chain(std::iter::repeat(&GridTrackSize::Auto))
            .skip(first as usize)
            .take((last - first) as usize);
        let delta = self.gap[axis] - pixels(outer.gap[axis])?;
        if span.clone().all(|t| *t == GridTrackSize::Auto) {
            // Negative gutter adjustments can change a track's minimum.
            if last - first > 1 && delta < LayoutUnit::ZERO {
                return Err("subgrid contribution".into());
            }
            return Ok(true);
        }
        let edges = outer
            .writing
            .logical_sides(axis)
            .map(|side| self.edges[side]);
        for (i, track) in span.enumerate() {
            // A fixed track can be narrower than the outer margin. The
            // wrapper's minimum must not transfer that deficit to an auto track.
            let GridTrackSize::Length(width) = track else {
                return Err("subgrid tracks".into());
            };
            let local = [i as i64, i as i64 + 1];
            let (_, [start, end]) =
                project_subgrid_axis(self.lines[axis], local, false, edges, delta)
                    .ok_or("subgrid projection")?;
            if pixels(*width)? < start + end {
                return Err("subgrid edges".into());
            }
        }
        Ok(false)
    }

    // Empty edge tracks can need hypothetical items. For content-sized
    // tracks, require a real contribution at each edge and a single
    // track per item after descending through the nested subgrids.
    fn contributions(
        &self,
        outer: &BoxStyle,
        placement: &GridPlacement,
        shared: &BTreeMap<NodeKey, SharedTracks>,
    ) -> Result<(), String> {
        for axis in 0..2 {
            if !self.automatic(outer, axis)? {
                continue;
            }
            let [first, last] = self.lines[axis];
            let mut start = false;
            let mut end = false;
            for (key, lines) in placement.areas().ok_or("subgrid placement")? {
                let [a, b] = lines[axis];
                start |= a == 0;
                end |= b == last - first;
                if b - a != 1 && !shared.contains_key(&key) {
                    return Err("subgrid contribution".into());
                }
            }
            if !start || !end {
                return Err("subgrid contribution".into());
            }
        }
        Ok(())
    }

    fn project(
        &self,
        lines: &mut Lines,
        item: &mut BoxStyle,
        root: Writing,
        gap: [LayoutUnit; 2],
    ) -> Result<(), String> {
        for axis in 0..2 {
            let sides = root.logical_sides(axis);
            let (projected, margins) = project_subgrid_axis(
                self.lines[axis],
                lines[axis],
                sides != self.writing.logical_sides(axis),
                sides.map(|side| self.edges[side]),
                self.gap[axis] - gap[axis],
            )
            .ok_or("subgrid projection")?;
            lines[axis] = projected;
            for (side, extra) in sides.into_iter().zip(margins) {
                let margin = pixels(item.margin[side])? + extra;
                item.margin[side] = LengthValue::Px(margin.to_f64() as f32);
            }
        }
        Ok(())
    }
}

fn container(style: &BoxStyle) -> bool {
    let grid = &style.grid_container;
    grid.auto_repeat.iter().all(Option::is_none)
        && grid.align_items == GridAlignment::Standard(AlignSelf::Normal)
        && grid.justify_items == GridAlignment::Standard(AlignSelf::Normal)
        && style.align_items == AlignItems::Normal
        && style.overflow == [Overflow::Visible; 2]
}

fn item(style: &BoxStyle) -> bool {
    matches!(style.display, Display::Block | Display::Grid)
        && !style.leaf_sizing.is_replaced()
        && !style.establishes_columns()
        && style.position == Position::Static
        && style.aspect_ratio.is_none()
        && style.min_size == [LengthValue::Auto; 2]
        && style.max_size == [LengthValue::Auto; 2]
        && style
            .size
            .iter()
            .all(|v| matches!(v, LengthValue::Auto | LengthValue::Px(_)))
        && style
            .padding
            .into_iter()
            .chain(style.margin)
            .all(LengthValue::is_nonneg_finite_px)
}

// A reversed subgrid swaps the meaning of start and end. An orthogonal
// line supplies its own baseline, independent of those fallback edges.
fn reverse_inline(
    tree: &SimpleTree,
    key: NodeKey,
    style: &mut BoxStyle,
    root: Writing,
) -> Result<(), String> {
    use AlignSelf::*;
    let orthogonal = style.writing.mode.is_vertical() != root.mode.is_vertical();
    let GridAlignment::Standard(align) = style.grid_item.justify_self else {
        return Err("subgrid direction".into());
    };
    let inline_size = style.size[usize::from(orthogonal)];
    let has_line = || {
        style.display == Display::Block
            && style.overflow == [Overflow::Visible; 2]
            && tree
                .children(key)
                .iter()
                .any(|&k| tree.style(k).display == Display::InlineBlock)
    };
    let resolved = match align {
        Auto | Normal | Stretch if matches!(inline_size, LengthValue::Px(_)) => End,
        Start | FlexStart => End,
        End | FlexEnd => Start,
        Baseline | LastBaseline if orthogonal && has_line() => align,
        _ => return Err("subgrid direction".into()),
    };
    style.grid_item.justify_self = GridAlignment::Standard(resolved);
    Ok(())
}

struct Projection<'a> {
    elements: BTreeMap<NodeKey, &'a Resolved>,
    shared: BTreeMap<NodeKey, SharedTracks>,
    budget: Budget,
}

impl Projection<'_> {
    fn placed(
        &mut self,
        tree: &SimpleTree,
        node: NodeKey,
        tracks: [usize; 2],
        local: bool,
    ) -> Result<GridPlacement, String> {
        for child in tree.children(node) {
            let element = self.elements.get(child).ok_or("subgrid child")?;
            if local && element.grid_placement_raw.iter().any(named) {
                return Err("subgrid line name".into());
            }
        }
        self.place(tree, node, tracks)
    }

    fn place(
        &mut self,
        tree: &SimpleTree,
        node: NodeKey,
        tracks: [usize; 2],
    ) -> Result<GridPlacement, String> {
        let mut placement = GridPlacement::new(tree, node, tracks, BoxChildren::new)
            .map_err(|_| "subgrid placement")?;
        loop {
            if !self.budget.charge(1) {
                return Err("subgrid work".into());
            }
            if placement.step(tree).map_err(|_| "subgrid placement")? {
                return Ok(placement);
            }
        }
    }

    fn project_grid(
        &mut self,
        tree: &mut SimpleTree,
        root: NodeKey,
        exports: bool,
    ) -> Result<(), String> {
        let outer = tree.style(root);
        // Distributed space is part of the used gap only after track sizing.
        if !container(outer)
            || !grid(outer.display)
            || matches!(
                outer.align_content,
                AlignContent::SpaceAround | AlignContent::SpaceBetween | AlignContent::SpaceEvenly
            )
            || matches!(
                outer.justify_content,
                JustifyContent::SpaceAround
                    | JustifyContent::SpaceBetween
                    | JustifyContent::SpaceEvenly
            )
        {
            return Err("subgrid container".into());
        }
        let writing = outer.writing;
        let root_gap = [pixels(outer.gap[0])?, pixels(outer.gap[1])?];
        let explicit = [outer.grid.columns.len(), outer.grid.rows.len()];
        let mut pending = vec![(root, explicit, None::<Area>)];
        while let Some((node, tracks, parent)) = pending.pop() {
            let placement = self.placed(tree, node, tracks, parent.is_some())?;
            let mut items = placement.areas().ok_or("subgrid placement")?.peekable();
            if exports && parent.is_some() && items.peek().is_none() {
                return Err("subgrid baseline".into());
            }
            let has_peers = tree.children(node).len() > 1;
            let mut insertion = 0;
            if let Some(area) = &parent {
                area.contributions(tree.style(root), &placement, &self.shared)?;
                insertion = tree
                    .children(root)
                    .iter()
                    .position(|&k| k == node)
                    .ok_or("subgrid parent")?;
            }
            // Freeze the local placements before promoting any item. Otherwise
            // the promoted siblings would occupy cells in the next auto pass.
            for (key, mut lines) in items {
                if !tree.contains(key) || tree.parent(key) != Some(node) {
                    return Err("subgrid child".into());
                }
                let mut style = tree.style(key).clone();
                if !item(&style) {
                    return Err("subgrid item".into());
                }
                if let Some(area) = &parent {
                    area.project(&mut lines, &mut style, writing, root_gap)?;
                    if area.writing.direction != writing.direction
                        && !self.shared.contains_key(&key)
                    {
                        reverse_inline(tree, key, &mut style, writing)?;
                    }
                    style.order = tree.style(node).order;
                    tree.reparent(key, root, insertion);
                    insertion += 1;
                } else if lines.iter().any(|pair| pair[0] < 0) {
                    return Err("subgrid implicit track".into());
                }
                pin(&mut style, lines);
                if let Some(axes) = self.shared.remove(&key) {
                    if !container(&style)
                        || style.writing.mode != writing.mode
                        || style.size != [LengthValue::Auto; 2]
                    {
                        return Err("subgrid container".into());
                    }
                    let inherited = parent.as_ref().map_or(root_gap, |p| p.gap);
                    let area = Area::new(lines, &style, axes, inherited)?;
                    let counts = lines.map(|[start, end]| (end - start) as usize);
                    // Outside the grid, a baseline can depend on the order
                    // of whole subgrid areas, even where their cells are empty.
                    if exports
                        && counts != [1, 1]
                        && (has_peers || style.writing.direction != writing.direction)
                    {
                        return Err("subgrid baseline".into());
                    }
                    pending.push((key, counts, Some(area)));
                    style.grid_container.projected_subgrid = true;
                    style.grid_item.justify_self = GridAlignment::Standard(AlignSelf::Stretch);
                    style.grid_item.align_self = GridAlignment::Standard(AlignSelf::Stretch);
                }
                tree.set_style(key, style);
            }
        }
        Ok(())
    }
}

pub(super) fn apply(
    doc: &Document<'_>,
    styles: &[Resolved],
    nodes: &[NodeKey],
    tree: &mut SimpleTree,
) -> Result<(), String> {
    if !styles.iter().any(|s| s.subgrid.is_some()) {
        return Ok(());
    }
    // The additional margins below belong only to track sizing and placement.
    // A CSSOM margin read must see the author's original value.
    if !doc.actions.is_empty()
        || !doc.stable_when_logging()
        || !crate::compare::only_subtree_geometry(doc, |_, _| true, |_| true)
    {
        return Err("subgrid checks".into());
    }
    if styles.iter().any(|s| s.positioned) {
        return Err("subgrid child".into());
    }
    let elements: BTreeMap<_, _> = nodes.iter().copied().zip(styles).collect();
    let mut roots = BTreeMap::new();
    let mut owner: Vec<_> = (0..styles.len()).collect();
    let mut shared = BTreeMap::new();
    for (i, style) in styles.iter().enumerate() {
        let Some(tracks) = style.subgrid else {
            continue;
        };
        let parent = doc.elements[i].parent.ok_or("subgrid parent")?;
        if style.hidden
            || !tree.contains(nodes[i])
            || style.grid_areas.is_some()
            || tree.parent(nodes[i]) != Some(nodes[parent])
        {
            return Err("subgrid parent".into());
        }
        shared.insert(nodes[i], tracks);
        owner[i] = owner[parent];
        *roots.entry(owner[i]).or_insert(false) |= tracks.axes != [true; 2];
    }
    let mut projection = Projection {
        elements,
        shared,
        budget: Budget::new(65_536),
    };
    for (root, standalone) in roots {
        let body_child = doc.elements[root]
            .parent
            .is_some_and(|i| doc.elements[i].name == "body");
        if standalone {
            if !body_child || styles[root].display != Display::InlineGrid {
                return Err("subgrid axes".into());
            }
            projection.standalone(tree, nodes[root])?;
            continue;
        }
        let exports = !body_child || styles[root].display == Display::InlineGrid;
        projection.project_grid(tree, nodes[root], exports)?;
    }
    if !projection.shared.is_empty() {
        return Err("subgrid parent".into());
    }
    Ok(())
}
