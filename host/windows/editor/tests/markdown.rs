#![cfg(feature = "markdown")]

use exact_windows_editor::{Decoration, Document, Field};

const FIELD: Field = Field {
    session: 7,
    generation: 1,
    node: 3,
};

#[cfg(windows)]
#[test]
fn seeded_link_target_and_undo_use_the_selected_utf16_range() -> windows_core::Result<()> {
    use exact_windows_editor::{tsf::Store, Format};
    use windows::Win32::Foundation::HWND;
    let before = "🌳\n\nTea 🍵 now";
    let doc = Document::new(FIELD, 1, before).unwrap().with_markdown();
    let store = Store::multiline(HWND::default(), doc);
    store.enable_history();
    store.select_span(4..10)?;
    assert!(store.format(Format::Link)?);
    assert_eq!(store.value()?, "🌳\n\n[Tea 🍵]() now");
    assert_eq!(store.selection(), 13..13);
    assert_eq!(store.take_edits().len(), 1);
    assert!(store.undo()?);
    assert_eq!(store.value()?, before);
    assert_eq!(store.selection(), 4..10);
    assert!(store.redo()?);
    store.insert("menu.md")?;
    let linked = "🌳\n\n[Tea 🍵](menu.md) now";
    assert_eq!(store.value()?, linked);
    store.select_span(6..6)?;
    assert!(store.format(Format::Link)?);
    assert_eq!(store.value()?, before);
    assert_eq!(store.selection(), 5..5);
    assert!(store.undo()?);
    assert_eq!(store.value()?, linked);
    Ok(())
}

#[test]
fn seeded_heading_navigation_wraps_at_the_active_line_and_tracks_edits() {
    let source = format!(
        "# 🦊\r\n{}~~~\n# Code\n~~~\n\nItem | Count\n--- | ---\n# Row | 2\n\n    # Indent\n#tag\n> # Quoted\n####### Limit\n   ######\t  茶\nend",
        "🌲 trail\n".repeat(500)
    );
    let position = |word| source[..source.find(word).unwrap()].encode_utf16().count();
    let mut doc = Document::new(FIELD, 1, &source).unwrap().with_markdown();
    let last = position("茶");
    let layout = doc.markdown().unwrap();
    assert_eq!(layout.heading_from(0, false), Some(last));
    assert_eq!(layout.heading_from(4, true), Some(last));
    assert_eq!(layout.heading_from(last, false), Some(2));
    assert_eq!(layout.heading_from(last, true), Some(2));
    assert_eq!(layout.heading_from(doc.units(), true), Some(last));
    assert_eq!(layout.heading_from(position("Row"), true), Some(2));
    assert_eq!(layout.heading_from(doc.units() + 1, true), None);
    doc.replace(0..1, "x").unwrap();
    let single = doc.markdown().unwrap();
    assert_eq!(single.heading_from(0, false), Some(last));
    assert_eq!(single.heading_from(last, true), None);
    doc.replace(position("~~~")..position("~~~") + 3, "")
        .unwrap();
    let changed = doc.markdown().unwrap();
    assert_eq!(changed.heading_from(0, false), Some(position("Code") - 3));
    assert_eq!(
        changed.heading_from(doc.units(), true),
        Some(position("Code") - 3)
    );
}

#[test]
fn seeded_heading_crosses_rope_leaves_without_counting_the_title() {
    let gap = "\t ".repeat(3000);
    let title = "朝🦊".repeat(4000);
    let source = format!("#\r\n   ######{gap}{title}\r\nend");
    let doc = Document::new(FIELD, 1, &source).unwrap().with_markdown();
    let layout = doc.markdown().unwrap();
    let at = 3 + 9 + gap.len();
    assert_eq!(layout.heading_from(0, false), Some(at));
    assert_eq!(layout.heading_from(doc.units(), true), Some(at));
    assert_eq!(layout.heading_from(at, true), Some(1));
}

#[test]
fn seeded_outline_tracks_sections_across_pages_and_edits() {
    let mut source = String::from(
        "Intro 🦊\r\n# 北\r\n### Map\n~~~\n# Code\n~~~\n\nA | B\n--- | ---\n# Row | C\n\n",
    );
    source.push_str(&"## Stop\n".repeat(1600));
    source.push_str("   # 南\n### Map\r\n####\t");
    let mut doc = Document::new(FIELD, 1, &source).unwrap().with_markdown();
    let layout = doc.markdown().unwrap();
    let old = layout.outline(|| false).unwrap();
    let at = source[..source.rfind("Map").unwrap()]
        .encode_utf16()
        .count();
    assert_eq!(old.len(), 1605);
    assert_eq!(old.current(0), None);
    assert_eq!(old.current(at - 4), Some(1603));
    assert_eq!(old.current(doc.units()), Some(1604));
    let map = old.heading(1603).unwrap();
    assert_eq!(map.title().collect::<String>(), "Map");
    assert_eq!((map.line, map.level, map.caret), (1613, 3, at));
    assert_eq!(old.heading(1).unwrap().parent, Some(0));
    assert_eq!(map.parent, Some(1602));
    let parent = old.heading(1602).unwrap();
    assert_eq!(parent.title().collect::<String>(), "南");
    assert_eq!(parent.parent, None);
    assert_eq!(old.heading(1604).unwrap().title().next(), None);
    assert!(old.heading(old.len()).is_none());
    assert_eq!(layout.heading_from(at, true), Some(parent.caret));
    assert_eq!(layout.heading_from(parent.caret, false), Some(at));
    doc.replace(at - 4..at, "").unwrap();
    let changed = doc.markdown().unwrap().outline(|| false).unwrap();
    assert_eq!(changed.len(), old.len() - 1);
    assert_eq!(changed.heading(1603).unwrap().parent, Some(1602));
    assert_eq!(old.heading(1604).unwrap().parent, Some(1603));
    let mut polls = 0;
    assert!(layout
        .outline(|| {
            polls += 1;
            polls == 2
        })
        .is_none());
}

#[test]
fn seeded_enter_splits_or_continues_only_the_current_item() {
    let at_end = |text: &str| {
        let mut doc = Document::new(FIELD, 1, text).unwrap().with_markdown();
        doc.select(doc.units()..doc.units()).unwrap();
        doc
    };
    let src = "星\n- [X] 茶🦊\r\n- [x] Leave this alone";
    let mut doc = at_end(src);
    let end = src.split('\r').next().unwrap().encode_utf16().count();
    doc.select(end..end).unwrap();
    let (at, text) = doc.list_break().unwrap();
    assert_eq!(at, end..end);
    assert_eq!(text, "\n- [ ] ");
    doc.replace(at, &text).unwrap();
    assert_eq!(doc.list_break(), Some((end + 1..end + 7, String::new())));
    doc.select(end - 2..end + 7).unwrap();
    assert_eq!(doc.list_break(), None);
    let mut ordered = at_end("9. tea\n10. next");
    ordered.select(6..6).unwrap();
    assert_eq!(ordered.list_break(), Some((6..6, "\n10. ".into())));
    ordered.select(5..5).unwrap();
    assert_eq!(ordered.list_break(), Some((5..5, "\n10. ".into())));
    for (line, at, insert) in [
        ("- [X] 茶🦊cake\r\n- next", 9, "\n- [ ] "),
        ("  * **bold**", 8, "**\n  * **"),
        ("- [fox](kit)", 4, "](kit)\n- ["),
    ] {
        let mut item = at_end(line);
        item.select(at..at).unwrap();
        assert_eq!(item.list_break(), Some((at..at, insert.into())), "{line}");
    }
    let mut spaced = at_end("- **one two**");
    spaced.select(8..8).unwrap();
    assert_eq!(spaced.list_break(), Some((7..8, "** \n- **".into())));
    for (line, at) in [
        ("- [x] todo", 4),
        ("-    ", 3),
        ("1. item", 1),
        ("- a\r\n", 4),
    ] {
        let mut item = at_end(line);
        item.select(at..at).unwrap();
        assert_eq!(item.list_break(), None, "{line}");
    }
    let mut task = at_end("- [ ] tea");
    task.set_limit(task.units() + 6);
    assert_eq!(task.list_break(), None);
    task.set_limit(task.units() + 7);
    assert!(task.list_break().is_some());
    task.mark(Some(6..9)).unwrap();
    assert_eq!(task.list_break(), None);
    for text in [
        "name",
        "---",
        "```\n- list",
        "title | price\n--- | ---\n- tea | 4",
    ] {
        assert_eq!(at_end(text).list_break(), None, "{text}");
    }
    let line = format!("* {}", "a".repeat(4094));
    assert_eq!(
        at_end(&line).list_break(),
        Some((4096..4096, "\n* ".into()))
    );
    assert_eq!(at_end(&format!("{line}b")).list_break(), None);
}

#[test]
fn seeded_fence_edit_restores_multiline_emphasis_and_utf16_positions() {
    let src = "````\r\n\r\n🦊 *one\r\ntwo*\r\n\r\n```\n\n*three*\n";
    let mut doc = Document::new(FIELD, 1, src).unwrap().with_markdown();
    let mut old = doc.markdown().unwrap();
    assert_eq!(old.context(6), 6..7);
    assert!(!old.line(3).is_empty());
    assert!(!old.line(3).iter().any(|run| run.italic));
    doc.replace(0..4, "").unwrap();
    let mut view = doc.markdown().unwrap();
    assert_eq!(view.context(3), 2..5);
    assert_eq!(view.line(2).iter().find(|s| s.italic).unwrap().range, 4..7);
    assert_eq!(view.line(3).iter().find(|s| s.italic).unwrap().range, 0..3);
    assert!(!view.line(7).iter().any(|s| s.italic));
    doc.replace(0..0, "```").unwrap();
    let mut closed = doc.markdown().unwrap();
    assert!(closed.line(7).iter().any(|s| s.italic));
    assert_eq!(closed.line(3), old.line(3));
    assert!(doc.reconcile(FIELD, 2, doc.revision(), "before\n\n*after*"));
    assert_eq!(doc.markdown().unwrap().context(2), 2..3);
    assert_eq!(old.context(6), 6..7);
}

#[test]
fn seeded_a_local_edit_does_not_restyle_distant_blocks() {
    let input = format!(
        "{}*one\n\ntwo*\n\n{}",
        "alpha\n\n".repeat(4096),
        "omega\n\n".repeat(4094)
    );
    let mut doc = Document::new(FIELD, 1, &input).unwrap().with_markdown();
    let at = 4096 * 7 + 5;
    doc.replace(at..at + 1, "").unwrap();
    let mut view = doc.markdown().unwrap();
    assert_eq!(view.context(8193), 8192..8195);
    assert!(view.line(8193).iter().any(|s| s.italic));
    doc.replace(at..at, "\n").unwrap();
    let mut view = doc.markdown().unwrap();
    assert_eq!(view.context(8194), 8194..8196);
    assert!(view.line(8194).is_empty());
}

#[test]
fn seeded_markers_and_text_keep_their_own_directwrite_styles() {
    let src = "# ✅ title\n\n**bold** ~~gone~~ [link](https://example.org) `code`";
    let doc = Document::new(FIELD, 1, src).unwrap().with_markdown();
    let mut view = doc.markdown().unwrap();
    let heading = view.line(0);
    assert!(heading.iter().any(|run| run.bold && run.range == (2..9)));
    let line = view.line(2);
    let bold = line.iter().find(|run| run.bold).unwrap();
    assert_eq!(bold.range, 2..6);
    assert_eq!(line.iter().find(|run| run.strike).unwrap().range, 11..15);
    assert!(!line[0].bold);
    assert_ne!(line[0].rgba, bold.rgba);
    let color = |at| {
        line.iter()
            .find(|run| run.range.contains(&at))
            .unwrap()
            .rgba
    };
    assert_ne!(color(19), color(46));
}

#[test]
fn seeded_splices_match_full_document_emphasis() {
    use exact_markdown as md;
    let initial = "🦊 *a\r\nb*\r\n\r\n   ~~~rust\n\n*c*\n\n~~~\n\n*d*\n\n> *e*\n";
    let mut doc = Document::new(FIELD, 1, initial).unwrap().with_markdown();
    for (i, _) in initial.char_indices() {
        let at = initial[..i].encode_utf16().count();
        for insert in ["\n", "\n```\n", "~~~~\n", "🦊 *"] {
            doc.replace(at..at, insert).unwrap();
            let mut source = initial.to_string();
            source.insert_str(i, insert);
            let parsed = md::style(&source, Some(md::Range::new(0, doc.units() as u32)));
            let mut view = doc.markdown().unwrap();
            let mut base = 0;
            for (number, raw) in source.split_inclusive('\n').enumerate() {
                let line = raw.trim_end_matches(['\r', '\n']);
                let runs = view.line(number);
                for j in 0..line.encode_utf16().count() {
                    let at = base + j as u32;
                    let italic = parsed.spans.iter().any(|s| {
                        s.style & md::ITALIC != 0 && (s.range.start..s.range.end).contains(&at)
                    });
                    assert_eq!(
                        runs.iter().any(|s| s.italic && s.range.contains(&j)),
                        italic,
                        "source {source:?} at {at}"
                    );
                }
                base += raw.encode_utf16().count() as u32;
            }
            doc.replace(at..at + insert.encode_utf16().count(), "")
                .unwrap();
        }
    }
}

#[test]
fn seeded_typing_in_independent_lines_keeps_the_parse_local() {
    let row = format!("{:<63}\n", "*Report* on visits to the museum");
    let source = row.repeat(16384);
    assert_eq!(source.len(), 1 << 20);
    let mut doc = Document::new(FIELD, 1, &source).unwrap().with_markdown();
    let line = 8192;
    let at = row.len() * line + 1;
    let old = doc.markdown().unwrap();
    for word in ["X", "East", "東京🦊", ""] {
        doc.replace(at..at + 1, word).unwrap();
        let mut view = doc.markdown().unwrap();
        assert!(view.context(line).len() <= 64);
        let italic = view.line(line).into_iter().find(|run| run.italic).unwrap();
        assert_eq!(italic.range, 1..6 + word.encode_utf16().count());
        assert_eq!(view.line(line + 1), view.line(line - 1));
        doc.replace(at..at + word.encode_utf16().count(), "R")
            .unwrap();
    }
    // Remove the marker just before the midpoint. Its opener can now
    // pair with a closer many lines later.
    let closer = (line - 1) * row.len() + "*Report".len();
    doc.replace(closer..closer + 1, "").unwrap();
    assert!(doc.markdown().unwrap().context(line).contains(&0));
    assert!(old.context(line).len() <= 64);
    doc.replace(closer..closer, "*").unwrap();
    assert!(doc.markdown().unwrap().context(line).len() <= 64);
}

#[test]
fn seeded_literal_punctuation_keeps_identifier_edits_local() {
    for text in [
        r"C:\Reports\May\sales.csv",
        r"\\archive\études\東京",
        r"C:\drafts\",
        "count < limit",
        "total >= 10",
        "<https://example.org/a> and <mail@example.org>",
        r"*Report* at C:\reports\order_id if 0 < count && price > 2",
        "order_id",
        "café_東京",
        "part_2_id",
        "3 * 4",
        "~100",
        "*Report* for order_id: count * price ~20",
    ] {
        let row = format!("{text}\r\n");
        let mut source = row.repeat(140);
        let mut doc = Document::new(FIELD, 1, &source).unwrap().with_markdown();
        let byte = 64 * row.len();
        let at = source[..byte].encode_utf16().count();
        let mut previous = "";
        for add in ["", "🦊 ", "_Ready_ ", "~~sold~~ ", ""] {
            doc.replace(at..at + previous.encode_utf16().count(), add)
                .unwrap();
            source.replace_range(byte..byte + previous.len(), add);
            assert_eq!(
                doc.markdown().unwrap().context(64),
                64..96,
                "{text}: {add:?}"
            );
            check_styles(&doc, &source, add);
            previous = add;
        }
    }
}

#[test]
fn seeded_literal_markers_can_start_and_end_a_distant_span() {
    for (literal, open, close) in [
        (r"C:\", " *b", "a* "),
        (" > ", " *b", "a* "),
        ("a_b", " _b", "a_ "),
        ("a_b", "(_b", "a_)"),
        ("a_b", " _b", "a_!"),
        (" * ", " *b", "a* "),
        (" ~ b", " ~~b", "a~~ "),
        (" * ", "a*b", "x*y"),
    ] {
        let row = format!("Item {literal} here\n");
        let mut source = row.repeat(140);
        let mut doc = Document::new(FIELD, 1, &source).unwrap().with_markdown();
        let before = doc.markdown().unwrap();
        assert_eq!(before.context(64), 64..96, "{literal:?}");
        for (line, replacement) in [(31, open), (96, close), (31, literal), (96, literal)] {
            let start = line * row.len() + 5;
            let change = start..start + literal.len();
            doc.replace(change.clone(), replacement).unwrap();
            source.replace_range(change, replacement);
            check_styles(&doc, &source, replacement);
            let mut view = doc.markdown().unwrap();
            assert_eq!(
                !view.line(64).is_empty(),
                replacement == close,
                "{open:?} {close:?}"
            );
        }
        assert_eq!(doc.markdown().unwrap().context(64), before.context(64));
    }
}

#[test]
fn seeded_formatting_can_cross_a_previous_parse_boundary() {
    let line = "word\r\n";
    let initial = line.repeat(160);
    let start = 7 * line.len();
    let end = 130 * line.len() + 4;
    for (open, close) in [
        ("*", "*"),
        ("__", "__"),
        ("~~", "~~"),
        ("`", "`"),
        ("[", "](url)"),
        ("~~~\n", "\n~~~"),
    ] {
        let mut doc = Document::new(FIELD, 1, &initial).unwrap().with_markdown();
        doc.replace(end..end, close).unwrap();
        doc.replace(start..start, open).unwrap();
        let mut view = doc.markdown().unwrap();
        assert!(!view.line(65).is_empty(), "{open} {close}");
        doc.replace(start..start + open.len(), "").unwrap();
        assert!(doc.markdown().unwrap().line(65).is_empty());
        doc.replace(end..end + close.len(), "").unwrap();
        assert!(doc.markdown().unwrap().context(65).len() <= 64);
    }
}

#[test]
fn seeded_groups_match_whole_source_styles_during_typing() {
    let row = "🦊: **bold _and italic_** then ~~strike~~\r\n";
    let mut source = row.repeat(138);
    let mut doc = Document::new(FIELD, 1, &source).unwrap().with_markdown();
    assert!(doc.markdown().unwrap().context(32).len() <= 64);
    let prior = doc.markdown().unwrap().context(96);
    let at = 32 * row.len();
    let before = source[..at].encode_utf16().count();
    let mut prev: &str = "";
    for (add, local) in [
        ("word\n", true),
        ("_", false),
        ("😸\r\n", true),
        ("\r\n", true),
        ("line\n**more**\n", true),
        ("[文🦊 *word*](https://example.org/a(b))", true),
        ("https://example.org ", true),
        ("[text](url) ![pic](img)", true),
        ("[see\nthis](ref)", true),
        ("`name 🦊` ", true),
        ("` padded ` **open", false),
        ("`` padded `` ", true),
        ("`line\nline` ", true),
        ("` unfinished", false),
        ("```rust\n", true),
        ("~~~rust\r\n**raw**\r\n  ~~~\r\n", true),
        (r"C:\today\ready ", true),
        (r"<mailto:x@example.org> ", true),
        ("count > 2 ", true),
        (r"ok \! ", true),
        (r"\*open ", false),
        (r"\\*open ", false),
        ("  > first\nplain\n> next\n", false),
        ("[unfinished", false),
        ("[one [two](b)](a)", true),
        ("[text](url", false),
        // As a standalone paragraph the URL would include the comma.
        ("https://youtu.be/demo,\n---\n", false),
        ("", true),
    ] {
        doc.replace(before..before + prev.encode_utf16().count(), add)
            .unwrap();
        source.replace_range(at..at + prev.len(), add);
        prev = add;
        let view = doc.markdown().unwrap();
        assert_eq!(view.context(97).len() <= 64, local, "{add:?}");
        if add == "word\n" {
            assert_eq!(view.context(97), prior.start + 1..prior.end + 1);
        }
        check_styles(&doc, &source, add);
    }
}

#[test]
fn seeded_code_lines_stay_local_until_a_fence_changes() {
    let mut doc = Document::new(
        FIELD,
        1,
        "~~~rust\r\n😸\r\n\r\n~~\r\n*tail*\r\n~~~\r\n*after*",
    )
    .unwrap()
    .with_markdown();
    let mut original = doc.markdown().unwrap();
    let code = original.line(4);
    assert_eq!(code.len(), 1);
    assert_eq!(code[0].rgba, 0x126553ff);
    assert_eq!(code[0].range, 0..6);
    assert_eq!(original.context(4), 4..5);
    assert!(original.line(6).iter().any(|s| s.italic));
    let at = "~~~rust\r\n😸".encode_utf16().count();
    doc.replace(at..at, "\n*tail*").unwrap();
    let mut split = doc.markdown().unwrap();
    assert_eq!(split.context(2), 2..3);
    assert_eq!(split.line(2), code);
    assert_eq!(split.line(5), code);
    doc.replace(at..at + 7, "").unwrap();
    assert_eq!(doc.markdown().unwrap().line(4), code);
    // Joining two code lines creates a closer. The old closer now opens a fence.
    let end = at + "\r\n\r\n~~".len();
    doc.replace(end..end, "\n~").unwrap();
    assert_eq!(doc.markdown().unwrap().line(5), code);
    doc.replace(end..end + 1, "").unwrap();
    let mut closed = doc.markdown().unwrap();
    assert!(closed.line(4).iter().any(|s| s.italic));
    assert_eq!(closed.line(6).first().unwrap().rgba, code[0].rgba);
    assert_eq!(original.line(4), code);
    doc.replace(end..end + 1, "").unwrap();
    assert_eq!(doc.markdown().unwrap().line(4), code);
}

fn check_styles(doc: &Document, source: &str, add: &str) {
    use exact_markdown as md;
    let parsed = md::style(source, Some(md::Range::new(0, doc.units() as u32)));
    let mut expected = vec![0; doc.units()];
    for span in parsed.spans {
        let mut style = span.style & (md::BOLD | md::ITALIC | md::STRIKE);
        if span.style & md::MARKER != 0 {
            style |= md::MARKER;
        } else if span.style & md::CODE != 0 {
            style |= md::CODE;
        } else if span.style & (md::LINK | md::IMAGE) != 0 {
            style |= md::LINK;
        }
        expected[span.range.start as usize..span.range.end as usize].fill(style);
    }
    for block in parsed.paragraphs {
        let end = block.range.end as usize;
        match block.kind {
            md::ParagraphKind::Code(_) => expected[block.range.start as usize..end].fill(md::CODE),
            md::ParagraphKind::Heading(_) => {
                for style in &mut expected[block.content as usize..end] {
                    *style |= md::BOLD;
                }
            }
            _ => (),
        }
    }
    let mut view = doc.markdown().unwrap();
    let mut offset = 0;
    for (n, line) in source.split_inclusive('\n').enumerate() {
        let content = line
            .strip_suffix("\r\n")
            .or_else(|| line.strip_suffix('\n'))
            .unwrap_or(line);
        let units = content.encode_utf16().count();
        let mut actual = vec![0; units];
        for run in view.line(n) {
            let flags = (u8::from(run.italic) * md::ITALIC)
                | (u8::from(run.bold) * md::BOLD)
                | (u8::from(run.strike) * md::STRIKE)
                | (u8::from(run.rgba == 0x596679ff) * md::MARKER)
                | (u8::from(run.rgba == 0x126553ff) * md::CODE)
                | (u8::from(run.rgba == 0x1558b2ff) * md::LINK);
            // DirectWrite keeps the heading weight under inline colors.
            for style in &mut actual[run.range] {
                *style |= flags;
            }
        }
        assert_eq!(
            actual,
            &expected[offset..offset + units],
            "line {n} after inserting {add:?}"
        );
        offset += line.encode_utf16().count();
    }
}

#[test]
fn seeded_checklist_keeps_continuations_and_rechecks_lost_markers() {
    let row = "- [ ] *Visit 🦊\r\n  the museum*\r\n";
    let mut source = row.repeat(96);
    let mut doc = Document::new(FIELD, 1, &source).unwrap().with_markdown();
    let first = 48 * row.len();
    let pos = source[..first].encode_utf16().count();
    let old = doc.markdown().unwrap();
    assert_eq!(old.context(97), 96..98);
    let mut previous = "- [ ] *Visit 🦊";
    for add in [
        "- [x] *Visit 東京",
        "- [ ] [unfinished",
        "1. **visit",
        "+ [ ] *Visit\n  a friend",
        "*Visit",
        "- [ ] *Visit",
        "~~~",
        "- [ ] | heading |\r\n|---|",
        "- [ ] *Visit 🦊",
    ] {
        doc.replace(pos..pos + previous.encode_utf16().count(), add)
            .unwrap();
        source.replace_range(first..first + previous.len(), add);
        previous = add;
        check_styles(&doc, &source, add);
        let view = doc.markdown().unwrap();
        match add {
            "*Visit" => assert_eq!(view.context(97), 94..98),
            "~~~" | "- [ ] | heading |\r\n|---|" => (),
            _ => assert_eq!(view.context(97), 96..98 + add.matches('\n').count()),
        }
    }
    // A join consumes the line break just before an item. Splitting
    // again must restore its own formatting and both surrounding cuts.
    for add in [" ", "\r\n- [ ] new\n", "\n"] {
        let start = pos - 2;
        let at = first - 2;
        doc.replace(start..start + 2, add).unwrap();
        source.replace_range(at..first, add);
        check_styles(&doc, &source, add);
        let view = doc.markdown().unwrap();
        if add == " " {
            assert_eq!(view.context(96), 94..97);
        }
        doc.replace(start..start + add.encode_utf16().count(), "\r\n")
            .unwrap();
        source.replace_range(at..at + add.len(), "\r\n");
        assert_eq!(doc.markdown().unwrap().context(97), 96..98);
    }
    assert_eq!(old.context(97), 96..98);
}

#[test]
fn seeded_section_edits_recheck_the_boundary_before_an_unfinished_span() {
    let row = "## Visit 🦊\r\nmuseum* today\r\n*open\r\n";
    let mut source = row.repeat(64);
    let mut doc = Document::new(FIELD, 1, &source).unwrap().with_markdown();
    let old = doc.markdown().unwrap();
    assert_eq!(old.context(97), 96..99);
    let byte = 32 * row.len();
    let at = source[..byte].encode_utf16().count();
    let mut previous = "## Visit 🦊";
    for (add, start) in [
        ("## Visit 東京", 96),
        ("##Visit", 93),
        ("---", 96),
        ("--", 93),
        ("[^1]: note", 96),
        ("[^1] note", 93),
        ("> # title", 96),
        ("####### invalid", 93),
        ("- [ ] task", 96),
        ("## Visit 🦊", 96),
    ] {
        doc.replace(at..at + previous.encode_utf16().count(), add)
            .unwrap();
        source.replace_range(byte..byte + previous.len(), add);
        previous = add;
        assert_eq!(doc.markdown().unwrap().context(97), start..99, "{add:?}");
        check_styles(&doc, &source, add);
    }
    assert_eq!(old.context(97), 96..99);
}

#[test]
fn seeded_starting_emphasis_stays_within_a_short_section() {
    let section = "## Visits\nReport\non the museum tour\n";
    let mut source = section.repeat(64);
    let mut doc = Document::new(FIELD, 1, &source).unwrap().with_markdown();
    let line = 97;
    let start = section.len() * 32 + "## Visits\n".len();
    for (at, add) in [
        (start, "*"),
        (start + "Report\non the museum".len() + 1, "*"),
    ] {
        assert_eq!(doc.markdown().unwrap().context(line), 96..99);
        doc.replace(at..at, add).unwrap();
        source.insert_str(at, add);
        check_styles(&doc, &source, add);
    }
    let mut view = doc.markdown().unwrap();
    assert!(view.line(line + 1).iter().any(|s| s.italic));
    assert_eq!(view.context(line + 1), 96..99);
}

#[test]
fn seeded_whitespace_ends_emphasis_only_outside_fences() {
    for gap in ["  \n", "\t\r\n", " \u{a0}\u{2003}\n", ">\n", "  > > \t\r\n"] {
        let mut source = format!("*first\n{gap}last*\n\n~~~\n{gap}*code*\n~~~\n");
        let mut doc = Document::new(FIELD, 1, &source).unwrap().with_markdown();
        let before = doc.markdown().unwrap();
        let at = "*first\n".len();
        let mut previous = gap;
        for (add, end) in [
            ("\u{200b}\n", 4),
            (gap, 2),
            ("🦊\r\n", 4),
            (gap, 2),
            ("", 3),
            (gap, 2),
        ] {
            doc.replace(at..at + previous.encode_utf16().count(), add)
                .unwrap();
            source.replace_range(at..at + previous.len(), add);
            previous = add;
            let mut view = doc.markdown().unwrap();
            assert_eq!(view.context(0), 0..end);
            assert_eq!(view.line(0).iter().any(|s| s.italic), add != gap);
            check_styles(&doc, &source, add);
        }
        assert_eq!(before.context(0), 0..2);
        assert_eq!(before.context(2), 2..4);
    }
}

#[test]
fn seeded_empty_quotes_separate_replies_until_they_contain_text() {
    let prefix = "> - *First\r\n";
    let item = format!("{prefix}> note\r\n> reply*\r\n");
    let mut source = item.repeat(80);
    let mut doc = Document::new(FIELD, 1, &source).unwrap().with_markdown();
    let at = 40 * item.len() + prefix.len();
    let mut previous = "> note";
    // A break leaves the reply on its own. With content, keep the
    // whole list item so the parser can pair the emphasis markers.
    for (line, start) in [
        (">", 122),
        (">    > \u{2003}", 122),
        (">     >", 120),
        ("> \u{200b}", 120),
        ("   > >", 122),
        ("    >", 120),
        (&">".repeat(255), 122),
        (&">".repeat(256), 120),
        ("> 🦊", 120),
    ] {
        doc.replace(at..at + previous.encode_utf16().count(), line)
            .unwrap();
        source.replace_range(at..at + previous.len(), line);
        let view = doc.markdown().unwrap();
        assert_eq!(view.context(122).start, start, "{line:?}");
        check_styles(&doc, &source, line);
        previous = line;
    }
}

#[test]
fn seeded_blank_line_inside_an_indexed_markdown_group_splits_the_parse() {
    let row = "museum\n";
    let mut source = row.repeat(128);
    let mut doc = Document::new(FIELD, 1, &source).unwrap().with_markdown();
    let start = 71 * row.len();
    doc.replace(start..start + 6, "   ").unwrap();
    source.replace_range(start..start + 6, "   ");
    assert_eq!(doc.markdown().unwrap().context(72).start, 72);
    assert_eq!(doc.markdown().unwrap().context(71).end, 72);
    check_styles(&doc, &source, "   ");
}

#[test]
fn seeded_inline_delimiters_leave_the_next_markdown_section_independent() {
    let section = "## Today\r\n*unfinished 🦊\r\n";
    let mut source = section.repeat(80);
    let mut doc = Document::new(FIELD, 1, &source).unwrap().with_markdown();
    let header = 40 * section.len();
    let at = source[..header].encode_utf16().count();
    let mut previous = "## Today";
    for (text, local) in [
        ("## Using ```ticks```", true),
        ("## Use ~~~ here", true),
        ("## ```", true),
        ("   ```rust", false),
        ("## Next", true),
        ("   ~~~", false),
        ("## Done", true),
    ] {
        doc.replace(at..at + previous.encode_utf16().count(), text)
            .unwrap();
        source.replace_range(header..header + previous.len(), text);
        let view = doc.markdown().unwrap();
        if local {
            assert_eq!(view.context(81), 80..82, "{text}");
            assert_eq!(view.context(83), 82..84);
        }
        check_styles(&doc, &source, text);
        previous = text;
    }
}

#[test]
fn seeded_closing_fence_restores_independent_markdown_sections() {
    let section = "## Today\r\n*unfinished 🦊\r\n";
    for fence in ["~~~", "   ````"] {
        let prefix = format!("{fence}rust\r\n*code*\r\n");
        let start = prefix.len();
        let mut source = format!("{prefix}{fence}\r\n{}", section.repeat(80));
        let mut doc = Document::new(FIELD, 1, &source).unwrap().with_markdown();
        let old = doc.markdown().unwrap();
        let mut previous = fence;
        for closer in [fence, "   ", fence, "~~", fence, "   ```", fence, "", fence] {
            doc.replace(start..start + previous.len(), closer).unwrap();
            source.replace_range(start..start + previous.len(), closer);
            let mut view = doc.markdown().unwrap();
            if closer == fence {
                assert_eq!(view.context(84), 83..85);
                assert!(view.line(83).iter().any(|s| s.bold));
            } else {
                assert_eq!(view.line(83)[0].rgba, 0x126553ff);
            }
            previous = closer;
            check_styles(&doc, &source, closer);
        }
        assert_eq!(old.context(84), 83..85);
    }
}

#[test]
fn seeded_prose_before_a_fence_keeps_its_own_styles() {
    let section = "## Report\r\n*unfinished 🦊\r\n";
    let prefix = section.repeat(80);
    let start = prefix.encode_utf16().count();
    let mut source = format!("{prefix}~~~rust\r\n*code*\r\n~~~\r\n# After\r\n");
    let mut doc = Document::new(FIELD, 1, &source).unwrap().with_markdown();
    let mut previous = "~~~rust";
    for marker in ["~~~rust", "~~", "~~~\r", "~~~", "    ~~~", "```", "~~~rust"] {
        doc.replace(start..start + previous.len(), marker).unwrap();
        source.replace_range(prefix.len()..prefix.len() + previous.len(), marker);
        let view = doc.markdown().unwrap();
        assert_eq!(view.context(81), 80..82, "{marker}");
        if marker.starts_with("~~~") {
            assert_eq!(view.context(159), 158..160);
        }
        check_styles(&doc, &source, marker);
        previous = marker;
    }

    // Deleting across the opener can make the closer open a new block.
    let cut = 79 * section.len();
    let at = source[..cut].encode_utf16().count();
    let end = source.find("*code*").unwrap();
    doc.replace(at..source[..end].encode_utf16().count(), "## Visit\n")
        .unwrap();
    source.replace_range(cut..end, "## Visit\n");
    check_styles(&doc, &source, "remove opener");
}

#[test]
fn seeded_tables_keep_neighboring_markdown_sections_local() {
    let section = "## Day\r\n*Report* 🦊\r\nStatus *pending\r\n";
    let side = section.repeat(40);
    let table = "City | Visits\r\n-- | --\r\n~~~ | *two*\r\n";
    let mut source = format!("{side}{table}{side}");
    let mut doc = Document::new(FIELD, 1, &source).unwrap().with_markdown();
    let initial = doc.markdown().unwrap();
    assert_eq!(initial.context(61), 60..63);
    assert_eq!(initial.context(122), 122..123);
    assert_eq!(initial.context(184), 183..186);

    let mut replace = |range: std::ops::Range<usize>, add: &str| {
        let units = |at| source[..at].encode_utf16().count();
        doc.replace(units(range.start)..units(range.end), add)
            .unwrap();
        source.replace_range(range, add);
        check_styles(&doc, &source, add);
        doc.markdown().unwrap()
    };
    let after = side.len() + table.len();
    for (offset, line) in [(0, 61), (after, 184)] {
        let at = offset + 20 * section.len() + "## Day\r\n*".len();
        let view = replace(at..at + 1, "X");
        assert_eq!(view.context(line), line - 1..line + 2);
    }
    for (old, next) in [("## Day", "## Day | *more*"), ("## Day | *more*", "## Day")] {
        replace(after..after + old.len(), next);
    }
    let rule = side.len() + "City | Visits\r\n".len();
    for ch in ["X", "-"] {
        replace(rule..rule + 1, ch);
    }
    // Without the table the tildes open a code fence.
    let start = side.len() - 2 * section.len();
    replace(start..rule + "-- | --".len(), "## Join");
    assert_eq!(initial.context(184), 183..186);
}

#[test]
fn seeded_pipe_before_a_table_moves_its_header() {
    let prefix = "A plain line\n".repeat(96);
    let before = "*City Count*";
    let after = "*City | Count*";
    let mut source = format!("{prefix}{before}\n-- | --\n-- | --\nParis | 2\n");
    let mut doc = Document::new(FIELD, 1, &source).unwrap().with_markdown();
    assert_eq!(doc.markdown().unwrap().context(48), 32..64);
    let at = prefix.len();
    for (old, new) in [(before, after), (after, before)] {
        doc.replace(at..at + old.len(), new).unwrap();
        source.replace_range(at..at + old.len(), new);
        check_styles(&doc, &source, new);
    }
}

#[test]
fn seeded_table_rows_keep_cell_styles_until_the_table_ends() {
    let row = "| *Report* | 🦊 [link](url) |\r\n";
    let prefix = format!("Title | Notes\r\n:-- | --:\r\n{}", row.repeat(80));
    let mut source = format!("{prefix}# Name | **bold**\r\n~~~ | *plain*\n{row}## End\n");
    let mut doc = Document::new(FIELD, 1, &source).unwrap().with_markdown();
    let original = doc.markdown().unwrap();
    let at = prefix.encode_utf16().count();
    let mut prior = "# Name | **bold**";
    for (text, table) in [
        ("# Name | **bold**", true),
        ("# *one | two*", true),
        ("| *one\\|two* | [^a]", true),
        ("- [x] 東京 | ~~past~~\n| next | `now`", true),
        ("# Name", false),
        ("# Name | **bold**", true),
        ("", false),
        ("- [ ] *a\\|b*", true),
        ("| end |", true),
    ] {
        doc.replace(at..at + prior.encode_utf16().count(), text)
            .unwrap();
        source.replace_range(prefix.len()..prefix.len() + prior.len(), text);
        prior = text;
        check_styles(&doc, &source, text);
        let mut view = doc.markdown().unwrap();
        assert_eq!(view.context(81), 81..82);
        if table {
            assert_eq!(view.context(82), 82..83);
        }
        let following = 84 + text.matches('\n').count();
        assert_eq!(view.line(following).iter().any(|s| s.italic), table);
    }
    let rule = "Title | Notes\r\n".len();
    doc.replace(rule..rule + 1, "X").unwrap();
    source.replace_range(rule..rule + 1, "X");
    check_styles(&doc, &source, "break the table rule");
    assert_eq!(original.context(82), 82..83);
}

#[test]
fn seeded_literal_pipes_allow_local_edits_until_a_table_forms() {
    let line = "*Report* | Visits\n";
    let mut source = line.repeat(160);
    let mut doc = Document::new(FIELD, 1, &source).unwrap().with_markdown();
    let at = 64 * line.len();
    let rule = "|--|--|\n";
    for add in [rule, ""] {
        let end = if add.is_empty() { at + rule.len() } else { at };
        doc.replace(at..end, add).unwrap();
        source.replace_range(at..end, add);
        check_styles(&doc, &source, add);
        let view = doc.markdown().unwrap();
        if add.is_empty() {
            assert!(view.context(96).len() <= 64);
        } else {
            assert_eq!(view.context(96), 96..97);
        }
    }
}

fn italic(d: &Decoration) -> bool {
    d.italic
}

#[test]
fn seeded_find_italic_uses_the_live_utf16_styles_in_either_direction() {
    let text = "🦊 *one*\r\n\r\n~~~\n*fake*\n~~~\n\n*two*!";
    let mut doc = Document::new(FIELD, 1, text).unwrap().with_markdown();
    let len = doc.units();
    let two = len - 5..len - 2;
    let mut view = doc.markdown().unwrap();
    assert_eq!(view.find_style(0..len, true, false, italic), Some(4..7));
    assert_eq!(
        view.find_style(0..len, true, true, italic),
        Some(two.clone())
    );
    for backward in [false, true] {
        assert_eq!(view.find_style(5..6, true, backward, italic), Some(5..6));
        assert_eq!(view.find_style(4..7, false, backward, italic), None);
        assert_eq!(view.find_style(4..4, true, backward, italic), Some(4..4));
        assert_eq!(view.find_style(7..7, false, backward, italic), Some(7..7));
        assert_eq!(
            view.find_style(6..two.start + 1, false, backward, italic),
            Some(7..two.start)
        );
        assert_eq!(view.find_style(7..two.start, true, backward, italic), None);
    }
    let nested = Document::new(FIELD, 1, "*a **bold** b*")
        .unwrap()
        .with_markdown();
    let mut combined = nested.markdown().unwrap();
    for backward in [false, true] {
        assert_eq!(
            combined.find_style(0..14, true, backward, italic),
            Some(1..13)
        );
        assert_eq!(combined.find_style(2..12, false, backward, italic), None);
    }
    doc.replace(3..4, " ").unwrap();
    assert_eq!(
        doc.markdown()
            .unwrap()
            .find_style(0..len, true, false, italic),
        Some(two)
    );
    assert_eq!(view.find_style(0..len, true, false, italic), Some(4..7));
}

#[test]
fn seeded_italic_search_leaves_plain_groups_at_both_ends() {
    let plain = "ordinary words\n".repeat(128);
    let text = format!("{plain}\n*middle*\n\n{plain}");
    let doc = Document::new(FIELD, 1, &text).unwrap().with_markdown();
    let mut view = doc.markdown().unwrap();
    let start = plain.len() + 2;
    for backward in [false, true] {
        let found = view.find_style(0..doc.units(), true, backward, italic);
        assert_eq!(found, Some(start..start + 6));
        assert_eq!(view.find_style(0..start, true, backward, italic), None);
    }
}

#[test]
fn seeded_weight_and_strike_search_keep_whole_runs() {
    let source = "# North **gate** closed\r\n## South\n\n🦊 ~~past~~ **bold** ~~done~~";
    let doc = Document::new(FIELD, 1, source).unwrap().with_markdown();
    let span = |label: &str| {
        let start = source[..source.find(label).unwrap()].encode_utf16().count();
        start..start + label.encode_utf16().count()
    };
    let mut view = doc.markdown().unwrap();
    let mut check = |style: fn(&Decoration) -> bool, labels: &[&str]| {
        let mut find = |at, set, back| view.find_style(at, set, back, style);
        let mut before = 0;
        for &label in labels {
            let range = span(label);
            assert_eq!(find(before..doc.units(), true, false), Some(range.clone()));
            assert_eq!(find(0..range.end, true, true), Some(range.clone()));
            for back in [false, true] {
                assert_eq!(find(range.clone(), false, back), None);
                assert_eq!(
                    find(before..range.start, false, back),
                    Some(before..range.start)
                );
                for (p, set) in [(range.start, true), (range.end, false)] {
                    assert_eq!(find(p..p, set, back), Some(p..p));
                    assert_eq!(find(p..p, !set, back), None);
                }
            }
            before = range.end;
        }
        assert_eq!(find(before..doc.units(), true, false), None);
    };
    check(|d| d.bold, &["North **gate** closed", "South", "bold"]);
    check(|d| d.strike, &["past", "done"]);
}

#[test]
fn seeded_cached_groups_keep_plain_carets_and_heading_weight() {
    let source = "plain\nwords\n\n## North\n## South";
    let doc = Document::new(FIELD, 1, source).unwrap().with_markdown();
    let mut view = doc.markdown().unwrap();
    let bold = |d: &Decoration| d.bold;
    for backward in [false, true] {
        assert!(view.line(0).is_empty());
        assert_eq!(view.find_style(7..7, false, backward, bold), Some(7..7));
        assert_eq!(view.find_style(7..7, true, backward, bold), None);
        let start = source.find("North").unwrap();
        let last = source.find("South").unwrap();
        view.line(3);
        let word = if backward { last } else { start };
        assert_eq!(
            view.find_style(0..doc.units(), true, backward, bold),
            Some(word..word + 5)
        );
    }
}
