//! Regression tests for sparse HTML table grid formation and track capping
//! in `exact-core-layout` (LLP 1241).
#![forbid(unsafe_code)]

use exact_core::{
    layout_seam::{Constraints, LayoutKind, Rect},
    style_ir::*,
    CoreSession, SlotId,
};
use exact_core_layout::{driver_all_without_inline, driver_grid_without_inline};

fn rule(property: StylePropId, value: StyleValue) -> StyleRule {
    StyleRule {
        selector: Selector::default(),
        specificity: 1,
        order: 0,
        property,
        operand: StyleOperand::Value(value),
    }
}

fn site(rules: &[StyleRule]) -> StyleSite {
    StyleSite::new(StyleIr::compile(rules).unwrap())
}

fn fixed_box(w: i32, h: i32) -> StyleSite {
    site(&[
        rule(StylePropId::WIDTH, StyleValue::Length(w * 64)),
        rule(StylePropId::HEIGHT, StyleValue::Length(h * 64)),
    ])
}

#[test]
fn a_table_keeps_its_height_when_a_wide_cell_breaks_the_ratio() {
    for (property, height) in [(StylePropId::HEIGHT, 40), (StylePropId::MIN_HEIGHT, 58)] {
        let mut session = CoreSession::new(1);
        session.set_layout_factory(Some(driver_grid_without_inline));
        let table = session
            .turn(|t| {
                let parent = t.layout_node(
                    "",
                    None,
                    LayoutKind::Container,
                    Constraints::new(120 * 64, 120 * 64),
                    StyleSite::default(),
                )?;
                let mut mount = |parent, kind, style| {
                    t.layout_node("", Some(parent), kind, Constraints::default(), style)
                };
                let ratio = StyleValue::Ratio([2.0_f32.to_bits(), 1.0_f32.to_bits()]);
                let table = mount(
                    parent,
                    LayoutKind::Table,
                    site(&[
                        rule(property, StyleValue::Length(40 * 64)),
                        rule(StylePropId::ASPECT_RATIO, ratio),
                    ]),
                )?;
                let row = mount(table, LayoutKind::TableRow, StyleSite::default())?;
                let cell = mount(row, LayoutKind::TableCell, StyleSite::default())?;
                mount(cell, LayoutKind::Container, fixed_box(110, 10))?;
                Ok(table)
            })
            .unwrap();
        let rect = session.reader().get(table).unwrap().layout.unwrap().rect;
        assert_eq!([rect.width, rect.height], [116 * 64, height * 64]);
    }
}

/// Overlapping downward spans with distinct expiries preserve exact HTML §4.9.12.1
/// placement:
/// - row 0: td0 (col 0, rowspan 1), td1 (col 1, rowspan 3)
/// - row 1: td2 (colspan 2, rowspan 2 -> col 0..2, overlaps col 1), td3 (col 2)
/// - row 2: td4 (skips col 0..2 -> col 2)
/// - row 3: td5 (all downward spans expired -> col 0)
#[test]
fn overlapping_downward_spans_place_cells_per_html_algorithm() {
    let mut s = CoreSession::new(1);
    s.set_layout_factory(Some(driver_grid_without_inline));
    let (td0, td1, td2, td3, td4, td5): (SlotId, SlotId, SlotId, SlotId, SlotId, SlotId) = s
        .turn(|t| {
            let root = t.layout_node(
                "",
                None,
                LayoutKind::Container,
                Constraints::new(400 * 64, 400 * 64),
                StyleSite::default(),
            )?;
            let table = t.layout_node(
                "",
                Some(root),
                LayoutKind::Table,
                Constraints::default(),
                StyleSite::default(),
            )?;
            let tbody = t.layout_node(
                "",
                Some(table),
                LayoutKind::TableBody,
                Constraints::default(),
                StyleSite::default(),
            )?;
            let add_cell = |t: &mut exact_core::Turn<'_>,
                            row: SlotId,
                            colspan: Option<u32>,
                            rowspan: Option<u32>|
             -> Result<SlotId, exact_core::CoreFault> {
                let td = t.layout_node(
                    "",
                    Some(row),
                    LayoutKind::TableCell,
                    Constraints::default(),
                    StyleSite::default(),
                )?;
                if let Some(c) = colspan {
                    t.set_table_span(td, false, Some(c))?;
                }
                if let Some(r) = rowspan {
                    t.set_table_span(td, true, Some(r))?;
                }
                let _box = t.layout_node(
                    "",
                    Some(td),
                    LayoutKind::Container,
                    Constraints::default(),
                    fixed_box(10, 10),
                )?;
                Ok(td)
            };

            let r0 = t.layout_node(
                "",
                Some(tbody),
                LayoutKind::TableRow,
                Constraints::default(),
                StyleSite::default(),
            )?;
            let td0 = add_cell(t, r0, None, None)?;
            let td1 = add_cell(t, r0, None, Some(3))?;

            let r1 = t.layout_node(
                "",
                Some(tbody),
                LayoutKind::TableRow,
                Constraints::default(),
                StyleSite::default(),
            )?;
            let td2 = add_cell(t, r1, Some(2), Some(2))?;
            let td3 = add_cell(t, r1, None, None)?;

            let r2 = t.layout_node(
                "",
                Some(tbody),
                LayoutKind::TableRow,
                Constraints::default(),
                StyleSite::default(),
            )?;
            let td4 = add_cell(t, r2, None, None)?;

            let r3 = t.layout_node(
                "",
                Some(tbody),
                LayoutKind::TableRow,
                Constraints::default(),
                StyleSite::default(),
            )?;
            let td5 = add_cell(t, r3, None, None)?;

            Ok((td0, td1, td2, td3, td4, td5))
        })
        .unwrap();

    let rect = |id: SlotId| -> Rect { s.reader().get(id).unwrap().layout.unwrap().rect };
    let (p0, p1, p2, p3, p4, p5) = (
        rect(td0),
        rect(td1),
        rect(td2),
        rect(td3),
        rect(td4),
        rect(td5),
    );
    // Column 0 x == td0.x == td2.x == td5.x; column 1 x == td1.x > col 0;
    // column 2 x == td3.x == td4.x > col 1.
    assert_eq!(p0.x, p2.x, "td2 starts in col 0");
    assert_eq!(p0.x, p5.x, "td5 returns to col 0 after spans expire");
    assert!(p1.x > p0.x, "td1 is in col 1");
    assert_eq!(p3.x, p4.x, "td3 and td4 are both in col 2");
    assert!(p3.x > p1.x, "col 2 is right of col 1");
}

/// Sparse span tracking handles high `colspan` + `rowspan=0` across many rows
/// without O(rows × Σcolspan) dense matrix allocation and stays bounded under
/// the grid track limit.
#[test]
fn high_colspan_rowspan_table_forms_sparsely_and_stays_bounded() {
    let mut s = CoreSession::new(1);
    s.set_layout_factory(Some(driver_grid_without_inline));
    let start = std::time::Instant::now();
    // 200 cells × colspan=1000 with rowspan=0 across 200 rows would allocate
    // 200 × 200,000 = 40,000,000 bools (~40 MB) in a dense `Vec<Vec<bool>>`
    // and 200,000 GridTrackSize entries (~5+ MB) when uncapped.
    let result = s.turn(|t| {
        let root = t.layout_node(
            "",
            None,
            LayoutKind::Container,
            Constraints::new(400 * 64, 400 * 64),
            StyleSite::default(),
        )?;
        let table = t.layout_node(
            "",
            Some(root),
            LayoutKind::Table,
            Constraints::default(),
            StyleSite::default(),
        )?;
        let r0 = t.layout_node(
            "",
            Some(table),
            LayoutKind::TableRow,
            Constraints::default(),
            StyleSite::default(),
        )?;
        for _ in 0..200 {
            let td = t.layout_node(
                "",
                Some(r0),
                LayoutKind::TableCell,
                Constraints::default(),
                StyleSite::default(),
            )?;
            t.set_table_span(td, false, Some(1000))?;
            t.set_table_span(td, true, Some(0))?;
        }
        for _ in 0..200 {
            t.layout_node(
                "",
                Some(table),
                LayoutKind::TableRow,
                Constraints::default(),
                StyleSite::default(),
            )?;
        }
        Ok(table)
    });
    let elapsed = start.elapsed();
    // Note: core grid caps tracks at `MAX_GRID_TRACKS` (4096) and refuses
    // layouts exceeding that limit cleanly, or succeeds once capped; either way
    // `form_grid` must complete rapidly without allocating O(rows × total_colspan).
    assert!(
        elapsed.as_secs() < 5,
        "table formation took too long: {elapsed:?}"
    );
    // Once columns and placements are capped cleanly to MAX_GRID_TRACKS, this
    // turn completes without a GridTrackLimit refusal!
    let table = result.expect("capped table should lay out without GridTrackLimit refusal");
    let layout = s.reader().get(table).unwrap().layout.unwrap();
    assert!(layout.rect.width >= 0 && layout.rect.height >= 0);
}

/// Only the direct children of a removed table become roots. Its row groups
/// regain their ordinary children and take part even when they have no rows.
#[test]
fn table_removal_leaves_the_same_forest_as_a_fresh_mount() {
    let forest = |in_table: bool| {
        let mut s = CoreSession::new(1);
        s.set_layout_factory(Some(driver_grid_without_inline));
        let (table, parts) = s
            .turn(|t| {
                let mut mount = |parent, kind, style| {
                    t.layout_node("", parent, kind, Constraints::default(), style)
                };
                let table = in_table
                    .then(|| mount(None, LayoutKind::Table, StyleSite::default()))
                    .transpose()?;
                let body = mount(table, LayoutKind::TableBody, StyleSite::default())?;
                let row = mount(Some(body), LayoutKind::TableRow, StyleSite::default())?;
                let cell = mount(Some(row), LayoutKind::TableCell, fixed_box(25, 30))?;
                let foot = mount(table, LayoutKind::TableFoot, fixed_box(20, 10))?;
                Ok((table, [body, row, cell, foot]))
            })
            .unwrap();
        if let Some(table) = table {
            s.turn(|t| t.remove(table)).unwrap();
        }
        parts.map(|slot| {
            let layout = s.reader().get(slot).unwrap().layout.unwrap();
            let parent = layout
                .parent
                .map(|p| parts.iter().position(|&s| s == p).unwrap());
            (parent, layout.rect)
        })
    };
    assert_eq!(forest(true), forest(false));
}

/// The columns take their widths from the cells' percentages, widths and contents (CSS
/// Tables 3 §3.8–3.9). The numbers are Chromium's, in 1/64 px.
#[test]
fn columns_take_their_widths_from_the_cells() {
    // The widths of the boxes in a wrapping row, one declaration and the span.
    type Cell = (&'static [i32], Option<(StylePropId, StyleValue)>, u32);
    const ONE: Cell = (&[16], None, 1);
    const TWO: Cell = (&[32], None, 1);
    const LONG: Cell = (&[32, 24], None, 1);
    let share = |boxes: &'static [i32], percent| {
        let width = StyleValue::Percent(percent * 100);
        (boxes, Some((StylePropId::WIDTH, width)), 1)
    };
    let px = |boxes: &'static [i32], property, px| {
        (boxes, Some((property, StyleValue::Length(px * 64))), 1)
    };
    let wide = |cell: Cell| (cell.0, cell.1, 2);
    let wide_box: Cell = (&[56], None, 2);
    let fixed = px(&[16], StylePropId::WIDTH, 40);
    let capped = px(&[32], StylePropId::MAX_WIDTH, 20);
    let least = px(&[16], StylePropId::MIN_WIDTH, 50);
    let cases: &[(i32, &[&[Cell]], &[i32])] = &[
        (0, &[&[share(&[32], 30), ONE]], &[2176, 5077]),
        (
            200,
            &[&[share(&[32], 30), fixed, LONG]],
            &[3686, 2688, 5914],
        ),
        (
            120,
            &[&[share(&[32], 30), fixed, LONG]],
            &[2176, 2688, 2304],
        ),
        (200, &[&[share(&[16], 30), fixed]], &[3724, 8692]),
        (
            200,
            &[&[fixed, px(&[16], StylePropId::WIDTH, 20)]],
            &[8148, 4268],
        ),
        (0, &[&[capped, least]], &[1408, 3328]),
        (0, &[&[wide_box], &[TWO, ONE]], &[3712, 2343, 1241]),
        (0, &[&[wide_box], &[ONE]], &[3712, 3712]),
        (
            86,
            &[
                &[wide_box],
                &[share(&[], 30), px(&[], StylePropId::WIDTH, 20)],
            ],
            &[5248, 1536, 3584],
        ),
        (
            200,
            &[&[wide(share(&[32], 50)), ONE], &[ONE, TWO, ONE]],
            &[6271, 6145, 2126, 4017, 6145],
        ),
    ];
    for (width, rows, expected) in cases {
        let sized = *width > 0;
        let mut session = CoreSession::new(1);
        session.set_layout_factory(Some(driver_all_without_inline));
        let cells = session
            .turn(|t| {
                let space = Constraints::new(400 * 64, 400 * 64);
                let mut mount = |parent: Option<_>, kind, rules: &[StyleRule]| {
                    let space = parent.map_or(space, |_| Constraints::default());
                    t.layout_node("", parent, kind, space, site(rules))
                };
                let root = mount(None, LayoutKind::Container, &[])?;
                let width = rule(StylePropId::WIDTH, StyleValue::Length(width * 64));
                let width = if sized { &[width][..] } else { &[] };
                let table = mount(Some(root), LayoutKind::Table, width)?;
                let mut cells = vec![];
                for row in *rows {
                    let row_id = mount(Some(table), LayoutKind::TableRow, &[])?;
                    for &(boxes, style, _) in *row {
                        let content_box = (StylePropId::BOX_SIZING, StyleValue::Keyword(0));
                        let style = style.into_iter().chain([content_box]);
                        let style: Vec<_> = style.map(|(p, v)| rule(p, v)).collect();
                        let cell = mount(Some(row_id), LayoutKind::TableCell, &style)?;
                        let wrap = [
                            rule(StylePropId::DISPLAY, StyleValue::Display(Display::Flex)),
                            rule(StylePropId::WRAP, StyleValue::Keyword(1)),
                        ];
                        let content = mount(Some(cell), LayoutKind::Container, &wrap)?;
                        for &width in boxes {
                            let width = StyleValue::Length(width * 64);
                            let width = rule(StylePropId::WIDTH, width);
                            mount(Some(content), LayoutKind::Container, &[width])?;
                        }
                        cells.push(cell);
                    }
                }
                let spans = rows.iter().flat_map(|row| row.iter().map(|cell| cell.2));
                for (&cell, span) in cells.iter().zip(spans) {
                    t.set_table_span(cell, false, Some(span))?;
                }
                Ok(cells)
            })
            .unwrap();
        let widths = cells.iter().map(|&cell| {
            let layout = session.reader().get(cell).unwrap().layout.unwrap();
            layout.rect.width
        });
        assert_eq!(widths.collect::<Vec<_>>(), *expected, "{width} {rows:?}");
    }
}

/// Mounts `parts`, each under an earlier one or else under a 400 px block, and returns
/// their boxes. The last value of a part is the number of rows it covers.
fn boxes(parts: &[(Option<usize>, LayoutKind, &[StyleRule], u32)]) -> Vec<Rect> {
    let mut session = CoreSession::new(1);
    session.set_layout_factory(Some(driver_all_without_inline));
    let slots = session
        .turn(|t| {
            let root = LayoutKind::Container;
            let space = Constraints::new(400 * 64, 400 * 64);
            let root = t.layout_node("", None, root, space, StyleSite::default())?;
            let mut slots: Vec<SlotId> = vec![];
            for &(parent, kind, rules, rows) in parts {
                let parent = parent.map_or(root, |parent| slots[parent]);
                let none = Constraints::default();
                let slot = t.layout_node("", Some(parent), kind, none, site(rules))?;
                if rows > 1 {
                    t.set_table_span(slot, true, Some(rows))?;
                }
                slots.push(slot);
            }
            Ok(slots)
        })
        .unwrap();
    let rect = |&slot| session.reader().get(slot).unwrap().layout.unwrap().rect;
    slots.iter().map(rect).collect()
}

fn px(property: StylePropId, px: i32) -> StyleRule {
    rule(property, StyleValue::Length(px * 64))
}

/// A caption lies outside its table's padding and borders (CSS Tables 3 §2.1). The numbers
/// are Chromium's.
#[test]
fn a_caption_covers_the_borders_of_its_table() {
    use StylePropId as P;
    let widths = [
        P::BORDER_WIDTH_TOP,
        P::BORDER_WIDTH_RIGHT,
        P::BORDER_WIDTH_BOTTOM,
        P::BORDER_WIDTH_LEFT,
    ];
    let styles = [
        P::BORDER_STYLE_TOP,
        P::BORDER_STYLE_RIGHT,
        P::BORDER_STYLE_BOTTOM,
        P::BORDER_STYLE_LEFT,
    ];
    let padding = [P::PAD_TOP, P::PAD_RIGHT, P::PAD_BOTTOM, P::PAD_LEFT];
    let mut table = vec![];
    for side in 0..4 {
        table.push(rule(widths[side], StyleValue::Factor(3f32.to_bits())));
        table.push(rule(styles[side], StyleValue::Keyword(2)));
        table.push(px(padding[side], [4, 6][side % 2]));
    }
    let size = |w, h| [px(StylePropId::WIDTH, w), px(StylePropId::HEIGHT, h)];
    let all = boxes(&[
        (None, LayoutKind::Table, &table, 1),
        (Some(0), LayoutKind::TableCaption, &[], 1),
        (Some(1), LayoutKind::Container, &size(50, 12), 1),
        (Some(0), LayoutKind::TableRow, &[], 1),
        (Some(3), LayoutKind::TableCell, &[], 1),
        (Some(4), LayoutKind::Container, &size(20, 10), 1),
    ]);
    let in_px = |at: usize| {
        let Rect {
            x,
            y,
            width,
            height,
        } = all[at];
        [x, y, width, height].map(|v| v / 64)
    };
    assert_eq!(in_px(0), [0, 0, 50, 42]);
    assert_eq!(in_px(1), [0, 0, 50, 12]);
    assert_eq!(in_px(3), [11, 21, 28, 12]);
}

/// Extra height goes to a table's bodies, and in a group to the rows without a height once
/// percentages have their share (CSS Tables 3 §3.10). A cell over several rows widens those
/// where another one starts, or else all. The numbers are Chromium's, in 1/64 px.
#[test]
fn rows_share_the_height_of_a_table_and_of_wide_cells() {
    use LayoutKind::{TableBody as Body, TableFoot as Foot, TableHead as Head};
    type Row<'a> = (Option<StyleValue>, &'a [(i32, u32)]);
    type Group<'a> = (LayoutKind, Option<StyleValue>, &'a [Row<'a>]);
    let px = |v: i32| Some(StyleValue::Length(v * 64));
    let share = |v: i32| Some(StyleValue::Percent(v * 100));
    const ONE: Row = (None, &[(10, 1)]);
    const TWO: Row = (None, &[(20, 1)]);
    let cases: &[(Option<StyleValue>, &[Group], &[i32])] = &[
        (
            px(200),
            &[
                (Head, None, &[ONE]),
                (Body, None, &[ONE, TWO]),
                (Foot, None, &[ONE]),
            ],
            &[768, 3749, 6875, 768],
        ),
        (
            px(200),
            &[(
                Body,
                None,
                &[(share(30), &[(10, 1)]), TWO, (px(40), &[(10, 1)])],
            )],
            &[3763, 5965, 2560],
        ),
        (
            px(200),
            &[
                (Body, px(60), &[ONE, TWO]),
                (Body, share(20), &[ONE]),
                (Body, None, &[ONE]),
            ],
            &[1310, 2402, 2457, 5991],
        ),
        (
            None,
            &[(
                Body,
                None,
                &[
                    (None, &[(10, 1), (60, 3)]),
                    (None, &[(10, 1), (40, 2)]),
                    TWO,
                ],
            )],
            &[768, 1287, 1657],
        ),
        (
            None,
            &[(Body, None, &[(px(20), &[(10, 1), (60, 2)]), ONE])],
            &[1280, 2560],
        ),
        (
            None,
            &[(
                Body,
                None,
                &[
                    (None, &[(10, 2)]),
                    (None, &[]),
                    (None, &[(50, 2)]),
                    (None, &[]),
                ],
            )],
            &[0, 640, 0, 3200],
        ),
    ];
    for (height, groups, expected) in cases {
        let sized = |size: Option<StyleValue>| {
            let size = size.map(|size| rule(StylePropId::HEIGHT, size));
            size.into_iter().collect::<Vec<_>>()
        };
        let mut parts = vec![(None, LayoutKind::Table, sized(*height), 1)];
        let mut rows = vec![];
        for (kind, height, group) in *groups {
            let of = parts.len();
            parts.push((Some(0), *kind, sized(*height), 1));
            for (height, cells) in *group {
                let row = parts.len();
                rows.push(row);
                parts.push((Some(of), LayoutKind::TableRow, sized(*height), 1));
                for &(content, span) in *cells {
                    let cell = parts.len();
                    parts.push((Some(row), LayoutKind::TableCell, vec![], span));
                    parts.push((Some(cell), LayoutKind::Container, sized(px(content)), 1));
                }
            }
        }
        let borrowed = parts
            .iter()
            .map(|(parent, kind, rules, rows)| (*parent, *kind, &rules[..], *rows));
        let boxes = boxes(&borrowed.collect::<Vec<_>>());
        let heights: Vec<_> = rows.iter().map(|&row| boxes[row].height).collect();
        assert_eq!(heights, *expected, "{height:?} {groups:?}");
    }
}

/// In a flex container, a grid or a cell, a table's content size leaves out its column
/// percentages, but the table fits itself with them. One table goes through the parents
/// below, and has Chromium's width under each. Its cells hold 16 px and 32 + 24 px.
#[test]
fn column_percentages_widen_a_nested_table_only_when_it_fits_itself() {
    let display = |display| rule(StylePropId::DISPLAY, StyleValue::Display(display));
    let flex = || display(Display::Flex);
    let column = StyleValue::FlexDirection(FlexDirection::Column);
    let column = rule(StylePropId::FLEX_DIRECTION, column);
    let start = rule(StylePropId::ALIGN, StyleValue::Align(Align::Start));
    let absolute = rule(StylePropId::POSITION, StyleValue::Keyword(2));
    let states: [(&[StyleRule], &[StyleRule], i32); 6] = [
        (&[], &[], 6144),
        (&[flex()], &[], 5248),
        (&[flex()], &[absolute], 6144),
        (&[], &[flex()], 5248),
        (&[], &[flex(), column.clone(), start.clone()], 6144),
        (&[flex(), column, start], &[], 5248),
    ];
    let mut session = CoreSession::new(1);
    session.set_layout_factory(Some(driver_all_without_inline));
    let (outer, inner, table) = session
        .turn(|t| {
            let space = Constraints::new(400 * 64, 400 * 64);
            let mut mount = |parent: Option<_>, kind, rules: &[StyleRule]| {
                let space = parent.map_or(space, |_| Constraints::default());
                t.layout_node("", parent, kind, space, site(rules))
            };
            let root = mount(None, LayoutKind::Container, &[])?;
            let outer = mount(Some(root), LayoutKind::Container, &[])?;
            let inner = mount(Some(outer), LayoutKind::Container, &[])?;
            let table = mount(Some(inner), LayoutKind::Table, &[])?;
            let row = mount(Some(table), LayoutKind::TableRow, &[])?;
            let share = rule(StylePropId::WIDTH, StyleValue::Percent(2000));
            for (style, widths) in [(&[share][..], &[16][..]), (&[], &[32, 24])] {
                let cell = mount(Some(row), LayoutKind::TableCell, style)?;
                let wrap = [flex(), rule(StylePropId::WRAP, StyleValue::Keyword(1))];
                let content = mount(Some(cell), LayoutKind::Container, &wrap)?;
                for &width in widths {
                    let style = [px(StylePropId::WIDTH, width), px(StylePropId::HEIGHT, 10)];
                    mount(Some(content), LayoutKind::Container, &style)?;
                }
            }
            Ok((outer, inner, table))
        })
        .unwrap();
    for (at, (outside, inside, width)) in states.into_iter().enumerate() {
        session
            .turn(|t| {
                t.set_layout_style(outer, site(outside))?;
                t.set_layout_style(inner, site(inside))
            })
            .unwrap();
        let rect = session.reader().get(table).unwrap().layout.unwrap().rect;
        assert_eq!(rect.width, width, "state {at}");
    }
}

/// A table's first baseline is the furthest content edge of the cells that start in its
/// first row, within that row, and never its caption. The numbers are Chromium's: where the
/// bottom of a box beside the table stands.
#[test]
fn a_row_of_cells_without_a_baseline_uses_their_content_edges() {
    use LayoutKind::{Container, Table, TableCaption, TableCell, TableRow};
    let high = |property| px(property, 40);
    let baseline = rule(StylePropId::ALIGN, StyleValue::Align(Align::Baseline));
    let flex = rule(StylePropId::DISPLAY, StyleValue::Display(Display::Flex));
    let padded = [px(StylePropId::PAD_BOTTOM, 7), px(StylePropId::PAD_TOP, 3)];
    let cases: [(&[(Option<usize>, LayoutKind, &[StyleRule], u32)], i32); 5] = [
        (
            &[(Some(2), TableRow, &[], 1), (Some(3), TableCell, &[], 1)],
            3,
        ),
        (
            &[
                (Some(2), TableRow, &[], 1),
                (Some(3), TableCell, &padded, 1),
            ],
            5,
        ),
        (
            &[
                (Some(2), TableCaption, &[], 1),
                (Some(2), TableRow, &[], 1),
                (Some(4), TableCell, &[high(StylePropId::HEIGHT)], 1),
            ],
            41,
        ),
        // The wide cell counts only as far as its first row reaches.
        (
            &[
                (Some(2), TableRow, &[], 1),
                (Some(3), TableCell, &[], 2),
                (Some(3), TableCell, &[], 1),
                (Some(2), TableRow, &[], 1),
                (Some(6), TableCell, &[high(StylePropId::HEIGHT)], 1),
            ],
            3,
        ),
        // A row without cells has its baseline at its top.
        (
            &[
                (Some(2), TableRow, &[], 1),
                (Some(2), TableRow, &[], 1),
                (Some(4), TableCell, &[], 1),
            ],
            2,
        ),
    ];
    for (at, (table, expected)) in cases.into_iter().enumerate() {
        let tall = [px(StylePropId::WIDTH, 5), px(StylePropId::HEIGHT, 100)];
        let before = [
            (None, Container, &[flex.clone(), baseline.clone()][..], 1),
            (Some(0), Container, &tall[..], 1),
            (Some(0), Table, &[][..], 1),
        ];
        let boxes = boxes(&[&before[..], table].concat());
        assert_eq!(100 * 64 - boxes[2].y, expected * 64, "case {at}");
    }
}

/// A flex basis leaves a table's caption out, like the table's height, and in a column the
/// caption is added to it. The numbers are Chromium's.
#[test]
fn a_flex_container_adds_the_caption_to_the_height_of_a_table() {
    use LayoutKind::{Container, Table, TableCaption, TableCell, TableRow};
    let flex = rule(StylePropId::DISPLAY, StyleValue::Display(Display::Flex));
    let column = StyleValue::FlexDirection(FlexDirection::Column);
    let column = rule(StylePropId::FLEX_DIRECTION, column);
    let height = |of| px(StylePropId::HEIGHT, of);
    let cases: [(&[StyleRule], &[StyleRule], i32); 5] = [
        (&[flex.clone()], &[height(80)], 5760),
        (&[flex.clone(), column.clone()], &[height(80)], 5760),
        (
            &[flex.clone(), column.clone(), height(60)],
            &[height(80)],
            2880,
        ),
        (
            &[flex.clone(), column.clone()],
            &[px(StylePropId::FLEX_BASIS, 40)],
            3200,
        ),
        (
            &[flex, column],
            &[height(80), px(StylePropId::MAX_HEIGHT, 40)],
            2560,
        ),
    ];
    for (at, (parent, table, expected)) in cases.into_iter().enumerate() {
        let boxes = boxes(&[
            (None, Container, parent, 1),
            (Some(0), Table, table, 1),
            (Some(1), TableCaption, &[], 1),
            (Some(2), Container, &[height(10)], 1),
            (Some(1), TableRow, &[], 1),
            (Some(4), TableCell, &[], 1),
            (Some(0), Container, &[height(30)], 1),
        ]);
        assert_eq!(boxes[1].height, expected, "case {at}");
    }
}

/// Boxes that are neither rows nor cells keep their order when they are shown with their table.
#[test]
fn a_box_shown_in_a_table_comes_before_the_next_one() {
    use LayoutKind::{Container, Table, TableRow};
    let mut session = CoreSession::new(1);
    session.set_layout_factory(Some(driver_all_without_inline));
    let hidden = || {
        let none = StyleValue::Display(Display::None);
        site(&[rule(StylePropId::DISPLAY, none)])
    };
    let [table, first, second] = session
        .turn(|t| {
            let mut mount = |parent, kind, style| {
                t.layout_node("", parent, kind, Constraints::new(6400, 6400), style)
            };
            let root = mount(None, Container, StyleSite::default())?;
            let table = mount(Some(root), Table, hidden())?;
            let first = mount(Some(table), Container, hidden())?;
            let second = mount(Some(table), Container, fixed_box(40, 20))?;
            mount(Some(table), TableRow, StyleSite::default())?;
            Ok([table, first, second])
        })
        .unwrap();
    session
        .turn(|t| {
            t.set_layout_style(table, StyleSite::default())?;
            t.set_layout_style(first, fixed_box(40, 10))
        })
        .unwrap();
    let top = |slot| session.layout_output(slot).unwrap().rect.y;
    assert!(top(first) < top(second));
}

/// A modal dialog in a table lies in the top layer and adds nothing to the table's size.
#[test]
fn a_table_does_not_hold_its_dialog() {
    let block = StyleValue::Display(Display::Block);
    let table = [rule(StylePropId::DISPLAY, block)];
    let parts: [(_, _, &[_], _); 3] = [
        (None, LayoutKind::Table, &table, 1),
        (Some(0), LayoutKind::Dialog, &[], 1),
        (
            Some(1),
            LayoutKind::Container,
            &[px(StylePropId::HEIGHT, 30)],
            1,
        ),
    ];
    assert_eq!(boxes(&parts)[0].height, 0);
}
