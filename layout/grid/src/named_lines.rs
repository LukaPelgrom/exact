#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use alloc::collections::BTreeMap;
use exact_layout::GridLine;

#[derive(Clone, Debug)]
enum LineList {
    One(i32),
    Many(Vec<i32>),
}

impl LineList {
    #[inline]
    fn as_slice(&self) -> &[i32] {
        match self {
            Self::One(n) => core::slice::from_ref(n),
            Self::Many(v) => v.as_slice(),
        }
    }

    #[inline]
    fn push_dedup(&mut self, line: i32) {
        match self {
            Self::One(first) if *first == line => {}
            Self::One(first) => *self = Self::Many(vec![*first, line]),
            Self::Many(v) if v.last().copied() != Some(line) => v.push(line),
            Self::Many(_) => {}
        }
    }

    fn as_vec_mut(&mut self) -> &mut Vec<i32> {
        if let Self::One(first) = *self {
            *self = Self::Many(vec![first]);
        }
        let Self::Many(v) = self else {
            unreachable!();
        };
        v
    }
}

/// Named lines in an explicit track list, supporting multi-occurrence names,
/// negative indices, `span <n> <ident>`, and implicit unknown-line fallback
/// (CSS Grid 2 §8.3.1).
#[derive(Clone, Debug, Default)]
pub struct GridLineNames {
    lines: BTreeMap<String, LineList>,
    explicit_tracks: i32,
}

impl GridLineNames {
    pub fn with_explicit_tracks(mut self, tracks: usize) -> Self {
        self.explicit_tracks = i32::try_from(tracks).unwrap_or(i32::MAX);
        self
    }

    pub fn set_explicit_tracks(&mut self, tracks: usize) {
        self.explicit_tracks = i32::try_from(tracks).unwrap_or(i32::MAX);
    }

    #[inline]
    pub fn split_template(template: &str) -> Result<(String, Self), &'static str> {
        Self::split(template, None)
    }

    /// Strip names from a track list while retaining its repeat functions.
    /// Number lines before auto-fit collapses empty tracks (CSS Grid 2 §7.2.3).
    pub fn split_repeated_template(
        template: &str,
        repetitions: usize,
    ) -> Result<(String, Self), &'static str> {
        Self::split(template, Some(repetitions))
    }

    fn split(template: &str, repetitions: Option<usize>) -> Result<(String, Self), &'static str> {
        let mut names = Self::default();
        let mut tracks = String::with_capacity(template.len());
        let mut rest = template.trim();
        let mut previous_group = false;
        let mut automatic = repetitions;
        while let Some(first) = rest.chars().next() {
            if first == '[' {
                if previous_group {
                    return Err("grid-line");
                }
                previous_group = true;
                let (group, tail) = rest[1..].split_once(']').ok_or("grid-line")?;
                let line = names.explicit_tracks + 1;
                for name in group.split_ascii_whitespace() {
                    if !valid_name(name) {
                        return Err("grid-line");
                    }
                    names.push_line(name, line);
                }
                rest = tail.trim_start();
                continue;
            }
            previous_group = false;
            let mut parens = 0usize;
            let mut end = rest.len();
            for (at, ch) in rest.char_indices() {
                match ch {
                    '(' => parens += 1,
                    ')' => parens = parens.checked_sub(1).ok_or("grid-line")?,
                    '[' | ']' if parens != 0 && repetitions.is_none() => return Err("grid-line"),
                    '[' | '\t' | '\n' | '\r' | '\u{c}' | ' ' if parens == 0 => {
                        end = at;
                        break;
                    }
                    ']' if parens == 0 => return Err("grid-line"),
                    _ => (),
                }
            }
            if parens != 0 {
                return Err("grid-line");
            }
            let token = &rest[..end];
            if !tracks.is_empty() {
                tracks.push(' ');
            }
            if let Some(repeat) = token.strip_prefix("repeat(") {
                let (count, list) = repeat
                    .strip_suffix(')')
                    .and_then(|s| s.split_once(','))
                    .ok_or("grid-line")?;
                let count = count.trim();
                let copies = match count {
                    "auto-fill" | "auto-fit" => automatic.take().ok_or("grid-line")?,
                    _ if repetitions.is_some() => {
                        count.parse::<usize>().map_err(|_| "grid-line")?
                    }
                    _ => return Err("grid-line"),
                };
                let (sizes, group) = Self::split_template(list)?;
                names.append_repeat(&group, copies)?;
                tracks.push_str("repeat(");
                tracks.push_str(count);
                tracks.push_str(", ");
                tracks.push_str(&sizes);
                tracks.push(')');
            } else {
                if matches!(token, "subgrid" | "none")
                    || token.contains(['[', ']'])
                    || names.explicit_tracks as usize >= crate::MAX_GRID_TRACKS
                {
                    return Err("grid-line");
                }
                names.explicit_tracks += 1;
                tracks.push_str(token);
            }
            rest = rest[end..].trim_start();
        }
        if tracks.is_empty() {
            return Err("grid-line");
        }
        Ok((tracks, names))
    }

    fn push_line(&mut self, name: &str, line: i32) {
        if let Some(entry) = self.lines.get_mut(name) {
            entry.push_dedup(line);
        } else {
            self.lines.insert(name.to_owned(), LineList::One(line));
        }
    }

    fn area_edge(&self, name: &str, end: bool) -> Option<GridLine> {
        if self.lines.is_empty() {
            return None;
        }
        let suffix = if end { "-end" } else { "-start" };
        let mut buf = [0; 128];
        let key = if let Some(bytes) = buf.get_mut(..name.len() + suffix.len()) {
            let (base, tail) = bytes.split_at_mut(name.len());
            base.copy_from_slice(name.as_bytes());
            tail.copy_from_slice(suffix.as_bytes());
            core::str::from_utf8(bytes).ok()?
        } else {
            &[name, suffix].concat()
        };
        self.named_lines(key).first().copied().map(GridLine::Line)
    }

    fn append_repeat(&mut self, group: &Self, copies: usize) -> Result<(), &'static str> {
        let room = crate::MAX_GRID_TRACKS - self.explicit_tracks as usize;
        if copies == 0 || copies > room / group.explicit_tracks as usize {
            return Err("grid-line");
        }
        let base = self.explicit_tracks;
        for (name, lines) in &group.lines {
            let slice = lines.as_slice();
            let total = copies.saturating_mul(slice.len());
            if total == 1 {
                self.push_line(name, base + slice[0]);
                continue;
            }
            let entry = match self.lines.get_mut(name.as_str()) {
                Some(existing) => existing.as_vec_mut(),
                None => self
                    .lines
                    .entry(name.clone())
                    .or_insert_with(|| LineList::Many(Vec::with_capacity(total)))
                    .as_vec_mut(),
            };
            entry.reserve(total);
            for i in 0..copies as i32 {
                let offset = base + i * group.explicit_tracks;
                for &line in slice {
                    let next = offset + line;
                    if entry.last() != Some(&next) {
                        entry.push(next);
                    }
                }
            }
        }
        self.explicit_tracks += copies as i32 * group.explicit_tracks;
        Ok(())
    }

    /// The implicit named lines of a `grid-template-areas` value, one quoted
    /// row a string (CSS Grid 2 §7.3.2): each area's `name-start` and
    /// `name-end` lines, for the block axis and the inline axis. Each named
    /// area is a rectangle; `.` cells are unnamed.
    #[inline]
    pub fn from_areas(rows: &[&str]) -> Result<[Self; 2], &'static str> {
        let mut width = None;
        let mut bounds: BTreeMap<&str, ([usize; 4], usize)> = BTreeMap::new();
        for (r, &row) in rows.iter().enumerate() {
            let mut cols = 0usize;
            for name in row.split_ascii_whitespace() {
                let c = cols;
                cols += 1;
                if name.bytes().all(|b| b == b'.') {
                    continue;
                }
                if !valid_name(name) {
                    return Err("grid-area");
                }
                let (b, count) = bounds.entry(name).or_insert(([r, r + 1, c, c + 1], 0));
                *b = [b[0].min(r), b[1].max(r + 1), b[2].min(c), b[3].max(c + 1)];
                *count += 1;
            }
            if cols == 0 || width.is_some_and(|w| w != cols) {
                return Err("grid-area");
            }
            width = Some(cols);
        }
        let width = width.ok_or("grid-area")?;
        let mut lines = [
            Self::default().with_explicit_tracks(rows.len()),
            Self::default().with_explicit_tracks(width),
        ];
        for (&name, &([r0, r1, c0, c1], count)) in &bounds {
            // Every cell holds at most one area name and all occurrences of `name`
            // lie inside its bounding box, so `count == (r1 - r0) * (c1 - c0)` holds
            // if and only if `name` fills its exact rectangle with no holes.
            let area = (r1 - r0).checked_mul(c1 - c0).ok_or("grid-area")?;
            if count != area {
                return Err("grid-area");
            }
            for (axis, [start, end]) in [[r0, r1], [c0, c1]].into_iter().enumerate() {
                for (suffix, at) in [("-start", start), ("-end", end)] {
                    let line = i32::try_from(at + 1).map_err(|_| "grid-area")?;
                    lines[axis]
                        .lines
                        .insert([name, suffix].concat(), LineList::One(line));
                }
            }
        }
        Ok(lines)
    }

    /// Adds another set's names in sorted line order, deduplicating coincident lines.
    #[inline]
    pub fn merge(&mut self, other: &Self) {
        self.explicit_tracks = self.explicit_tracks.max(other.explicit_tracks);
        for (name, other_lines) in &other.lines {
            let slice = other_lines.as_slice();
            if let Some(existing) = self.lines.get_mut(name.as_str()) {
                let v = existing.as_vec_mut();
                v.extend_from_slice(slice);
                v.sort_unstable();
                v.dedup();
            } else {
                self.lines.insert(name.clone(), other_lines.clone());
            }
        }
    }

    /// The rows and columns a `grid-template-areas` value gives the explicit
    /// grid (CSS Grid 2 §7.3.2), whether or not an item names an area.
    #[inline]
    pub fn area_tracks(rows: &[&str]) -> [usize; 2] {
        let columns = rows
            .first()
            .map_or(0, |row| row.split_ascii_whitespace().count());
        [rows.len(), columns]
    }

    fn named_lines(&self, name: &str) -> &[i32] {
        self.lines.get(name).map_or(&[], LineList::as_slice)
    }

    /// Resolve `<integer> <custom-ident>` (or bare `<custom-ident>` with `nth = 1`)
    /// per CSS Grid 2 §8.3.1, treating every implicit line outside the explicit grid
    /// as carrying every line name when `allow_unknown` is true.
    pub fn resolve_nth(
        &self,
        name: &str,
        nth: i32,
        explicit_tracks: i32,
        allow_unknown: bool,
    ) -> Result<GridLine, &'static str> {
        if nth == 0 {
            return Err("grid-line");
        }
        let list = self.named_lines(name);
        let n = nth.checked_abs().ok_or("grid-line")? as usize;
        if n <= list.len() {
            let index = if nth > 0 { n - 1 } else { list.len() - n };
            return Ok(GridLine::Line(list[index]));
        }
        if !allow_unknown {
            return Err("grid-line");
        }
        // From either end, the first implicit line is one past the
        // explicit line count. Preserve the sign for placement.
        let remaining = (n - list.len()) as i32;
        let line = explicit_tracks
            .max(self.explicit_tracks)
            .checked_add(1)
            .and_then(|end| end.checked_add(remaining))
            .ok_or("grid-line")?;
        Ok(GridLine::Line(if nth < 0 { -line } else { line }))
    }

    /// Resolve a `span <n> <ident>` edge given the definite opposite line (`anchor`),
    /// searching in direction `forward` (+1 for end edge from start, -1 for start edge from end).
    pub fn resolve_span_from(
        &self,
        anchor: i32,
        span_count: i32,
        name: &str,
        forward: bool,
        explicit_tracks: i32,
    ) -> Result<GridLine, &'static str> {
        if span_count <= 0 {
            return Err("grid-line");
        }
        let tracks = explicit_tracks.max(self.explicit_tracks);
        // Normalize anchor to positive 1-based explicit grid line coordinates:
        // explicit lines are 1..=(tracks + 1). Negative anchor `-k` maps to `(tracks + 2) - k`.
        let pos_anchor = if anchor > 0 {
            anchor
        } else {
            tracks
                .checked_add(2)
                .and_then(|v| v.checked_add(anchor))
                .ok_or("grid-line")?
        };
        let list = self.named_lines(name);
        let want = span_count as usize;
        // Count remaining occurrences beyond the grid, or beyond the anchor
        // if it already lies outside that edge.
        let target = if forward {
            let after = &list[list.partition_point(|&line| line <= pos_anchor)..];
            if want <= after.len() {
                after[want - 1]
            } else {
                let end = tracks.checked_add(1).ok_or("grid-line")?.max(pos_anchor);
                end.checked_add(span_count - after.len() as i32)
                    .ok_or("grid-line")?
            }
        } else {
            let before = list.partition_point(|&line| line < pos_anchor);
            if want <= before {
                list[before - want]
            } else {
                pos_anchor
                    .min(1)
                    .checked_sub(span_count - before as i32)
                    .ok_or("grid-line")?
            }
        };
        let distance = target
            .checked_sub(pos_anchor)
            .and_then(i32::checked_abs)
            .ok_or("grid-line")?;
        Ok(GridLine::Span(distance as u32))
    }

    /// A placement edge named `name` (CSS Grid 2 §8.3.1): the first line
    /// named `name-start` for a start edge or `name-end` for an end edge,
    /// which an area also gives, else the first line named `name`.
    #[inline]
    pub fn resolve_edge(&self, name: &str, end: bool) -> Result<GridLine, &'static str> {
        self.area_edge(name, end)
            .map_or_else(|| self.resolve_nth(name, 1, 0, false), Ok)
    }

    /// Resolve a full pair `[start_raw, end_raw]` of CSS grid-line placement strings
    /// against this axis's line names and explicit track count, supporting `<ident>`,
    /// `<integer> <ident>`, `span <ident>`, `span <n> <ident>`, and unknown implicit lines.
    pub fn resolve_pair(
        &self,
        raw: [&str; 2],
        explicit_tracks: usize,
        allow_unknown: bool,
    ) -> Result<[GridLine; 2], &'static str> {
        let tracks = i32::try_from(explicit_tracks)
            .unwrap_or(i32::MAX)
            .max(self.explicit_tracks);
        let parsed = [parse_raw_line(raw[0])?, parse_raw_line(raw[1])?];
        let mut lines = [GridLine::Auto; 2];
        for (side, edge) in parsed.into_iter().enumerate() {
            lines[side] = match edge {
                RawLine::Auto => GridLine::Auto,
                RawLine::Number(n) => GridLine::Line(n),
                RawLine::Span(n) => GridLine::Span(n),
                RawLine::Ident(name) => self
                    .area_edge(name, side == 1)
                    .map_or_else(|| self.resolve_nth(name, 1, tracks, allow_unknown), Ok)?,
                RawLine::NumberIdent(n, name) => {
                    self.resolve_nth(name, n, tracks, allow_unknown)?
                }
                // A named span occupies one track unless the opposite line is definite.
                RawLine::SpanNamed(_, _) => GridLine::Span(1),
            };
        }
        // CSS Grid 2 §8.3.1 drops the end span when both edges specify spans.
        if matches!(lines, [GridLine::Span(_), GridLine::Span(_)]) {
            lines[1] = GridLine::Auto;
        }
        for (side, edge) in parsed.into_iter().enumerate() {
            if let (RawLine::SpanNamed(n, name), GridLine::Line(anchor)) = (edge, lines[1 - side]) {
                lines[side] = self.resolve_span_from(anchor, n, name, side == 1, tracks)?;
            }
        }
        Ok(lines)
    }

    #[inline]
    pub fn resolve(&self, name: &str) -> Result<GridLine, &'static str> {
        if self.area_edge(name, false).is_some() || self.area_edge(name, true).is_some() {
            return Err("grid-line");
        }
        self.resolve_nth(name, 1, 0, false)
    }
}

#[derive(Clone, Copy)]
enum RawLine<'a> {
    Auto,
    Number(i32),
    Ident(&'a str),
    NumberIdent(i32, &'a str),
    Span(u32),
    SpanNamed(i32, &'a str),
}

fn parse_raw_line(value: &str) -> Result<RawLine<'_>, &'static str> {
    let mut words = [""; 3];
    let mut len = 0usize;
    for w in value.split_ascii_whitespace() {
        if len == 3 {
            return Err("grid-line");
        }
        words[len] = w;
        len += 1;
    }
    match &words[..len] {
        ["auto"] => Ok(RawLine::Auto),
        [w] => {
            if let Ok(n) = w.parse::<i32>() {
                (n != 0).then_some(RawLine::Number(n)).ok_or("grid-line")
            } else if valid_name(w) {
                Ok(RawLine::Ident(w))
            } else {
                Err("grid-line")
            }
        }
        ["span", a] | [a, "span"] => {
            if let Ok(n) = a.parse::<u32>() {
                (n > 0).then_some(RawLine::Span(n)).ok_or("grid-line")
            } else if valid_name(a) {
                Ok(RawLine::SpanNamed(1, a))
            } else {
                Err("grid-line")
            }
        }
        ["span", a, b] | [a, b, "span"] => parse_num_ident(a, b)
            .filter(|(n, _)| *n > 0)
            .map(|(n, name)| RawLine::SpanNamed(n, name))
            .ok_or("grid-line"),
        [a, b] => parse_num_ident(a, b)
            .filter(|(n, _)| *n != 0)
            .map(|(n, name)| RawLine::NumberIdent(n, name))
            .ok_or("grid-line"),
        _ => Err("grid-line"),
    }
}

fn parse_num_ident<'a>(a: &'a str, b: &'a str) -> Option<(i32, &'a str)> {
    if let Ok(n) = a.parse::<i32>() {
        valid_name(b).then_some((n, b))
    } else if let Ok(n) = b.parse::<i32>() {
        valid_name(a).then_some((n, a))
    } else {
        None
    }
}

/// The ASCII subset of CSS Grid line names. Keywords are insensitive to
/// case, while custom identifiers retain their spelling.
pub fn valid_name(name: &str) -> bool {
    const RESERVED: [&str; 8] = [
        "auto",
        "span",
        "default",
        "initial",
        "inherit",
        "unset",
        "revert",
        "revert-layer",
    ];
    let tail = name
        .as_bytes()
        .strip_prefix(b"-")
        .unwrap_or(name.as_bytes());
    tail.split_first().is_some_and(|(&first, rest)| {
        (first.is_ascii_alphabetic() || matches!(first, b'_' | b'-'))
            && rest
                .iter()
                .all(|&b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    }) && (!matches!(name.len(), 4..=7 | 12)
        || !RESERVED.iter().any(|key| key.eq_ignore_ascii_case(name)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn areas_give_implicit_lines_and_edges_prefer_them() {
        let [rows, columns] =
            GridLineNames::from_areas(&["head head side", "main . side"]).unwrap();
        assert_eq!(columns.resolve_edge("head", false), Ok(GridLine::Line(1)));
        assert_eq!(columns.resolve_edge("head", true), Ok(GridLine::Line(3)));
        assert_eq!(columns.resolve_edge("side", false), Ok(GridLine::Line(3)));
        assert_eq!(rows.resolve_edge("side", true), Ok(GridLine::Line(3)));
        assert_eq!(rows.resolve_edge("main", false), Ok(GridLine::Line(2)));
        assert_eq!(columns.resolve_edge("missing", false), Err("grid-line"));
        for bad in [&["a b a"][..], &["a a", "a b", "b b"], &["a", "b c"]] {
            assert_eq!(GridLineNames::from_areas(bad).unwrap_err(), "grid-area");
        }
        let (_, mut explicit) = GridLineNames::split_template("[side] 5px [x] 6px").unwrap();
        explicit.merge(&columns);
        assert_eq!(explicit.resolve_edge("side", false), Ok(GridLine::Line(3)));
        assert_eq!(explicit.resolve_edge("x", false), Ok(GridLine::Line(2)));
    }

    /// An explicit `a-start` on line 2 and an area's on line 1: the first
    /// line wins in either order of merging.
    #[test]
    fn coincident_names_keep_the_first_line_in_either_order() {
        let [_, columns] = GridLineNames::from_areas(&["a b"]).unwrap();
        let (_, explicit) = GridLineNames::split_template("[x] 20px [a-start] 20px").unwrap();
        let mut one = explicit.clone();
        one.merge(&columns);
        let mut other = columns.clone();
        other.merge(&explicit);
        for lines in [one, other] {
            assert_eq!(lines.resolve_edge("a", false), Ok(GridLine::Line(1)));
            assert_eq!(lines.resolve_edge("x", false), Ok(GridLine::Line(1)));
            assert_eq!(lines.resolve_edge("b", false), Ok(GridLine::Line(2)));
        }
        assert_eq!(GridLineNames::area_tracks(&["a b c", "d e f"]), [2, 3]);
    }

    #[test]
    fn duplicate_names_select_the_first_explicit_line() {
        let (sizes, lines) =
            GridLineNames::split_template("[a] minmax(25px, 1fr) [b a] 32px [end]").unwrap();
        assert_eq!(sizes, "minmax(25px, 1fr) 32px");
        assert_eq!(lines.resolve("a"), Ok(GridLine::Line(1)));
        assert_eq!(lines.resolve("b"), Ok(GridLine::Line(2)));
        assert_eq!(lines.resolve("end"), Ok(GridLine::Line(3)));
        assert_eq!(lines.resolve("missing"), Err("grid-line"));
        // Multi-occurrence N-th and negative lookup + unknown implicit fallback.
        assert_eq!(lines.resolve_nth("a", 2, 2, true), Ok(GridLine::Line(2)));
        assert_eq!(lines.resolve_nth("a", 3, 2, true), Ok(GridLine::Line(4)));
        assert_eq!(lines.resolve_nth("a", -1, 2, true), Ok(GridLine::Line(2)));
        assert_eq!(lines.resolve_nth("a", -2, 2, true), Ok(GridLine::Line(1)));
        assert_eq!(
            lines.resolve_nth("missing", 1, 2, true),
            Ok(GridLine::Line(4))
        );
        assert_eq!(
            lines.resolve_pair(["1", "span a"], 2, true),
            Ok([GridLine::Line(1), GridLine::Span(1)])
        );
        let (_, ambiguous) =
            GridLineNames::split_template("[slot-start] 16px [slot] 12px").unwrap();
        assert_eq!(ambiguous.resolve("slot"), Err("grid-line"));
        for unsupported in [
            "[a] repeat(2, 10px)",
            "[auto] 10px",
            "[bad 10px",
            "[a] subgrid",
        ] {
            assert_eq!(
                GridLineNames::split_template(unsupported).unwrap_err(),
                "grid-line"
            );
        }
    }

    #[test]
    fn from_areas_rejects_non_rectangular_shapes_and_scales_linearly() {
        for bad in [
            // Disjoint horizontal and vertical occurrences.
            &["a b a"][..],
            &["a", "b", "a"],
            // L-shape and inverted L-shape.
            &["a a", "a ."],
            &["a a", "a b", "b b"],
            // Hollow rectangle (hole in center).
            &["a a a", "a . a", "a a a"],
            &["a a a", "a b a", "a a a"],
            // Diagonal / disconnected cells.
            &["a .", ". a"],
        ] {
            assert_eq!(GridLineNames::from_areas(bad).unwrap_err(), "grid-area");
        }

        // Single row of 4,000 distinct 1-cell valid areas validates in O(N) without quadratic scans.
        let n = 4_000usize;
        let row: String = (0..n)
            .map(|i| format!("a{i}"))
            .collect::<Vec<_>>()
            .join(" ");
        let [rows, cols] = GridLineNames::from_areas(&[row.as_str()]).unwrap();
        assert_eq!(rows.resolve_edge("a0", false), Ok(GridLine::Line(1)));
        assert_eq!(rows.resolve_edge("a0", true), Ok(GridLine::Line(2)));
        assert_eq!(cols.resolve_edge("a0", false), Ok(GridLine::Line(1)));
        assert_eq!(cols.resolve_edge("a0", true), Ok(GridLine::Line(2)));
        let last = format!("a{}", n - 1);
        assert_eq!(
            cols.resolve_edge(&last, false),
            Ok(GridLine::Line(n as i32))
        );
        assert_eq!(
            cols.resolve_edge(&last, true),
            Ok(GridLine::Line((n + 1) as i32))
        );

        // Multi-row multi-cell grid with many distinct 2x2 rectangular areas.
        let blocks = 500usize;
        let mut r0 = Vec::with_capacity(blocks * 2);
        let mut r1 = Vec::with_capacity(blocks * 2);
        for i in 0..blocks {
            let name = format!("b{i}");
            r0.push(name.clone());
            r0.push(name.clone());
            r1.push(name.clone());
            r1.push(name);
        }
        let s0 = r0.join(" ");
        let s1 = r1.join(" ");
        let [mrows, mcols] = GridLineNames::from_areas(&[s0.as_str(), s1.as_str()]).unwrap();
        assert_eq!(mrows.resolve_edge("b499", false), Ok(GridLine::Line(1)));
        assert_eq!(mrows.resolve_edge("b499", true), Ok(GridLine::Line(3)));
        assert_eq!(mcols.resolve_edge("b499", false), Ok(GridLine::Line(999)));
        assert_eq!(mcols.resolve_edge("b499", true), Ok(GridLine::Line(1001)));
    }

    #[test]
    fn resolve_pair_and_span_from_refuse_signed_overflow_without_panicking() {
        let lines = GridLineNames::default();
        for (raw, tracks) in [
            (["-2147483648 foo", "auto"], 2usize),
            (["2147483647", "span 1 foo"], 2usize),
            (["span 2 foo", "2147483647"], 0usize),
            (["1", "span 1 foo"], i32::MAX as usize),
            (["span 1 foo", "-2147483648"], 0usize),
        ] {
            if raw == ["span 1 foo", "-2147483648"] {
                assert_eq!(
                    lines.resolve_pair(raw, tracks, true),
                    Ok([GridLine::Span(1), GridLine::Line(i32::MIN)])
                );
            } else {
                assert_eq!(
                    lines.resolve_pair(raw, tracks, true),
                    Err("grid-line"),
                    "expected Err(\"grid-line\") for {raw:?} tracks={tracks}"
                );
            }
        }
        assert_eq!(
            lines.resolve_pair(["span 2 foo", "-2147483648"], 0, true),
            Ok([GridLine::Span(2), GridLine::Line(i32::MIN)])
        );
        assert_eq!(
            lines.resolve_pair(["span 3 foo", "-2147483648"], 0, true),
            Err("grid-line")
        );
        assert_eq!(
            lines.resolve_nth("foo", i32::MIN, 2, true),
            Err("grid-line")
        );
        assert_eq!(
            lines.resolve_span_from(i32::MAX, 1, "foo", true, 2),
            Err("grid-line")
        );
        assert_eq!(
            lines.resolve_span_from(i32::MIN, 5, "foo", false, 2),
            Err("grid-line")
        );
        assert_eq!(
            lines.resolve_span_from(1, 1, "foo", true, i32::MAX),
            Err("grid-line")
        );
    }
}
