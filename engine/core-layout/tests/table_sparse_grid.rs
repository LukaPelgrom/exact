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
    let (session, slots) = mounted(parts);
    rects(&session, &slots)
}

fn rects(session: &CoreSession, slots: &[SlotId]) -> Vec<Rect> {
    let rect = |&slot| Some(session.reader().get(slot)?.layout?.rect);
    slots
        .iter()
        .map(|slot| rect(slot).unwrap_or_default())
        .collect()
}

fn mounted(parts: &[(Option<usize>, LayoutKind, &[StyleRule], u32)]) -> (CoreSession, Vec<SlotId>) {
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
                if kind == LayoutKind::Image {
                    t.set_intrinsic_size(slot, Some((100., 60.)))?;
                }
                if rows > 1 {
                    t.set_table_span(slot, true, Some(rows))?;
                }
                slots.push(slot);
            }
            Ok(slots)
        })
        .unwrap();
    (session, slots)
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

/// A box in a cell can have a container around the table, which places its cells, rows and
/// row groups itself. The numbers are those of both browsers compared.
#[test]
fn an_absolute_box_leaves_a_cell_for_a_container_around_the_table() {
    use LayoutKind::{Container, Table, TableBody, TableCell, TableRow};
    let absolute = rule(StylePropId::POSITION, StyleValue::Keyword(2));
    let corner = [
        absolute.clone(),
        px(StylePropId::TOP, 0),
        px(StylePropId::LEFT, 0),
    ];
    let row = |table| {
        [
            (Some(table), TableBody, &[][..], 1),
            (Some(table + 1), TableRow, &[][..], 1),
            (Some(table + 2), TableCell, &[][..], 1),
        ]
    };
    for (rules, offsets) in [(&corner[..1], [1, 1]), (&corner[..], [-2, -5])] {
        let start = [(None, Container, &[][..], 1), (Some(0), Table, &[][..], 1)];
        let mut parts = [&start[..], &row(1)[..]].concat();
        for expected in offsets {
            let cell = parts.len() - 1;
            parts.push((Some(cell), Container, rules, 1));
            let found = boxes(&parts).pop().unwrap();
            assert_eq!(
                [found.x, found.y],
                [expected * 64; 2],
                "{} parts",
                parts.len()
            );
            parts.pop();
            parts.push((Some(cell), Table, &[][..], 1));
            parts.extend(row(cell + 1));
        }
    }
}

/// Percentages in a cell read its height if the cell has one of its own, or if that of the
/// table makes it higher than its contents. The numbers are Chromium's with `border-box`.
#[test]
fn a_percentage_in_a_cell_reads_the_height_of_the_cell_or_the_table() {
    use LayoutKind::{Container, Table, TableBody, TableCell, TableRow};
    let height = |of| Some(px(StylePropId::HEIGHT, of));
    let half = |property| rule(property, StyleValue::Percent(5000));
    let low = Some(px(StylePropId::MIN_HEIGHT, 80));
    let cases = [
        ([None, None, None, None], 0),
        ([height(36), None, None, None], 0),
        ([height(37), None, None, None], 31),
        ([height(80), None, None, None], 74),
        ([low, None, None, None], 0),
        ([None, height(80), None, None], 0),
        ([None, None, height(80), None], 0),
        ([None, None, None, height(80)], 78),
        ([None, None, None, Some(half(StylePropId::HEIGHT))], 0),
        (
            [height(80), None, None, Some(half(StylePropId::HEIGHT))],
            74,
        ),
    ];
    for (at, (rules, basis)) in cases.into_iter().enumerate() {
        let [table, body, row, cell] = &rules;
        let boxes = boxes(&[
            (None, Table, table.as_slice(), 1),
            (Some(0), TableBody, body.as_slice(), 1),
            (Some(1), TableRow, row.as_slice(), 1),
            (Some(2), TableCell, cell.as_slice(), 1),
            (Some(3), Container, &[px(StylePropId::HEIGHT, 30)], 1),
            (Some(3), Container, &[half(StylePropId::MIN_HEIGHT)], 1),
        ]);
        assert_eq!(boxes[5].height, basis * 32, "case {at}");
    }
}

/// An image in a cell with a height reads that height, however high the row is. A box that
/// scrolls adds nothing to the row and then reads the height of the cell. The numbers are
/// Chromium's with `border-box`.
#[test]
fn an_image_or_a_scrolled_box_in_a_cell_does_not_make_its_row_higher() {
    use LayoutKind::{Container, Image, Table, TableCell, TableRow};
    let half = rule(StylePropId::HEIGHT, StyleValue::Percent(5000));
    let child = [half, rule(StylePropId::OVERFLOW_Y, StyleValue::Keyword(3))];
    let [cell, content] = [32, 50].map(|height| [px(StylePropId::HEIGHT, height)]);
    for (kind, neighbour, [height, row]) in [
        (Image, 0, [15, 32]),
        (Image, 80, [15, 82]),
        (Container, 0, [15, 32]),
        (Container, 80, [40, 82]),
    ] {
        let neighbour = [px(StylePropId::HEIGHT, neighbour)];
        let parts = [
            (None, Table, &[][..], 1),
            (Some(0), TableRow, &[], 1),
            (Some(1), TableCell, &cell, 1),
            (Some(2), kind, &child, 1),
            (Some(1), TableCell, &[], 1),
            (Some(4), Container, &neighbour, 1),
            (Some(3), Container, &content, 1),
        ];
        let boxes = boxes(&parts[..parts.len() - usize::from(kind == Image)]);
        let found = [boxes[3].height, boxes[1].height];
        assert_eq!(found, [height * 64, row * 64], "{kind:?} in a row of {row}");
    }
}

/// A sum of a length and a percentage says nothing about a table part. The numbers are
/// Chromium's and Firefox's.
#[test]
fn a_length_plus_a_percentage_is_no_size_for_a_table_part() {
    use LayoutKind::{Container, Table, TableBody, TableCell, TableRow};
    let content = [px(StylePropId::HEIGHT, 10), px(StylePropId::WIDTH, 20)];
    let sum = StyleValue::Calc(CalcExpr {
        length: 60 * 64,
        basis_points: 1_000,
    });
    for (sized, property) in [
        (1, StylePropId::HEIGHT),
        (2, StylePropId::HEIGHT),
        (3, StylePropId::HEIGHT),
        (3, StylePropId::MIN_WIDTH),
    ] {
        let size = [rule(property, sum)];
        let size = |part| if part == sized { &size[..] } else { &[] };
        let boxes = boxes(&[
            (None, Table, &[], 1),
            (Some(0), TableBody, size(1), 1),
            (Some(1), TableRow, size(2), 1),
            (Some(2), TableCell, size(3), 1),
            (Some(3), Container, &content, 1),
        ]);
        let found = [boxes[3].width, boxes[3].height];
        assert_eq!(found, [22 * 64, 12 * 64], "{property:?} of part {sized}");
    }
}

/// An authored `display` makes a cell a plain box. Those next to each other share one anonymous
/// cell (CSS Tables 3 §2.2.1), and in a block row they stand on their own. A row with one is a box
/// in an anonymous row and cell. The numbers are where Chromium and Firefox place the content of
/// each cell in the table.
#[test]
fn a_cell_with_a_display_is_a_box_in_an_anonymous_cell() {
    use LayoutKind::{Container, Table, TableCell, TableRow};
    let display = |display| rule(StylePropId::DISPLAY, StyleValue::Display(display));
    let block = [display(Display::Block)];
    let grid = [display(Display::Grid)];
    let flex = [display(Display::Flex)];
    let sized = [
        flex[0],
        rule(StylePropId::BOX_SIZING, StyleValue::Keyword(0)),
        px(StylePropId::HEIGHT, 30),
        px(StylePropId::WIDTH, 70),
    ];
    let contents = [[20, 10], [15, 10], [50, 40]]
        .map(|[w, h]| [px(StylePropId::WIDTH, w), px(StylePropId::HEIGHT, h)]);
    let rows: [([&[StyleRule]; 2], [&[StyleRule]; 3], _); 7] = [
        (
            [&[], &[]],
            [&flex, &grid, &[]],
            [[3., 3.], [3., 15.], [27., 3.]],
        ),
        (
            [&[], &[]],
            [&flex, &[], &block],
            [[3., 34.], [27., 18.5], [46., 3.]],
        ),
        (
            [&[], &[]],
            [&sized, &flex, &[]],
            [[3., 3.], [3., 35.], [77., 4.]],
        ),
        (
            [&block, &[]],
            [&grid, &[], &[]],
            [[3., 3.], [27., 18.], [46., 3.]],
        ),
        (
            [&[], &flex],
            [&[], &[], &[]],
            [[3., 3.], [25., 3.], [42., 3.]],
        ),
        ([&block; 2], [&block; 3], [[1., 1.], [1., 13.], [1., 25.]]),
        (
            [&block; 2],
            [&[], &block, &[]],
            [[3., 3.], [1., 17.], [3., 31.]],
        ),
    ];
    for ([table, row], cells, at) in rows {
        let mut parts = vec![(None, Table, table, 1), (Some(0), TableRow, row, 1)];
        for (cell, content) in cells.into_iter().zip(&contents) {
            parts.push((Some(1), TableCell, cell, 1));
            parts.push((Some(parts.len() - 1), Container, content, 1));
        }
        let boxes = boxes(&parts);
        let place = |mut part: usize| {
            let mut place = [0, 0];
            while let Some(parent) = parts[part].0 {
                place = [place[0] + boxes[part].x, place[1] + boxes[part].y];
                part = parent;
            }
            place.map(|v| v as f32 / 64.)
        };
        assert_eq!([3, 5, 7].map(place), at);
    }
}

#[test]
fn a_table_whose_parts_change_their_display_matches_a_fresh_one() {
    use LayoutKind::{Container, Table, TableBody, TableCell, TableRow};
    let content = [px(StylePropId::WIDTH, 20), px(StylePropId::HEIGHT, 10)];
    let displays = [Display::Block, Display::Flex, Display::Grid, Display::None]
        .map(|display| [rule(StylePropId::DISPLAY, StyleValue::Display(display))]);
    let mut kinds = vec![(None, Table), (Some(0), TableBody)];
    for _ in 0..2 {
        let row = kinds.len();
        kinds.push((Some(1), TableRow));
        for _ in 0..3 {
            kinds.push((Some(row), TableCell));
            kinds.push((Some(kinds.len() - 1), Container));
        }
    }
    let mut styles: Vec<&[StyleRule]> = kinds
        .iter()
        .map(|(_, kind)| {
            if *kind == Container {
                &content[..]
            } else {
                &[]
            }
        })
        .collect();
    let build = |styles: &[&[StyleRule]]| {
        let part = |((parent, kind), style): (&(Option<usize>, LayoutKind), &_)| {
            (*parent, *kind, *style, 1)
        };
        let parts: Vec<_> = kinds.iter().zip(styles).map(part).collect();
        mounted(&parts)
    };
    let (mut session, slots) = build(&styles);
    let mut seed = 7_u64;
    let mut next = |count: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (seed >> 33) as usize % count
    };
    for turn in 0..400 {
        // Mostly cells, and mostly back to a display of their own.
        let part = if next(4) == 0 {
            next(3)
        } else {
            3 + next(kinds.len() - 3)
        };
        if kinds[part].1 == Container {
            continue;
        }
        styles[part] = displays.get(next(6)).map_or(&[], |display| &display[..]);
        session
            .turn(|t| t.set_layout_style(slots[part], site(styles[part])))
            .unwrap();
        let (fresh, new) = build(&styles);
        assert_eq!(rects(&session, &slots), rects(&fresh, &new), "turn {turn}");
    }
}

#[test]
fn caption_percentages_follow_the_used_columns_after_an_edit() {
    use StylePropId as P;
    let (mut session, ids) = mounted(&[
        (None, LayoutKind::Table, &[px(P::WIDTH, 80)], 1),
        (Some(0), LayoutKind::TableCaption, &[px(P::HEIGHT, 20)], 1),
        (Some(0), LayoutKind::TableRow, &[], 1),
        (
            Some(2),
            LayoutKind::TableCell,
            &[
                px(P::WIDTH, 150),
                rule(P::BOX_SIZING, StyleValue::Keyword(1)),
            ],
            1,
        ),
    ]);
    let pad = StyleValue::Calc(CalcExpr {
        length: 6 * 64,
        basis_points: 1000,
    });
    let percent = StyleValue::Percent;
    let length = |v| StyleValue::Length(v * 64);
    // The cell can shrink to 76 px until its minimum forces the table wider.
    for (item, prop, value, width, x, y) in [
        (1, P::MARGIN_LEFT, percent(5000), 80, 40, 0),
        (3, P::MIN_WIDTH, length(150), 154, 77, 0),
        (0, P::PAD_LEFT, pad, 200, 100, 0),
        (0, P::PAD_TOP, percent(500), 200, 100, 0),
        (1, P::MARGIN_TOP, percent(1000), 200, 100, 20),
        (1, P::MARGIN_LEFT, length(0), 200, 0, 20),
        (1, P::MARGIN_LEFT, percent(5000), 200, 100, 20),
        (3, P::MIN_WIDTH, length(0), 80, 40, 8),
    ] {
        session
            .turn(|t| t.set_style_value(ids[item], prop, Some(StyleOperand::Value(value))))
            .unwrap();
        let frames = rects(&session, &ids);
        let caption = frames[1];
        assert_eq!(
            [
                frames[0].width,
                caption.x,
                caption.y,
                caption.width,
                caption.height
            ],
            [width, x, y, width - x, 20].map(|v| v * 64),
            "{prop:?}"
        );
    }
}

#[test]
fn a_caption_alone_sets_the_minimum_width_before_its_percentage_margin() {
    use StylePropId as P;
    let (mut session, ids) = mounted(&[
        (
            None,
            LayoutKind::Table,
            &[px(P::PAD_LEFT, 16), px(P::PAD_RIGHT, 5)],
            1,
        ),
        (
            Some(0),
            LayoutKind::TableCaption,
            &[px(P::WIDTH, 125), px(P::HEIGHT, 20)],
            1,
        ),
    ]);
    for margin in [5000, -5000, 10000] {
        let value = StyleOperand::Value(StyleValue::Percent(margin));
        session
            .turn(|t| t.set_style_value(ids[1], P::MARGIN_LEFT, Some(value)))
            .unwrap();
        let frames = rects(&session, &ids);
        assert_eq!(frames[0].width, 125 * 64);
        assert_eq!(frames[1].x, 125 * 64 * margin / 10000);
    }
}
