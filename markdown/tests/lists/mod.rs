//! List markers (CommonMark 0.31.2 §5.2).

use super::*;

/// The marker takes up to four columns. A wider gap leaves all but its
/// first space or tab in the text.
#[test]
fn spaces_and_tabs_after_a_list_marker_are_not_text() {
    use ParagraphKind::{Body, Bullet, Ordered, Rule, Task};
    for (source, kind, text) in [
        ("-\titem", Bullet, "• item"),
        ("- \titem", Bullet, "• item"),
        ("-   item", Bullet, "• item"),
        ("-    item", Bullet, "• item"),
        ("  -\titem", Bullet, "◦ item"),
        ("> -\titem", Bullet, "▎ • item"),
        ("> -\t   [x] done", Task(true), "▎ ☑ done"),
        ("> - \titem", Bullet, "▎ • \titem"),
        ("1.\titem", Ordered, "1. item"),
        ("1.  item", Ordered, "1. item"),
        ("-  [ ] task", Task(false), "☐ task"),
        ("-\t[x] done", Task(true), "☑ done"),
        ("- [x]\tdone", Task(true), "☑ done"),
        ("-     code", Bullet, "•     code"),
        ("-\t  code", Bullet, "•   code"),
        ("-     [ ] code", Bullet, "•     [ ] code"),
        ("-   ", Bullet, "• "),
        ("-item", Body, "-item"),
        ("- [x]done", Bullet, "• [x]done"),
        ("-\t-\t-", Rule, "──────────"),
    ] {
        assert_eq!(style(source, None).paragraphs[0].kind, kind, "{source:?}");
        let drawn: String = pieces(source).iter().map(|p| p.text.as_str()).collect();
        assert_eq!(drawn, text, "{source:?}");
    }
}

/// A bare marker, or a number other than 1, on a paragraph's later line goes on
/// with the paragraph (CommonMark 0.31.2 §5.2, example 304). Return after such a
/// number starts a plain line. Return after a marker alone takes it back.
#[test]
fn only_an_item_numbered_one_interrupts_a_paragraph() {
    use ParagraphKind::{Body, Bullet, Heading, Ordered, Task};
    let kinds = |source: &str| -> Vec<ParagraphKind> {
        style(source, None)
            .paragraphs
            .into_iter()
            .map(|p| p.kind)
            .collect()
    };
    for source in [
        "The number of windows in my house is\n14.  The number of doors is 6.",
        "Released in\n2024. It was great.",
        "foo\n2) bar",
        "foo\n0. bar",
        "foo\n   2. bar",
        "foo\n14.",
        "foo\n14. ",
        "foo\n2. [x] done",
        "foo\n1.",
        "foo\n*",
        "foo\n-",
        "> foo\n> 2. bar",
    ] {
        assert_eq!(kinds(source), [Body], "{source:?}");
    }
    for (source, want) in [
        ("foo\n1. bar", [Body, Ordered]),
        ("foo\n1) bar", [Body, Ordered]),
        ("foo\n- bar", [Body, Bullet]),
        ("foo\n- [ ] task", [Body, Task(false)]),
        ("foo\n- [ ] ", [Body, Task(false)]),
        ("foo\n1. ", [Body, Ordered]),
        ("foo\n* ", [Body, Bullet]),
        ("> foo\n2. bar", [Body, Ordered]),
        ("- a\nb\n3. c", [Bullet, Ordered]),
        ("1. a\nb\n7. c", [Ordered, Ordered]),
        ("foo\n\n2. bar", [Body, Ordered]),
        ("# h\n2. x", [Heading(1), Ordered]),
    ] {
        assert_eq!(kinds(source), want, "{source:?}");
    }
    let released = "Released in\n2024. It was great.";
    assert_eq!(
        run(&format!("{released}|"), Command::Newline),
        format!("{released}\n|")
    );
    assert_eq!(
        run("> foo\n> 2. bar|", Command::Newline),
        "> foo\n> 2. bar\n> |"
    );
    assert_eq!(run("foo\n1. bar|", Command::Newline), "foo\n1. bar\n2. |");
    // A new empty first item leaves the rest of the list a list.
    let empty = run("foo\n1. |bar\n2. baz", Command::Newline);
    assert_eq!(empty, "foo\n1. \n2. |bar\n3. baz");
    let after = kinds(&empty.replace('|', ""));
    assert_eq!(after, [Body, Ordered, Ordered, Ordered]);
    // Counting on from a new item stops at a paragraph.
    assert_eq!(
        run("1. a|\n   # b\n   foo\n2024. It was", Command::Newline),
        "1. a\n2. |\n   # b\n   foo\n2024. It was"
    );
    // Return and the same command take back a marker without text.
    assert_eq!(run("foo\n-|", Command::Newline), "foo\n|");
    assert_eq!(run("foo\n- |", Command::Newline), "foo\n|");
    assert_eq!(run("foo\n- |", Command::Bullet), "foo\n|");
    assert_eq!(run("foo\n- [ ] |", Command::Newline), "foo\n|");
    // No command takes the paragraph's number for a marker.
    assert_eq!(run("foo\n14.|", Command::Newline), "foo\n14.\n|");
    for (command, want) in [
        (Command::Bullet, "foo\n- 2024. It| was"),
        (Command::Ordered, "foo\n1. 2024. It| was"),
        (Command::Heading(2), "foo\n## 2024. It| was"),
    ] {
        assert_eq!(run("foo\n2024. It| was", command), want);
    }
    assert_eq!(
        run("foo\n|2024. It| was", Command::Bold),
        "foo\n**|2024. It|** was"
    );
}
