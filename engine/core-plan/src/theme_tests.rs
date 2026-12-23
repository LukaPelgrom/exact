use super::*;
use crate::tests::{boot, DYNAMIC};
use exact_plan::{builder::PlanBuilder, ActionsId};
use std::cell::Cell;

thread_local! {
    /// Theme row names read on this thread.
    pub(super) static READ: Cell<usize> = const { Cell::new(0) };
}

const TOKENS: usize = 180;

/// The app compiled with a theme of `TOKENS` rows out of name order. Those it names come last,
/// where a scan reads every other row first.
fn themed_app(app: &str, named: &[(usize, &str)]) -> Plan {
    let mut source = String::from("theme\n");
    for (i, value) in named {
        source.push_str(&format!("  token{i}=\"{value}\"\n"));
    }
    let mut builder = PlanBuilder::from_plan(contract::compile(&(source + app)).unwrap());
    for i in (0..TOKENS)
        .map(|i| i * 77 % TOKENS)
        .filter(|i| named.iter().all(|(n, _)| n != i))
    {
        builder.theme_entry(&format!("token{i}"), "", &format!("#{i:06x}"));
    }
    let mut plan = builder.finish().unwrap();
    plan.theme.rotate_left(named.len());
    plan
}

/// A feed whose rows name six of the theme's colours.
fn feed(rows: usize) -> Plan {
    let app = format!(
        r##"component App
  state typed = false
  action type
    typed = !typed
  view
    column
      for i in range({rows}) key=i
        column background-color=(typed ? "token7" : "token8")
          text "Name" color=(typed ? "token171" : "token90")
          text "Body" color=(typed ? "token3" : "#123456")
          text "Time" color=(typed ? "#654321" : "token66")
"##
    );
    let named = [
        (171, "#0000ab"),
        (90, "#00005a"),
        (66, "#000042"),
        (7, "#000007"),
        (8, "#000008"),
        (3, "#000003"),
    ];
    themed_app(&app, &named)
}

/// The layout of the first row's name.
fn name(session: &crate::Session) -> exact_core::layout_seam::LayoutOutput {
    let scene = session.reader();
    let mut nodes = (0..).map_while(|i| scene.node_at(i));
    let name = nodes.find(|n| n.text == "Name").unwrap();
    name.layout.unwrap()
}

/// The most names a search reads: one for each halving and one more, then the row it lands on.
const LOOKUP: usize = TOKENS.ilog2() as usize + 3;

#[test]
fn a_keystroke_searches_the_theme_instead_of_reading_every_row() {
    const ROWS: usize = 50;
    let plan = feed(ROWS);
    assert_eq!(plan.theme.len(), TOKENS);
    let mut session = boot(&plan, 1, Default::default()).unwrap();
    READ.set(0);
    session.action(ActionsId(0), &[]).unwrap();
    let turn = READ.get();
    assert_eq!(name(&session).color, 0x0000abff);
    // Four coloured nodes a row, each looked up a bounded number of times.
    assert!(turn > 0 && turn <= ROWS * 4 * 2 * LOOKUP, "{turn} names");
}

#[test]
fn a_line_height_or_colour_held_in_state_reads_few_names_in_every_row() {
    const ROWS: usize = 50;
    let app = format!(
        r##"component App
  state lead = "token4"
  state ink = "token171"
  action type
    lead = lead == "token4" ? "token14" : "token4"
    ink = "#0c2238"
  view
    column
      for i in range({ROWS}) key=i
        text "Name" line-height=lead color=ink
"##
    );
    let named = [(14, "24px"), (4, "20px"), (171, "#0000ab")];
    let plan = themed_app(&app, &named);
    // The readers of a product whose build knew neither value.
    const PRODUCT: crate::Links = crate::Links {
        styles: Some(&crate::StyleUnit {
            line_height: Some(crate::LineHeights::with_theme(crate::themed_line_height)),
            parse: crate::parse_scalar_open,
            ..*DYNAMIC.styles.unwrap()
        }),
        ..DYNAMIC
    };
    let mut session =
        crate::boot_selected(&plan, 1, Default::default(), "/", 0.0, PRODUCT).unwrap();
    assert_eq!(name(&session).color, 0x0000abff);
    READ.set(0);
    session.action(ActionsId(0), &[]).unwrap();
    let turn = READ.get();
    let name = name(&session);
    assert_eq!(name.text.start.line_height(16.0), Some(24.0));
    assert_eq!(name.color, 0x0c2238ff);
    // Each row searches for its colour, then reads the theme's two lengths for its line height.
    assert!(turn > 0 && turn <= ROWS * (LOOKUP + 2 * 2), "{turn} names");
}

#[test]
fn a_colour_expression_over_a_token_is_admitted_and_drawn() {
    let source = r##"theme
  ink="#112233"
component App
  view
    text "Name" color="light-dark(ink, #ffffff)"
"##;
    let plan = contract::compile(source).unwrap();
    let expression = |r: &ThemeRow| plan.str(r.name).ends_with(')');
    assert!(plan.theme.iter().any(expression));
    let session = boot(&plan, 1, Default::default()).unwrap();
    assert_eq!(name(&session).color, 0x112233ff);
}

#[test]
fn a_product_parser_reads_the_names_of_one_kind_of_row() {
    let app = r##"component App
  view
    text "Name" color="token171" line-height="token4"
"##;
    let plan = themed_app(app, &[(4, "20px"), (171, "#0000ab")]);
    let rows = |kind: u8| plan.theme.iter().filter(|r| r.kind == kind).count();
    assert_eq!([rows(0), rows(1)], [TOKENS - 1, 1]);
    let read = |lookup: fn(&Plan)| {
        READ.set(0);
        lookup(&plan);
        READ.get()
    };
    assert_eq!(read(|p| assert!(colour(p, "red").is_none())), rows(0));
    assert_eq!(read(|p| assert!(colour(p, "#123456").is_none())), 0);
    assert_eq!(read(|p| assert!(family(p, "serif").is_none())), rows(6));
    assert_eq!(read(|p| assert!(fixed_scalar(p, "token171").is_none())), 1);
    assert_eq!(colour(&plan, "token171"), Some("#0000abff"));
    assert_eq!(fixed_scalar(&plan, "token4"), Some((1, "20px")));
}

#[test]
fn a_search_answers_as_a_scan_of_the_declared_rows() {
    let mut plan = feed(1);
    // The second row of a name never answers for it.
    let mut second = plan.theme[0].clone();
    second.value = plan.theme[1].value;
    plan.theme.push(second);
    let theme = SessionTheme::open::<true>(&plan);
    let names = plan.theme.iter().map(|r| plan.str(r.name));
    for name in names.chain(["", "token", "token1711", "zebra", "#123456"]) {
        let [scanned, searched] = [entry(&plan, name), find(&plan, &theme.order, name)]
            .map(|r| r.map(std::ptr::from_ref));
        assert_eq!(searched, scanned, "{name:?}");
    }
}

#[test]
fn a_theme_is_indexed_from_sixteen_rows_with_one_word_a_row() {
    let full = feed(1);
    let mut plan = full.clone();
    for (rows, indexed) in [(0, None), (1, Some(0)), (15, Some(0)), (16, Some(16))] {
        plan.theme = full.theme[..rows].to_vec();
        let theme = SessionTheme::of(Some(crate::THEME), &plan);
        assert_eq!(theme.map(|t| t.order.capacity()), indexed, "{rows} rows");
    }
}
