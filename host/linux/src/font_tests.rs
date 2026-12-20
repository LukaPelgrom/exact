use super::*;

// An independent, deliberately slow oracle builds each candidate in full.
fn reference(text: &str, limit: Option<u32>, space: WhiteSpace) -> Vec<(String, u32)> {
    let keep = matches!(space, WhiteSpace::Pre | WhiteSpace::PreWrap);
    let paragraphs = if keep || space == WhiteSpace::PreLine {
        text.split('\n').collect()
    } else {
        vec![text]
    };
    let mut out = Vec::new();
    for paragraph in paragraphs {
        let pieces: Vec<_> = if keep {
            paragraph.split_inclusive(' ').collect()
        } else {
            paragraph.split_ascii_whitespace().collect()
        };
        let mut line = String::new();
        for piece in pieces {
            let gap = if keep || line.is_empty() { "" } else { " " };
            let trial = format!("{line}{gap}{piece}");
            if !line.is_empty()
                && !matches!(space, WhiteSpace::Pre | WhiteSpace::Nowrap)
                && limit.is_some_and(|w| width(trial.trim_end()) > w)
            {
                let ink = width(line.trim_end());
                out.push((line, ink));
                line = piece.to_owned();
            } else {
                line = trial;
            }
        }
        let ink = width(line.trim_end());
        out.push((line, ink));
    }
    out
}

#[test]
fn seeded_line_advance_keeps_spaces_and_exact_breaks() {
    use WhiteSpace::*;
    for space in [Normal, Nowrap, Pre, PreWrap, PreLine] {
        for text in [
            "",
            "\n",
            "\n\n a\n",
            "  ",
            " a  b c  ",
            "w i W i",
            "\t   a\tb\r\nc\u{a0}  d",
            "a \u{2003} b",
            "ab \t  窓 X",
            "oversize   word \n   \n",
            "🚀 a \u{a0} ",
            "i\t \n \n \n tail ",
        ] {
            for limit in (0..=width(text) + 1).map(Some).chain([None]) {
                let mut actual = Vec::new();
                each_line(text, limit, space, |line, ink| {
                    actual.push((line.to_owned(), ink));
                    true
                });
                assert_eq!(
                    actual,
                    reference(text, limit, space),
                    "{space:?} {text:?} {limit:?}"
                );
            }
        }
    }
}
