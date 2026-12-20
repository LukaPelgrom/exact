use super::*;

fn simple_grid(style: &BoxStyle) -> bool {
    let grid = &style.grid_container;
    style.writing == Writing::default()
        && style.size[1] == LengthValue::Auto
        && style.min_size == [LengthValue::Auto; 2]
        && style.max_size == [LengthValue::Auto; 2]
        && style.aspect_ratio.is_none()
        && style.overflow == [Overflow::Visible; 2]
        && style.gap == [LengthValue::Px(0.); 2]
        && style.justify_content == JustifyContent::Normal
        && style.align_content == AlignContent::Normal
        && grid.justify_items == GridAlignment::Standard(AlignSelf::Normal)
        && grid.auto_flow == GridAutoFlow::default()
        && grid.auto_repeat.iter().all(Option::is_none)
        && grid.auto_tracks.iter().all(Vec::is_empty)
}

fn intrinsic_grid(style: &BoxStyle) -> bool {
    style.size[0] == LengthValue::Auto && simple_grid(style)
}

fn word(tree: &SimpleTree, key: NodeKey, group: NodeKey) -> Result<(), String> {
    let style = tree.text_style(key);
    let text = tree.text(key);
    // Ahem has no line gap. With one em per line, rounding the ascent
    // cancels for equal sizes. Mixed sizes need integral ascents.
    let integral_ascent = |node| {
        let font = &tree.text_style(node).font;
        crate::ahem::line_metrics(font.font.at_size(font.size))
            .ascent
            .fract()
            == 0.
    };
    if !tree.children(key).is_empty()
        || text.is_empty()
        || !text.bytes().all(|c| c.is_ascii_alphanumeric())
        || style.font.size.fract() != 0.
        || style.line_height != Some(parity::unit(style.font.size))
        || (style.font.size != tree.text_style(group).font.size
            && (!integral_ascent(group) || !integral_ascent(key)))
        || style.word_break != WordBreak::Normal
        || style.overflow_wrap != OverflowWrap::Normal
    {
        return Err("subgrid text".into());
    }
    Ok(())
}

impl Projection<'_> {
    fn word_grid(&self, tree: &SimpleTree, key: NodeKey, group: NodeKey) -> Result<(), String> {
        let [child] = tree.children(key) else {
            return Err("subgrid contribution".into());
        };
        if self.elements.contains_key(child) {
            return Err("subgrid contribution".into());
        }
        let style = tree.style(key);
        if !matches!(style.grid.rows.as_slice(), [] | [GridTrackSize::Auto])
            || style.border.top + style.border.bottom != LayoutUnit::ZERO
            || [0, 2].iter().any(|&i| {
                style.margin[i] != LengthValue::Px(0.) || style.padding[i] != LengthValue::Px(0.)
            })
        {
            return Err("subgrid row sizing".into());
        }
        word(tree, *child, group)
    }

    // A sole edge-free item that covers the grid has the same row
    // coordinates as its parent. Resolve names at the row definition.
    fn inherit_rows(
        &self,
        tree: &mut SimpleTree,
        key: NodeKey,
        source: NodeKey,
        area: &Area,
        style: &mut BoxStyle,
    ) -> Result<(), String> {
        let parent = tree.parent(key).ok_or("subgrid parent")?;
        let grid = &tree.style(parent).grid;
        if tree.children(parent).len() != 1
            || area.edges != [LayoutUnit::ZERO; 4]
            || area.lines != [[0, grid.columns.len() as i64], [0, grid.rows.len() as i64]]
            || grid.rows.iter().any(|t| {
                !matches!(
                    t,
                    GridTrackSize::Auto
                        | GridTrackSize::MinContent
                        | GridTrackSize::Length(LengthValue::Px(_))
                )
            })
        {
            return Err("subgrid inheritance".into());
        }
        style.grid.rows.clone_from(&grid.rows);
        style.grid_item.align_self = GridAlignment::Standard(AlignSelf::Stretch);
        let names = self.elements.get(&source).ok_or("subgrid parent")?;
        for child in tree.children(key).to_vec() {
            let spec = self.elements.get(&child).ok_or("subgrid child")?;
            let mut cell = tree.style(child).clone();
            cell.grid_item.placement[1] = spec.grid_placement(names, &style.grid)?[1];
            tree.set_style(child, cell);
        }
        Ok(())
    }

    pub(super) fn standalone(
        &mut self,
        tree: &mut SimpleTree,
        root: NodeKey,
    ) -> Result<(), String> {
        if tree.style(root).float != FloatSide::None {
            return Err("subgrid container".into());
        }
        let mut next = Some((root, root));
        let mut peers = None;
        while let Some((node, row_source)) = next.take() {
            let style = tree.style(node);
            let count = style.grid.columns.len();
            if !intrinsic_grid(style) || count == 0 {
                return Err("subgrid container".into());
            }
            for key in tree.children(node) {
                let spec = self.elements.get(key).ok_or("subgrid child")?;
                if node != root && named(&spec.grid_placement_raw[0]) {
                    return Err("subgrid line name".into());
                }
            }
            let placement = self.place(tree, node, [count, style.grid.rows.len()])?;
            let items = placement.areas().ok_or("subgrid placement")?;
            if node != row_source
                && placement
                    .areas()
                    .ok_or("subgrid placement")?
                    .any(|(_, [_, [a, b]])| a < 0 || b > style.grid.rows.len() as i64)
            {
                return Err("subgrid inheritance".into());
            }
            if tree.children(node).iter().any(|key| {
                self.shared
                    .get(key)
                    .is_some_and(|s| s.axes == [false, true])
            }) {
                return self.rows(tree, node, &placement, peers.as_ref());
            }
            if style.grid.columns.iter().any(|t| *t != GridTrackSize::Auto) {
                return Err("subgrid tracks".into());
            }
            if tree.children(node).is_empty() {
                return Err("subgrid contribution".into());
            }
            let mut word_cells = false;
            let mut uses_interior = false;
            for (key, lines) in items {
                let columns = lines[0];
                let mut child = tree.style(key).clone();
                if !item(&child) || columns[0] < 0 || columns[1] > count as i64 {
                    return Err("subgrid axes".into());
                }
                let Some(shared) = self.shared.remove(&key) else {
                    if child.display != Display::Block || child.writing != Writing::default() {
                        return Err("subgrid child".into());
                    }
                    uses_interior |= columns != [0, count as i64];
                    word(tree, key, node)?;
                    continue;
                };
                if !shared.axes[0] || !intrinsic_grid(&child) {
                    return Err("subgrid axes".into());
                }
                let tracks = (columns[1] - columns[0]) as usize;
                child.grid.columns = vec![GridTrackSize::Auto; tracks];
                if shared.axes[1] {
                    let area = Area::new(lines, &child, shared, [LayoutUnit::ZERO; 2])?;
                    self.inherit_rows(tree, key, row_source, &area, &mut child)?;
                    next = Some((key, row_source));
                } else if tracks == 1
                    && tree
                        .children(key)
                        .iter()
                        .any(|k| !self.elements.contains_key(k))
                {
                    self.word_grid(tree, key, node)?;
                    word_cells = true;
                } else if tracks != count || next.replace((key, key)).is_some() {
                    return Err("subgrid contribution".into());
                }
                child.grid_item.justify_self = GridAlignment::Standard(AlignSelf::Stretch);
                tree.set_style(key, child);
            }
            if word_cells && next.is_some() {
                return Err("subgrid contribution".into());
            }
            if uses_interior {
                let (owner, _) = next.ok_or("subgrid contribution")?;
                if peers.is_some() {
                    return Err("subgrid contribution".into());
                }
                peers = Some(PeerRow::new(tree, node, owner, &placement)?);
            }
        }
        if peers.is_some() {
            return Err("subgrid contribution".into());
        }
        Ok(())
    }
}

// Each row subgrid occupies a separate column. Its standalone columns can
// subdivide that column without changing any other item's inline area.
fn subdivision(
    outer: &GridTrackSize,
    grid: &BoxStyle,
    edges: [LayoutUnit; 4],
) -> Result<Vec<GridTrackSize>, String> {
    use GridTrackSize::{Auto, Length};
    let columns = &grid.grid.columns;
    if grid.size[0] != LengthValue::Auto
        && (*outer != Auto || !columns.is_empty() || edges[1] + edges[3] != LayoutUnit::ZERO)
    {
        return Err("subgrid width".into());
    }
    if *outer == Auto && columns.iter().all(|t| *t == Auto) {
        return Ok(vec![Auto; columns.len().max(1)]);
    }
    if let Length(width) = outer {
        let mut remaining = pixels(*width)?;
        if edges[1] != LayoutUnit::ZERO || edges[3] != LayoutUnit::ZERO {
            return Err("subgrid edges".into());
        }
        for track in columns {
            let Length(px) = track else {
                return Err("subgrid tracks".into());
            };
            remaining = remaining - pixels(*px)?;
        }
        if !columns.is_empty() && remaining == LayoutUnit::ZERO {
            return Ok(columns.clone());
        }
    }
    Err("subgrid tracks".into())
}

impl Projection<'_> {
    fn rows(
        &mut self,
        tree: &mut SimpleTree,
        node: NodeKey,
        placement: &GridPlacement,
        peers: Option<&PeerRow>,
    ) -> Result<(), String> {
        let mut parent = tree.style(node).clone();
        let mut items: Vec<_> = placement.areas().ok_or("subgrid placement")?.collect();
        items.sort_unstable_by_key(|(_, lines)| lines[0][0]);
        let original = std::mem::take(&mut parent.grid.columns);
        if items.len() != original.len() {
            return Err("subgrid contribution".into());
        }
        let root = if let Some(peers) = peers {
            let rows = items
                .iter()
                .map(|(_, lines)| lines[1][1])
                .fold(parent.grid.rows.len() as i64, i64::max);
            peers.expand(tree, node, &mut parent, rows as usize)?;
            peers.grid
        } else {
            node
        };
        for (i, (key, mut lines)) in items.into_iter().enumerate() {
            if lines[0] != [i as i64, i as i64 + 1]
                || lines[1][0] < 0
                || tree.parent(key) != Some(node)
            {
                return Err("subgrid placement".into());
            }
            let mut style = tree.style(key).clone();
            if !item(&style) || style.writing != parent.writing {
                return Err("subgrid item".into());
            }
            if let Some(peers) = peers {
                if !self.shared.contains_key(&key) {
                    return Err("subgrid contribution".into());
                }
                lines[1] = lines[1].map(|line| line + peers.row);
                tree.reparent(key, root, tree.children(root).len());
            }
            let start = parent.grid.columns.len() as i64;
            if let Some(shared) = self.shared.remove(&key) {
                if shared.axes != [false, true] || !simple_grid(&style) {
                    return Err("subgrid axes".into());
                }
                if !matches!(
                    style.grid_item.justify_self,
                    GridAlignment::Standard(
                        AlignSelf::Auto | AlignSelf::Normal | AlignSelf::Stretch
                    )
                ) {
                    return Err("subgrid stretch".into());
                }
                let mut area = Area::new(lines, &style, shared, [LayoutUnit::ZERO; 2])?;
                // Only the first shared row has content. Edges on an empty
                // final row would need a separate hypothetical contribution.
                if area.edges[0] + area.edges[2] != LayoutUnit::ZERO {
                    if lines[1][1] - lines[1][0] > 1 {
                        return Err("subgrid edges".into());
                    }
                    area.automatic(&parent, 1)?;
                }
                let columns = subdivision(&original[i], &style, area.edges)?;
                if parent.grid.columns.len() + columns.len() > exact_layout_grid::MAX_GRID_TRACKS {
                    return Err("subgrid tracks".into());
                }
                parent.grid.columns.extend(columns);
                lines[0] = [start, parent.grid.columns.len() as i64];
                area.lines = lines;
                self.share_row_baselines(tree, key, root, &area)?;
                style.grid = GridStyle::default();
                style.grid_container.projected_subgrid = true;
                style.grid_item.align_self = GridAlignment::Standard(AlignSelf::Stretch);
            } else {
                if style.display != Display::Block {
                    return Err("subgrid child".into());
                }
                word(tree, key, node)?;
                parent.grid.columns.push(original[i].clone());
                lines[0] = [start, start + 1];
            }
            pin(&mut style, lines);
            tree.set_style(key, style);
            if let Some(peers) = peers {
                let (peer, [_, row]) = peers.words[i];
                let mut word = tree.style(peer).clone();
                pin(&mut word, [lines[0], row]);
                tree.set_style(peer, word);
            }
        }
        tree.set_style(root, parent);
        Ok(())
    }

    fn share_row_baselines(
        &mut self,
        tree: &mut SimpleTree,
        grid: NodeKey,
        root: NodeKey,
        area: &Area,
    ) -> Result<(), String> {
        let parent = tree.style(grid);
        let align = parent.grid_container.align_items;
        let width = parent.size[0];
        let rows = area.lines[1];
        let tracks = [parent.grid.columns.len(), (rows[1] - rows[0]) as usize];
        let placement = if width == LengthValue::Auto {
            self.placed(tree, grid, tracks, true)?
        } else {
            self.word_grid(tree, grid, root)?;
            self.place(tree, grid, tracks)?
        };
        let mut items: Vec<_> = placement.areas().ok_or("subgrid placement")?.collect();
        items.sort_unstable_by_key(|(_, lines)| lines[0][0]);
        if items.len() != tracks[0].max(1) {
            return Err("subgrid contribution".into());
        }
        for (i, (key, mut lines)) in items.into_iter().enumerate() {
            let mut child = tree.style(key).clone();
            if lines[0] != [i as i64, i as i64 + 1]
                || lines[1] != [0, 1]
                || !item(&child)
                || child.writing != area.writing
                || tree.parent(key) != Some(grid)
            {
                return Err("subgrid item".into());
            }
            if width != LengthValue::Auto {
                // The anonymous item's unbreakable text may overflow its
                // standalone column. Only the declared width sizes the parent.
                child.size[0] = width;
            } else if let Some(shared) = self.shared.remove(&key) {
                if shared.axes != [true, false] || !intrinsic_grid(&child) {
                    return Err("subgrid axes".into());
                }
                self.word_grid(tree, key, root)?;
                child.grid.columns = vec![GridTrackSize::Auto];
                child.grid_item.justify_self = GridAlignment::Standard(AlignSelf::Stretch);
            } else if child.display != Display::Block {
                return Err("subgrid child".into());
            } else {
                word(tree, key, root)?;
            }
            if child.grid_item.align_self == GridAlignment::default() {
                child.grid_item.align_self = align;
            }
            area.project(&mut lines, &mut child, area.writing, [LayoutUnit::ZERO; 2])?;
            pin(&mut child, lines);
            tree.reparent(key, root, tree.children(root).len());
            tree.set_style(key, child);
        }
        Ok(())
    }
}

// Words in an earlier row use the boundaries between whole column
// groups. Pin each word to its group's span in the final placement.
struct PeerRow {
    grid: NodeKey,
    row: i64,
    words: Vec<(NodeKey, Lines)>,
}

fn content_row(track: &GridTrackSize) -> bool {
    matches!(track, GridTrackSize::Auto | GridTrackSize::MinContent)
}

impl PeerRow {
    fn new(
        tree: &SimpleTree,
        grid: NodeKey,
        owner: NodeKey,
        placement: &GridPlacement,
    ) -> Result<Self, String> {
        let tracks = &tree.style(grid).grid;
        let mut words = Vec::new();
        let mut span = None;
        for (key, lines) in placement.areas().ok_or("subgrid placement")? {
            if key == owner {
                span = Some(lines[1]);
            } else {
                words.push((key, lines));
            }
        }
        let [row, end] = span.ok_or("subgrid contribution")?;
        words.sort_unstable_by_key(|(_, lines)| lines[0][0]);
        if row < 1
            || end != row + 1
            || !tracks.rows.get(row as usize).is_some_and(content_row)
            || words.len() != tracks.columns.len()
            || words
                .iter()
                .enumerate()
                .any(|(i, (_, lines))| *lines != [[i as i64, i as i64 + 1], [row - 1, row]])
        {
            return Err("subgrid contribution".into());
        }
        Ok(Self { grid, row, words })
    }

    // The intervening grids each have one occupied row. With no gaps
    // or edges their empty content tracks collapse to zero. Replace the
    // occupied row with the innermost rows and retain every wrapper box.
    fn expand(
        &self,
        tree: &mut SimpleTree,
        node: NodeKey,
        inner: &mut BoxStyle,
        rows: usize,
    ) -> Result<(), String> {
        let mut outer = tree.style(self.grid).clone();
        if self.words.len() != tree.style(node).grid.columns.len()
            || rows == 0
            || outer.grid.rows.len() - 1 + rows > exact_layout_grid::MAX_GRID_TRACKS
        {
            return Err("subgrid contribution".into());
        }
        let start = self.row as usize;
        // Placement can extend the span past the explicit rows. Implicit
        // rows are automatic because simple_grid excludes custom patterns.
        inner.grid.rows.resize(rows, GridTrackSize::Auto);
        outer
            .grid
            .rows
            .splice(start..=start, std::mem::take(&mut inner.grid.rows));
        outer.grid.columns.clear();
        let mut key = node;
        while key != self.grid {
            let parent = tree.parent(key).ok_or("subgrid parent")?;
            let mut style = tree.style(key).clone();
            if style.margin != [LengthValue::Px(0.); 4]
                || style.padding != [LengthValue::Px(0.); 4]
                || style.border != Default::default()
                || (key != node && !style.grid.rows.iter().all(content_row))
            {
                return Err("subgrid contribution".into());
            }
            if parent != self.grid {
                if tree.children(parent) != [key] {
                    return Err("subgrid contribution".into());
                }
                tree.reparent(key, self.grid, tree.children(self.grid).len());
            }
            style.grid = GridStyle::default();
            style.grid_container.projected_subgrid = true;
            style.grid_item.align_self = GridAlignment::Standard(AlignSelf::Stretch);
            style.grid_item.placement = [
                [GridLine::Line(1), GridLine::Line(-1)],
                [start, start + rows].map(|n| GridLine::Line(n as i32 + 1)),
            ];
            tree.set_style(key, style);
            key = parent;
        }
        *inner = outer;
        Ok(())
    }
}
