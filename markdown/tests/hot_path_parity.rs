//! Parity and edge-case tests for inline fast paths, scratch reuse, footnote
//! scan caching, in-place hidden merging, wire serialization, and atom matching.

#[path = "../../layout/api/tests/support/allocations.rs"]
mod allocations;

use exact_markdown::{
    pieces, style, style_with, wire, Atoms, ParagraphKind, Range, BOLD, CODE, IMAGE, ITALIC, LINK,
    MARKER, STRIKE,
};

#[test]
fn plain_text_fast_path_and_inline_trigger_boundaries_match_expected() {
    let cases = [
        "Plain ASCII paragraph with punctuation, numbers 12345, and colons: not a URL.",
        "Almost a link http:/example.com or https:/bad or lone ! exclamation.",
        "Multi-line plain\nparagraph with unicode café 日本語 🚀 and colons: ok.",
        "Emphasis only **bold** and *italic* and _under_ and ~~strike~~ without brackets.",
        "Nested ***bold italic*** and escaped \\*literal\\* without brackets.",
        "Bare URL https://example.org/a/b?c=1 and http://localhost:8080/test in prose.",
        "Inline `code` and [link](https://example.org) and ![img](https://example.org/a.png).",
    ];
    for src in cases {
        let s = style(src, None);
        assert_eq!(s.paragraphs.len(), 1, "single paragraph for {src:?}");
        if src.starts_with("Plain") || src.starts_with("Almost") || src.starts_with("Multi-line") {
            assert!(s.spans.is_empty(), "expected no spans for {src:?}");
            assert!(s.hidden.is_empty(), "expected no hidden ranges for {src:?}");
            assert!(s.links.is_empty(), "expected no links for {src:?}");
            assert!(
                s.delimiters.is_empty(),
                "expected no delimiters for {src:?}"
            );
        }
    }

    let emph = style("Emphasis **bold** and *italic* and ~~strike~~.", None);
    assert_eq!(emph.spans.len(), 3);
    assert_eq!(emph.spans[0].style, BOLD);
    assert_eq!(emph.spans[1].style, ITALIC);
    assert_eq!(emph.spans[2].style, STRIKE);
    assert_eq!(emph.delimiters.len(), 3);

    let bare = style("See https://example.org/path.", None);
    assert_eq!(bare.spans.len(), 1);
    assert_eq!(bare.spans[0].style, LINK);
    assert_eq!(bare.spans[0].href, "https://example.org/path");
}

#[test]
fn reused_scratch_buffers_do_not_leak_across_mixed_blocks() {
    let doc = concat!(
        "Plain paragraph one.\n\n",
        "Complex **bold** `code` [link](https://example.org/1) [^a].\n\n",
        "Plain paragraph two after complex.\n\n",
        "Only *italic* without brackets.\n\n",
        "> Quote line with `tick` and **strong**\n\n",
        "A | B\n--- | ---\n**c1** | `c2`\n\n",
        "```rust\nlet x = **not bold**;\n```\n\n",
        "[^a]: Footnote body with *em*.\n\n",
        "Final plain paragraph."
    );

    let full = style(doc, None);
    assert_eq!(full.paragraphs.len(), 11);
    assert_eq!(full.paragraphs[0].kind, ParagraphKind::Body);
    assert_eq!(full.paragraphs[2].kind, ParagraphKind::Body);
    assert_eq!(full.paragraphs[10].kind, ParagraphKind::Body);
    assert_eq!(full.footnotes.len(), 1);
    assert_eq!(full.footnotes[0].label, "a");
    assert_eq!(full.footnotes[0].ordinal, 1);

    // Ensure revealed selection on the footnote block produces MARKER spans identically.
    let fn_offset = doc.find("[^a]").unwrap() as u32;
    let revealed = style(doc, Some(Range::caret(fn_offset)));
    assert!(revealed.spans.iter().any(|s| s.style & MARKER != 0));
    assert_eq!(revealed.footnotes.len(), 1);
    assert_eq!(revealed.footnotes[0].ordinal, 1);

    // Hidden ranges must remain strictly sorted and non-overlapping after in-place merge.
    for w in full.hidden.windows(2) {
        assert!(
            w[0].end < w[1].start,
            "overlapping or unmerged hidden: {w:?}"
        );
    }
}

#[test]
fn every_form_of_blank_line_puts_a_gap_between_list_items() {
    for (source, gaps) in [
        ("- a\n- b", 0),
        ("- a\r\n- b", 0),
        ("> - a\n> - b", 0),
        ("- a\n  more\n- b", 0),
        ("- a\n\n- b", 1),
        ("- a\r\n\r\n- b", 1),
        ("- a\n \t\n- b", 1),
        ("> - a\n>\n> - b", 1),
    ] {
        let found = pieces(source)
            .iter()
            .filter(|p| p.text == "\n" && p.scale < 1.0)
            .count();
        assert_eq!(found, gaps, "{source:?}");
    }
}

#[test]
fn wire_styled_and_json_string_escape_control_chars_and_unicode() {
    let mut out = String::new();
    wire::json_string(&mut out, "a\"b\\c\nd\x00e\x1ff\t\r🚀");
    assert_eq!(out, r#""a\"b\\c\nd\u0000e\u001ff\u0009\u000d🚀""#);

    let doc = "# Heading\n\n- [x] **Done** with `code` and [ref](https://ex.org/a\"b)[^1]\n\n[^1]: note\n";
    let styled = style(doc, None);
    let json = wire::styled(&styled);
    assert!(json.starts_with(r#"{"p":[["#));
    assert!(json.contains(r#""s":["#));
    assert!(json.contains(r#""h":["#));
    assert!(json.contains(r#""r":["#));
    assert!(json.contains(r#"https://ex.org/a\"b"#));
    assert!(json.contains(r#","1"]"#));
    assert!(styled.spans.iter().any(|s| s.style == CODE));
}

#[test]
fn atoms_case_insensitive_scheme_relative_and_prefix_parity() {
    let atoms = Atoms::parse(
        r##"[{"name":"mention","link":"mention:","role":"button"},{"name":"rel","link":"relative","role":"link"},{"name":"tag","prefix":"#@","role":"button"}]"##,
        r##"[{"source":"[Doc](notes/a.md)","label":"Notes A"},{"source":"@team","label":"Team"},{"source":"#fast","label":""}]"##,
    );
    let src = "Ping @team on #fast and [Team](MENTION:team) plus [Doc](notes/a.md) and @unknown ";
    let styled = style_with(src, None, &atoms);
    assert_eq!(styled.atoms.len(), 4);
    let labels: Vec<&str> = styled.atoms.iter().map(|a| a.label.as_str()).collect();
    assert_eq!(labels, vec!["Team", "fast", "Team", "Notes A"]);
    assert_eq!(styled.atoms[2].href, "MENTION:team");
    assert_eq!(styled.atoms[3].href, "notes/a.md");
}

#[test]
fn colons_without_slashes_do_not_rescan_the_line() {
    use std::time::{Duration, Instant};

    let check = |line: &str| {
        let source = format!("{line}\nSee https://example.org");
        let start = Instant::now();
        let styled = style(&source, None);
        let elapsed = start.elapsed();
        assert_eq!(styled.spans.len(), 1);
        assert_eq!(styled.spans[0].href, "https://example.org");
        elapsed
    };
    let plain = "a".repeat(40_000);
    let colons = ":".repeat(plain.len());
    // Allow for scheduling delays on shared machines.
    for _ in 0..3 {
        let limit = check(&plain).max(Duration::from_millis(1)) * 16;
        if check(&colons) <= limit {
            return;
        }
    }
    panic!("a line of colons repeatedly took over 16 times as long as plain text");
}

#[test]
fn nested_emphasis_costs_no_more_than_the_same_marks_in_a_row() {
    use std::time::{Duration, Instant};

    const MARKS: usize = 20_000;
    let time = |source: &str| {
        let start = Instant::now();
        let styled = style(source, None);
        let elapsed = start.elapsed();
        assert_eq!(styled.delimiters.len(), MARKS);
        assert!(styled.spans.iter().all(|s| s.style == ITALIC));
        elapsed
    };
    let row = "*a* ".repeat(MARKS);
    let nested = "*a ".repeat(MARKS) + &"b* ".repeat(MARKS);
    // Allow for scheduling delays on shared machines.
    for _ in 0..3 {
        let limit = time(&row).max(Duration::from_millis(1)) * 8;
        if time(&nested) <= limit {
            return;
        }
    }
    panic!("nested emphasis repeatedly took over 8 times as long as the same marks in a row");
}

#[test]
fn a_closing_mark_leaves_the_styles_and_link_of_the_marks_around_it() {
    let source = "*a **b *c* d** [e ![f](g.png) h](https://i) j*";
    let styled = style(source, None);
    let spans: Vec<_> = styled
        .spans
        .iter()
        .map(|s| {
            let text = &source[s.range.start as usize..s.range.end as usize];
            (text, s.style, s.href.as_str())
        })
        .collect();
    assert_eq!(
        spans,
        [
            ("a ", ITALIC, ""),
            ("b ", ITALIC | BOLD, ""),
            ("c", ITALIC | BOLD, ""),
            (" d", ITALIC | BOLD, ""),
            (" ", ITALIC, ""),
            ("e ", ITALIC | LINK, "https://i"),
            ("f", ITALIC | LINK | IMAGE, "g.png"),
            (" h", ITALIC | LINK, "https://i"),
            (" j", ITALIC, ""),
        ]
    );
}

#[test]
fn escaped_atom_labels_use_space_proportional_to_the_line() {
    let atoms = Atoms::parse(
        r#"[{"name":"mention","prefix":"@"}]"#,
        r#"[{"source":"@\"a\\\"b\""}]"#,
    );
    let allocated = |n| {
        let line = r#"@"a\"b" "#.repeat(n);
        let (styled, _, bytes, _) = allocations::measure(|| style_with(&line, None, &atoms));
        assert_eq!(styled.atoms.len(), n);
        assert!(styled.atoms.iter().all(|a| a.label == "a\"b"));
        bytes
    };
    let small = allocated(256);
    let large = allocated(1024);
    assert!(
        large <= 5 * small,
        "{small} to {large} bytes for four times the text"
    );
}

#[test]
fn spoken_allocates_only_the_result_and_reads_atom_names() {
    let atoms = Atoms::parse(
        r#"[{"name":"mention","prefix":"@"}]"#,
        r#"[{"source":"@team","ariaLabel":"the team"}]"#,
    );
    let runs = exact_markdown::pieces_with("**Ask** @team about [this](topic)", &atoms);
    let (text, count, _, _) = allocations::measure(|| exact_markdown::spoken(&runs));
    assert_eq!(text, "Ask the team about this");
    assert_eq!(count, 1);
}

#[test]
fn a_caret_skips_allocations_for_unrelated_blocks() {
    let calls = |n| {
        let side = "- [ ] item\n\n".repeat(n);
        let source = format!("{side}**here**\n\n{side}");
        let caret = Range::caret(side.len() as u32 + 3);
        let (state, count, _, _) =
            allocations::measure(|| exact_markdown::selection(&source, caret));
        assert_eq!(state.formats, "bold");
        count
    };
    assert_eq!(calls(1024), calls(1));
}

#[test]
fn a_unicode_edit_builds_only_one_document_offset_table() {
    let source = "猫🌱".repeat(1024);
    let (edit, _, bytes, _) = allocations::measure(|| {
        exact_markdown::edit(&source, Range::caret(3), exact_markdown::Command::Indent)
    });
    assert_eq!(edit.selection, Range::caret(5));
    assert_eq!(edit.apply(&source), format!("  {source}"));
    // One u32 per source byte plus the short edit and its ranges.
    assert!(bytes <= 4 * source.len() + 1024, "{bytes} bytes");
}
