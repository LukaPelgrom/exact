use exact_piece_table::{ceilings, is_counted, source_lines, transition, validate};

#[test]
fn production_java_counts_and_java_fixtures_do_not() {
    assert!(is_counted("shell/java/Activity.java"));
    assert_eq!(
        source_lines("shell/java/Activity.java", "class Activity {\n}\n"),
        2
    );
    assert!(!is_counted("shell/tests/jvm/Activity.java"));
    assert!(!is_counted("shell/java/tests/Activity.java"));
}

#[test]
fn rust_source_counts_strings_and_code_after_comments() {
    let text = concat!(
        "/* nested /* block */\n */ fn first() {} // trailing comment\n",
        "const RAW: &str = r##\"first\n/*\n\"# inside\n\"##;\n",
        "const COOKED: &str = \"an escaped quote: \\\"\n// string data\n\";\n",
        "const QUOTE: char = '\\\"'; // trailing comment\n",
        "// whole comment\n\nfn last() {}\n",
    );
    assert_eq!(source_lines("p/src/lib.rs", text), 10);
}

#[test]
fn a_character_or_raw_identifier_can_touch_the_next_string_token() {
    let source = r###"macro_rules! accept { ($($tokens:tt)*) => {} }
accept!('a'"' /*
inside");
accept!(r#r"a\"
/*
closing");
fn later() {}
"###;
    assert_eq!(source_lines("p/src/lib.rs", source), 7);
}

fn piece(growths: &str) -> String {
    format!("[[piece]]\npath='leaf'\nceiling=10\ngrow=[\n{growths}]\n")
}

#[test]
fn insertions_preserve_old_order_and_refuse_each_seed() {
    let before = piece("[2, 'first'],\n[3, 'second'],\n");
    let inserted =
        piece("[4, 'before'],\n[2, 'first'],\n[5, 'between'],\n[3, 'second'],\n[6, 'after'],\n");
    transition(&before, &inserted).unwrap();
    for seed in [
        before.replace("2, 'first'", "4, 'first'"),
        before.replace("'first'", "'edited'"),
        piece("[3, 'second'],\n"),
        piece("[3, 'second'],\n[2, 'first'],\n"),
        piece("[2, 'first'],\n[2, 'first'],\n[3, 'second'],\n"),
        before.replace("ceiling=10", "ceiling=11"),
    ] {
        assert!(transition(&before, &seed)
            .unwrap_err()
            .contains("piece[leaf]"));
    }
}

#[test]
fn seeded_growth_shapes_and_sums_are_refused_by_row() {
    for seed in [
        "grow=''",
        "grow=[1]",
        "grow=[[1]]",
        "grow=[[1,'',3]]",
        "grow=[[1,' ']]",
        "grow=[['1','reason']]",
        "grow=[[1,'reason'],[1,'reason']]",
        "grow=[[-11,'too low']]",
        "grow=[[9223372036854775807,'overflow'],[9223372036854775807,'overflow again']]",
        "ceiling=12",
    ] {
        let error = validate(&format!("[[piece]]\npath='leaf'\nceiling=10\n{seed}\n")).unwrap_err();
        assert!(error.contains("piece[leaf]"), "{seed}: {error}");
    }
    let error = validate("[[piece]]\nceiling=10\nceiling=12\npath='leaf'\n").unwrap_err();
    assert!(error.contains("piece[leaf]"), "{error}");
    let text = "[[piece]]\npath='leaf'\nceiling=10\ngrow=[[3,'extension'],[-2,'deletion']]\n";
    assert_eq!(ceilings(text).unwrap()["leaf"], 11);
}

#[test]
fn a_fold_is_exact_and_isolated() {
    let before = "[[piece]]\npath='leaf'\nceiling=10\ngrow=[[2,'extension']]\n";
    let folded = "[[piece]]\npath='leaf'\nceiling=12\ngrow=[]\n";
    transition(before, folded).unwrap();
    for seed in [
        folded.replace("12", "13"),
        format!("{folded}check='changed'\n"),
        before.replace("extension", "rewritten"),
    ] {
        assert!(transition(before, &seed)
            .unwrap_err()
            .contains("piece[leaf]"));
    }
}

#[test]
fn rust_source_fast_paths_handle_slashes_quotes_and_raw_strings() {
    let text = concat!(
        "    // indented comment\n",
        "\t  \n",
        "let x = a / b;\n",
        "let s = \"hello\"; // inline\n",
        "/* single line block */\n",
        "/* block */ let y = 1;\n",
        "let r = r#\"line1\n\n    // not a comment\n\"#;\n",
        "let s = \"line1\n    path/file\n\";\n",
    );
    assert_eq!(source_lines("p/src/lib.rs", text), 9);
}
