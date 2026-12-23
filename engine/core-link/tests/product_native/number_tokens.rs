use exact_core::layout_seam::{Constraints, SessionInputs};
use exact_core_plan::{theme_fixed_value, AdmissionHost, StyleColumn};
use exact_kernel_style::{
    style::theme::{admits, Kind},
    StyleId,
};
use exact_plan::{Plan, Value};

const NUMBER: u8 = 2;

fn compile(source: &str, theme: &str) -> Plan {
    let mut compiler = contract::CompileSession::new();
    let path = std::path::Path::new("tests/product_native/app.contract");
    let design = format!("forma sample\n\n{theme}");
    compiler.set_design_overlay(Some((path.with_extension("forma"), design.into())));
    compiler.set_contract_overlay(path, source);
    compiler.compile_path(path).unwrap()
}

/// Give a compiled plan's only token a value the compiler refuses on its row.
fn retype(plan: &Plan, value: &str, kind: u8, slices: &[&str]) -> Plan {
    let mut plan = plan.clone();
    plan.theme.clear();
    let mut builder = exact_plan::builder::PlanBuilder::from_plan(plan);
    builder.theme_token("sample.token", "", value, kind, slices);
    builder.finish().unwrap()
}

#[test]
fn native_hosts_admit_a_number_token_only_where_the_row_takes_a_number() {
    use AdmissionHost::{AndroidCanvas, AppKit, Gtk, UIKit};
    let links = exact_core_link::dynamic(StyleColumn::Web);
    let source = |style: &str| {
        format!(
            r#"component App:
  state raised = true
  action toggle:
    raised = !raised
  view:
    view {style}
"#
        )
    };
    let hosts = [UIKit, AppKit, AndroidCanvas, Gtk];
    let missing = |host, plan: &Plan| links.admit_on(host, plan, |_, _| {}).unwrap().missing;
    for style in [
        r#"opacity="sample.token""#,
        r#"flex-grow="sample.token""#,
        r#"opacity=(raised ? "sample.token" : 1)"#,
        r#"flex-grow=(raised ? "sample.token" : 1)"#,
    ] {
        let plan = compile(&source(style), "theme\n  sample.token = 0.6\n");
        let length = retype(&plan, "12px", 1, &[]);
        let varied = retype(&plan, "0.6", NUMBER, &["0.6", "0.9"]);
        for host in hosts {
            let gaps = missing(host, &plan);
            assert!(gaps.is_empty(), "{style}: {gaps:?}");
            // A computed flex factor is read when it mounts, so admission takes any text.
            if !style.starts_with("flex-grow=(") {
                assert!(!missing(host, &length).is_empty(), "{style}");
            }
            let gaps = missing(host, &varied);
            assert_eq!(gaps.get("theme.contextual"), Some(&1), "{style}");
        }
    }
    // A bare number on a length row would be read as pixels.
    let padding = source(r#"padding-left="sample.token""#);
    let plan = compile(&padding, "theme\n  sample.token = 12px\n");
    let number = retype(&plan, "16", NUMBER, &[]);
    for host in hosts {
        assert!(missing(host, &plan).is_empty());
        let gaps = missing(host, &number);
        assert_eq!(gaps.get("value.style.padding_left"), Some(&1), "{gaps:?}");
    }
}

#[test]
fn number_tokens_resolve_on_the_rows_the_kernel_gives_them() {
    let source = "component App:\n  view:\n    view opacity=\"sample.token\"\n";
    let plan = compile(source, "theme\n  sample.token = 0.6\n");
    let mut rows = 0;
    for id in StyleId::ALL {
        let value = theme_fixed_value(&plan, id, "sample.token").unwrap();
        // Font weight reads the text too, and line height has a reader of its own.
        let number =
            admits(Kind::Number, id) && !matches!(id, StyleId::FontWeight | StyleId::LineHeight);
        let expected = if number {
            Value::Number(0.6)
        } else {
            Value::str("0.6")
        };
        assert_eq!(value, expected, "{id:?}");
        rows += usize::from(number);
    }
    assert_eq!(rows, 5);
}

#[test]
fn fixed_tokens_add_no_redundant_parser_arms() {
    let source = "component App:\n  view:\n    view flex-grow=\"sample.token\"\n";
    let plan = compile(source, "theme\n  sample.token = 3\n");
    let links = exact_core_link::emit(&plan).unwrap();
    assert!(!links.contains("sample.token"), "{links}");

    let source = r#"component App:
  view:
    column:
      view opacity="fade.dim"
      view opacity=0.6
"#;
    let plan = compile(source, "theme\n  fade.dim = 0.6\n");
    let links = exact_core_link::emit(&plan).unwrap();
    let guard = format!("n.to_bits() == {}", 0.6_f64.to_bits());
    assert_eq!(links.matches(&guard).count(), 1, "{links}");
}

#[test]
fn sessions_draw_number_tokens_as_their_literals() {
    let source = |dim: &str, share: &str| {
        format!(
            r#"component App:
  state raised = true
  action toggle:
    raised = !raised
  view:
    row width=300:
      view height=5 opacity={dim} flex-grow={share}
      view height=5 opacity=(raised ? {dim} : 1) flex-grow=(raised ? {share} : 1)
      if raised:
        view height=5 opacity={dim} flex-grow={share}
      for name in ["a", "b"] key=name:
        view height=5 opacity={dim} flex-grow={share}
"#
        )
    };
    let tokens = compile(
        &source("\"fade.dim\"", "\"share.wide\""),
        "theme\n  fade.dim = 0.6\n  share.wide = 3\n",
    );
    let literals = contract::compile(&source("0.6", "3")).unwrap();

    let read = |plan: &Plan, development: bool| {
        let links = if development {
            exact_core_link::development(plan, StyleColumn::Ios, false)
        } else {
            exact_core_link::dynamic(StyleColumn::Ios)
        };
        let column = exact_kernel_style::style::relative::column_index(StyleColumn::Ios);
        let inputs = SessionInputs::with_column(3, column).unwrap();
        let bounds = Constraints::new(300 * 64, 640 * 64);
        let mut session =
            exact_core_plan::boot_selected(plan, inputs, bounds, "/", 0., links).unwrap();
        [true, false].map(|raised| {
            let reader = session.reader();
            let nodes: Vec<_> = (1..if raised { 6 } else { 5 })
                .map(|at| {
                    let row = reader.node_at(at).unwrap();
                    let [_, _, width, height] = row.frame();
                    let site = session.core().declaration(row.id).unwrap_or(at);
                    let paint = session.style_reader().paint(site, &row, [width, height]);
                    (paint.and_then(|p| p.opacity), width)
                })
                .collect();
            session.action(exact_plan::ActionsId(0), &[]).unwrap();
            nodes
        })
    };
    let expected = read(&literals, false);
    assert_eq!(expected[0], vec![(Some(0.6), 60.); 5]);
    assert_eq!(expected[1][1].0, Some(1.));
    for development in [false, true] {
        assert_eq!(read(&tokens, development), expected, "{development}");
    }
}

#[test]
fn only_open_numeric_rows_with_number_tokens_link_the_reader() {
    let source = r#"component App:
  state level = 0.6
  action change(next: number):
    level = next
  view:
    column:
      button "Change" press=change(0.8)
      view opacity=level
"#;
    let numbers = "theme\n  fade.level = 0.6\n  fade.other = 0.8\n";
    let reader = "parse_scalar_open_with_numbers";
    let links = |source, theme| exact_core_link::emit(&compile(source, theme)).unwrap();
    assert!(links(source, numbers).contains(reader));
    assert!(!links(source, "theme\n  ink = #112233\n").contains(reader));
    assert!(!links(&source.replace("opacity", "width"), numbers).contains(reader));
}

fn development_session(plan: &Plan) -> exact_core_plan::Session {
    let links = exact_core_link::development(plan, StyleColumn::Ios, false);
    let column = exact_kernel_style::style::relative::column_index(StyleColumn::Ios);
    let inputs = SessionInputs::with_column(3, column).unwrap();
    let bounds = Constraints::new(200 * 64, 640 * 64);
    exact_core_plan::boot_selected(plan, inputs, bounds, "/", 0., links).unwrap()
}

#[test]
fn development_draws_the_default_number_in_a_pinned_mode() {
    let plan = compile(
        r#"component App:
  view:
    row width=200 -exact-mode="tone=dim":
      view height=5 opacity="fade.level" flex-grow="share.wide"
      view height=5 flex-grow=1
"#,
        "axes
  tone = plain | dim

theme
  fade.level = 0.6
    when tone=dim: 0.2
  share.wide = 3
    when tone=dim: 1
",
    );
    assert!(plan.theme.iter().all(|row| row.slices.len == 2));
    let _scope = exact_kernel_style::style::theme::declarations([("fade.level", "0.9", false)]);
    let session = development_session(&plan);
    let row = session.reader().node_at(1).unwrap();
    let [_, _, width, height] = row.frame();
    assert_eq!(width, 150.);
    let paint = session.style_reader().paint(1, &row, [width, height]);
    assert_eq!(paint.and_then(|p| p.opacity), Some(0.6));
}

#[test]
fn neutral_press_tokens_need_no_presenter() {
    for (active, factor) in [(false, "1"), (true, "0.8")] {
        let plan = compile(
            r#"component App:
  state on = false
  action flip:
    on = !on
  view:
    button press=flip appearance="none" -exact-press-opacity="press.factor":
      :active:
        scale="press.factor"
      text "Go"
"#,
            &format!("theme\n  press.factor = {factor}\n"),
        );
        assert_eq!(exact_core_link::plan_uses_press_feedback(&plan), active);
        assert_eq!(
            exact_core_link::press_feedback_bindings(&plan).count(),
            if active { 2 } else { 0 }
        );
    }
}

#[test]
fn development_indexes_default_numbers_in_repeated_choices() {
    let plan = compile(
        r#"component App:
  state on = true
  action toggle:
    on = !on
  view:
    column:
      for name in ["a"] key=name:
        view height=5 opacity=(on ? "fade.level" : 1)
"#,
        "axes\n  tone = plain | dim\n\ntheme\n  fade.level = 0.6\n    when tone=dim: 0.2\n",
    );
    let mut session = development_session(&plan);
    for expected in [0.6, 1., 0.6] {
        let row = session.reader().node_at(1).unwrap();
        let site = session.core().declaration(row.id).unwrap();
        let paint = session.style_reader().paint(site, &row, [200., 5.]);
        assert_eq!(paint.and_then(|p| p.opacity), Some(expected));
        session.action(exact_plan::ActionsId(0), &[]).unwrap();
    }
}
