//! Syntax, desugaring, and formatter round-trip tests for LLP 1259.000 & 1259.002.

use contract_syntax::fmt_slate::format_slate;
use contract_syntax::{parse, Expr, Node};

#[test]
fn option_predicates_desugar_and_round_trip() {
    let src = "component App:\n  state x: string? = none\n  derive has = x.isSome()\n  derive empty = x.isNone()\n  view:\n    text (has ? \"y\" : \"n\")\n";
    let file = parse(src).expect("parse option predicates");
    let c = &file.components[0];
    assert!(matches!(c.derives[0].expr, Expr::Match { .. }));
    assert!(matches!(c.derives[1].expr, Expr::Match { .. }));

    // Formatter round-trip stays lossless.
    let formatted = format_slate(src).expect("format option predicates");
    assert!(formatted.contains("x.isSome()"), "{formatted}");
    assert!(formatted.contains("x.isNone()"), "{formatted}");

    // Non-zero arguments fail closed (P13).
    let bad = "component App:\n  state x: string? = none\n  derive has = x.isSome(1)\n  view:\n    text \"x\"\n";
    assert!(parse(bad).is_err(), "isSome(1) must fail closed");
}

#[test]
fn list_helpers_desugar_hygienically_and_fail_closed() {
    let src = "component App:\n  state xs: number[8] = []\n  action a:\n    xs = xs.prepend(1, 8)\n  action b:\n    xs = xs.toggle(1, 8).toggle(2, 8)\n  action c:\n    xs = xs.append(3)\n  view:\n    text \"ok\"\n";
    let file = parse(src).expect("parse list helpers");
    assert_eq!(file.components[0].actions.len(), 3);

    // Formatter round-trip stays lossless.
    let formatted = format_slate(src).expect("format list helpers");
    assert!(formatted.contains("xs.prepend(1, 8)"), "{formatted}");
    assert!(
        formatted.contains("xs.toggle(1, 8).toggle(2, 8)"),
        "{formatted}"
    );
    assert!(formatted.contains("xs.append(3)"), "{formatted}");

    // Without a cap, in an action, a derive and parentheses (§2).
    let src = "component App:\n  state xs: number[] = []\n  derive ys = (xs.toggle(2))\n  action a:\n    xs = xs.toggle(1)\n  view:\n    text \"ok\"\n";
    let file = parse(src).expect("parse toggle without a cap");
    assert!(matches!(
        file.components[0].derives[0].expr,
        Expr::Let { .. }
    ));
    let formatted = format_slate(src).expect("format toggle without a cap");
    assert!(formatted.contains("xs = xs.toggle(1)"), "{formatted}");
    assert!(formatted.contains("(xs.toggle(2))"), "{formatted}");

    // Negative cases (P13): 2-arg append, cap <= 0, non-literal cap.
    for bad in [
        "component App:\n  state xs: number[] = []\n  action a:\n    xs = xs.append(1, 8)\n  view:\n    text \"x\"\n",
        "component App:\n  state xs: number[] = []\n  action a:\n    xs = xs.prepend(1, 0)\n  view:\n    text \"x\"\n",
        "component App:\n  state xs: number[] = []\n  state n = 8\n  action a:\n    xs = xs.toggle(1, n)\n  view:\n    text \"x\"\n",
    ] {
        assert!(parse(bad).is_err(), "must fail closed: {bad}");
    }
}

#[test]
fn view_match_optional_none_parses_and_formats() {
    let src = "component App:\n  state x: string? = none\n  view:\n    match x:\n      some(v):\n        text v\n";
    let file = parse(src).expect("parse optional-none view match");
    match &file.components[0].view[0] {
        Node::Match { none, .. } => assert!(none.is_empty()),
        other => panic!("expected Node::Match, got {other:?}"),
    }
    let formatted = format_slate(src).expect("format optional-none view match");
    assert!(formatted.contains("some(v):"), "{formatted}");
    assert!(!formatted.contains("none:"), "{formatted}");
}

#[test]
fn option_match_cases_keep_their_order_and_wildcard_when_formatted() {
    let body = "component App:\n  state s: string? = none\n  derive d = match s { case none => \"n\", case some(x) => x }\n  action go:\n    match s:\n      none:\n        s = some(\"a\")\n      _:\n        s = none\n  view:\n    column:\n      text(f(s) + d)\n      match s:\n        /- none:\n          text(\"off\")\n        some(x):\n          text(x)\n        _:\n          text(\"n\")\n";
    let written = format!(
        "fn f(s: string?) -> string:\n  match s:\n    none: \"n\"\n    some(x): x\n\n{body}"
    );
    assert_eq!(format_slate(&written).unwrap(), written);

    // The earlier block form gets the same colons as an enum's cases do.
    let legacy = written
        .replace("      _:\n", "      case _\n")
        .replace("      none:\n        s =", "      case none\n        s =");
    assert_ne!(legacy, written);
    let canonical = format_slate(&legacy).unwrap();
    assert_eq!(parse(&canonical).unwrap().components[0].actions.len(), 1);
    assert!(canonical.contains("none:\n        s ="), "{canonical}");
    assert!(canonical.contains("_:\n        s ="), "{canonical}");
}

#[test]
fn disabled_option_cases_accept_the_same_separators() {
    let body = "component App:\n  view:\n    text(f(none))\n";
    for cases in [
        "match s:\n    /- case none => \"off\"\n    none: \"empty\"\n    some(x): x",
        "match s { case none => \"empty\" /- case _ => \"off\" case some(x) => x }",
    ] {
        let src = format!("fn f(s: string?) -> string:\n  {cases}\n{body}");
        parse(&src).unwrap();
    }
}

#[test]
fn duplicate_option_case_reports_the_first_case() {
    let src = "fn f(s: string?) -> string:\n  match s:\n    none: \"empty\"\n    some(x): x\n    some(y): y\n";
    let error = parse(src).unwrap_err();
    assert_eq!(error.span.line, 5);
    assert!(error.message.ends_with("first declared at 4:5"), "{error}");
}

#[test]
fn view_match_keeps_the_case_block_in_the_syntax_tree() {
    use contract_syntax::{parse_cst, SyntaxKind};

    for pattern in ["Ready", "some(x)"] {
        let src = format!("component App:\n  view:\n    match s:\n      {pattern}:\n        text(\"ready\")\n      /- _:\n        text(\"off\")\n");
        let tree = parse_cst(&src);
        let kind = |token| tree.node_at(src.find(token).unwrap()).unwrap().kind;
        assert_eq!(kind(pattern), SyntaxKind::IndentBlock);
        assert_eq!(kind("/-"), SyntaxKind::SlashdashItem);
    }
}
