use super::*;

/// The scripts of a flow by the search the index replaces: a closing bracket reads
/// the open brackets from the innermost for the one it closes, and takes off that
/// one and every one inside it; or, `forgetful`, leaves those inside it open.
fn searched(flow: &Flow, forgetful: bool) -> (Vec<Script>, usize) {
    let mut out = vec![Script::Common; flow.cells.len()];
    let mut open: Vec<(char, usize)> = vec![];
    let mut choices: Vec<Script> = vec![];
    let (mut start, mut committed) = (0, 0);
    for (i, c) in flow.cells.iter().enumerate() {
        let mut allowed = script_extensions(c.ch()).to_vec();
        allowed.retain(|s| specific(*s));
        match bidi_bracket(c.ch()) {
            Some((partner, BidiBracketType::Open)) => open.push((partner, i)),
            Some((_, BidiBracketType::Close)) => {
                if let Some(j) = open.iter().rposition(|&(p, _)| p == c.ch()) {
                    let k = open[j].1;
                    match forgetful {
                        true => drop(open.remove(j)),
                        false => open.truncate(j),
                    }
                    if k < start && specific(out[k]) {
                        allowed = vec![out[k]]
                    }
                }
            }
            None => {}
        }
        if allowed.is_empty() {
            continue;
        }
        let joint: Vec<_> = choices
            .iter()
            .copied()
            .filter(|s| allowed.contains(s))
            .collect();
        if choices.is_empty() {
            choices = allowed
        } else if joint.is_empty() {
            out[start..i].fill(choices[0]);
            start = i;
            choices = allowed
        } else {
            choices = joint
        }
        if specific(script(c.ch())) {
            committed = flow.byte(i + 1)
        }
    }
    out[start..].fill(choices.first().copied().unwrap_or(Script::Common));
    (out, committed)
}

/// Whether the itemizer gives `text` the scripts the search gives it.
fn agrees_with(text: &str, forgetful: bool) -> bool {
    let items = crate::items::Items::plain(text);
    let flow = crate::whitespace::phase_one(&items, &[TextStyle::default()]);
    let (found, committed) = crate::work::finish(scripts(&flow, &mut Default::default()));
    let found = match found {
        Scripts::Uniform(s) => vec![s; flow.cells.len()],
        Scripts::PerCell(v) => v,
    };
    (found, committed) == searched(&flow, forgetful)
}
fn agrees(text: &str) -> bool {
    agrees_with(text, false)
}

/// The itemizer's own loop gives every paragraph the scripts the search gave it.
/// A bracket's script is the one its pair began in only where a run of another
/// script lies between the two, so the paragraphs are of brackets and of letters
/// of two scripts: every one of six of three pairs of brackets, a Latin and a
/// Hebrew letter, 262,144 of them, in which brackets close none, nest, cross and
/// are left open. Seeded by a search that leaves open the brackets inside the one
/// it closes, with which the itemizer disagrees.
#[test]
fn the_itemizer_gives_the_scripts_a_search_of_the_open_brackets_gives() {
    const SYMBOLS: [char; 8] = ['(', ')', '[', ']', '{', '}', 'a', '\u{5d0}'];
    let paragraph = |mut code: usize| {
        let mut text = String::new();
        for _ in 0..6 {
            text.push(SYMBOLS[code % 8]);
            code /= 8;
        }
        text
    };
    let all = 8usize.pow(6);
    assert!((0..all).all(|code| agrees(&paragraph(code))));
    let refused = (0..all).filter(|&code| !agrees_with(&paragraph(code), true));
    let refused = refused.count();
    assert!(refused > 0, "the seed is not refused");
    println!("the seeded search is refused by {refused} paragraphs");
}

/// The open brackets are written in parts of 256, and a closing bracket takes off
/// every bracket inside the one it closes, across parts: at each depth about a
/// part's edge, a run of open brackets of one script closed from outside by a
/// bracket of another gives the scripts the search gives, as do brackets a script
/// extension names, a bracket whose pair is its canonical equivalent, and a
/// closing bracket that closes nothing over a stack of more than a part.
#[test]
fn the_itemizer_agrees_with_the_search_across_parts_and_script_extensions() {
    for depth in [1, 255, 256, 257, 511, 512, 513, 1_025] {
        for inner in ["(", "[(", "\u{5d0}(", "(\u{3b1}"] {
            let nested = inner.repeat(depth);
            for tail in [")a", "]a", "}a", "\u{5d0}}a)", ")\u{5d0}]a}", "}}\u{3b1}"] {
                let text = format!("a{{{nested}\u{5d0}{tail}");
                assert!(agrees(&text), "{depth} of {inner:?} and {tail:?}");
            }
        }
    }
    for text in [
        "\u{3042}\u{3010}\u{3001}a\u{30fc}\u{3011}\u{30a2}",
        "a\u{ff08}\u{3001}\u{4e00}\u{30fc}\u{ff09}\u{3042}(\u{3001})",
        "\u{915}(\u{951}a)\u{951}[\u{915}\u{951}]\u{5d0}",
        "a\u{2329}\u{5d0}\u{3009}b\u{3008}\u{5d0}\u{232a}c",
        "\u{5d0}\u{3008}a\u{2329}b\u{232a}\u{3009}\u{5d0}",
    ] {
        assert!(agrees(text), "{text:?}");
    }
}

#[test]
fn ascii_uniform_scripts_skip_per_cell_allocation_and_match_search() {
    for (text, expected) in [
        ("12345-67890 (.,:;!)", Script::Common),
        ("fn optimize(x: usize) -> usize { x + 1 }", Script::Latin),
        (&"abc123 ".repeat(80), Script::Latin),
    ] {
        assert!(agrees(text), "ASCII mismatch for {text:?}");
        let items = crate::items::Items::plain(text);
        let flow = crate::whitespace::phase_one(&items, &[TextStyle::default()]);
        let (found, _) = crate::work::finish(scripts(&flow, &mut Default::default()));
        assert!(
            matches!(found, Scripts::Uniform(s) if s == expected),
            "expected Scripts::Uniform({expected:?}) for {text:?}"
        );
    }
}
