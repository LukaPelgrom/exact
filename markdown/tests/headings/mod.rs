//! ATX headings (CommonMark 0.31.2 §4.2).

use super::*;

fn kinds(source: &str) -> Vec<ParagraphKind> {
    let styled = style(source, None);
    styled.paragraphs.into_iter().map(|p| p.kind).collect()
}

#[test]
fn a_heading_takes_up_to_three_spaces_of_indent() {
    // Example 68; four spaces (example 69) would be indented code, which this
    // dialect reads as a paragraph.
    let source = " ### foo\n\n  ## foo\n\n   # foo\n\n    # foo";
    assert_eq!(
        kinds(source),
        [
            ParagraphKind::Heading(3),
            ParagraphKind::Heading(2),
            ParagraphKind::Heading(1),
            ParagraphKind::Body,
        ]
    );
    assert_eq!(hidden(source, None), [" ### ", "  ## ", "   # "]);
    assert_eq!(plain(source), "foo\n\nfoo\n\nfoo\n\n    # foo");
    // A command leaves the indent where it is.
    assert_eq!(run("   ## a tit|le", Command::Heading(2)), "   a tit|le");
    assert_eq!(run("   ## a tit|le", Command::Heading(1)), "   # a tit|le");
}

#[test]
fn toggling_an_empty_heading_preserves_the_indent_and_crlf() {
    let source = "   ##\r\nnext";
    assert_eq!(
        kinds(source),
        [ParagraphKind::Heading(2), ParagraphKind::Body]
    );
    assert_eq!(hidden(source, None), ["   ##"]);
    assert_eq!(run("   |\r\nnext", Command::Heading(2)), "   ## |\r\nnext");
    assert_eq!(run("   ##|\r\nnext", Command::Heading(2)), "   |\r\nnext");
}

#[test]
fn a_tab_after_a_headings_hashes_opens_it() {
    let source = "#\tfoo\n\n## \tbar";
    assert_eq!(
        kinds(source),
        [ParagraphKind::Heading(1), ParagraphKind::Heading(2)]
    );
    assert_eq!(hidden(source, None), ["#\t", "## \t"]);
    assert_eq!(plain(source), "foo\n\nbar");
    assert_eq!(run("#\tfo|o", Command::Heading(1)), "fo|o");
}
