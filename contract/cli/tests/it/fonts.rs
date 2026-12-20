//! LLP 1019 D1–D3/§5: declared fonts lower to plan identity, and every
//! portable refusal happens before a host can substitute a font.

use crate::exact_runner::Kernel;
use crate::exact_runner::{DataError, DataSource, Runner};
use exact_plan::Value;

#[derive(Default)]
struct NoData;

impl DataSource for NoData {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }
}

#[test]
fn a_state_string_can_name_an_installed_family_at_runtime() {
    for source in [
        "state family = \"Arial\"",
        "resource family = selectedFont() as shape string",
    ] {
        let plan = contract::compile(&format!(
            "component App\n  {source}\n  view\n    text \"The quick brown fox\" font-family=family testId=\"sample\"\n"
        ))
        .unwrap();
        assert!(plan.nodes.iter().any(|node| node.bindings.iter().any(|id| {
            let binding = plan.binding(id);
            binding.kind == exact_plan::BindingKind::Style
                && binding.id == exact_kernel_style::StyleId::FontFamily as u16
        })));
    }
}

#[test]
fn an_enum_names_a_family_as_a_string_does() {
    let bound = |ty: &str, init: &str| {
        let plan = contract::compile(&format!(
            "component App\n  state family: {ty} = {init}\n  action pick(name: {ty})\n    family = name\n  view\n    text \"x\" font-family=family\n"
        ))
        .unwrap_or_else(|e| panic!("{ty}: {e}"));
        let family = plan
            .bindings
            .iter()
            .find(|b| {
                b.kind == exact_plan::BindingKind::Style
                    && b.id == exact_kernel_style::StyleId::FontFamily as u16
            })
            .unwrap();
        plan.code(family.expr).to_vec()
    };
    let members = "enum<\"Arial\", \"Menlo\">";
    assert_eq!(bound(members, "\"Arial\""), bound("string", "\"Arial\""));
    assert_eq!(
        bound(&format!("option<{members}>"), "none"),
        bound("option<string>", "none")
    );
}

#[test]
fn an_enum_family_that_names_a_bundled_font_is_refused() {
    let app = crate::diagnostics::App::new("enum-bundled-font");
    std::fs::create_dir_all(app.0.join("assets")).unwrap();
    std::fs::copy(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../layout/corpus/data/flow-square.ttf"),
        app.0.join("assets/fixture.ttf"),
    )
    .unwrap();
    let compile = |value: &str| {
        let path = app.write(
            "app.contract",
            &format!(
                r#"font "Fixture Sans" = "assets/fixture.ttf"
component App
  state family: enum<"Arial", "Fixture Sans"> = "Arial"
  state choice: option<enum<"Arial", "fixture sans, serif">> = none
  state useFamily = true
  view
    text "x" font-family={value}
"#
            ),
        );
        contract::compile_path(&path)
    };
    compile(r#"(useFamily ? "Fixture Sans" : "serif")"#).unwrap();
    compile(r#"(match choice { case some(name) => "Arial", case none => "serif" })"#).unwrap();
    for value in [
        "family",
        "choice",
        r#"(useFamily ? family : "serif")"#,
        r#"(match choice { case some(name) => name, case none => "serif" })"#,
    ] {
        let Err(error) = compile(value) else {
            panic!("accepted a bundled font in {value}");
        };
        assert_eq!(error.id, "lower-font-runtime-bundled", "{value}: {error}");
    }
}

#[test]
fn unsupported_css_generics_are_diagnosed_and_quoted_names_stay_local() {
    for name in ["cursive", "fantasy", "math", "emoji", "fangsong"] {
        let error = contract::compile(&format!(
            "component App\n  view\n    text \"x\" font-family=\"{name}, sans-serif\"\n"
        ))
        .unwrap_err()
        .to_string();
        assert!(
            error.contains("CSS generic family") && error.contains("no native mapping"),
            "{error}"
        );
        contract::compile(&format!(
            "component App\n  view\n    text \"x\" font-family=\"'{name}', sans-serif\"\n"
        ))
        .unwrap();
    }
}

#[test]
fn literal_family_quotes_preserve_the_name_and_fallback() {
    for (family, name) in [
        (r#""O'Brien", serif"#, "O'Brien"),
        (r#""'Missing'", serif"#, "'Missing'"),
        (r#"'Say "hi" again', serif"#, r#"Say "hi" again"#),
    ] {
        let literal = serde_json::to_string(family).unwrap();
        let plan = contract::compile(&format!(
            "component App\n  view\n    text \"x\" testId=\"text\" font-family={literal}\n"
        ))
        .unwrap();
        let stack = crate::exact_runner::bridge::plan_stack(&plan, family).unwrap();
        let members: Vec<_> = plan
            .stack(exact_plan::StacksId(stack.into()))
            .members
            .iter()
            .map(|id| {
                let member = plan.stack_member(id);
                (
                    member.kind,
                    member.family.map(|f| plan.str(plan.familie(f).name)),
                )
            })
            .collect();
        assert_eq!(
            members,
            [
                (exact_plan::StackMemberKind::Family, Some(name)),
                (exact_plan::StackMemberKind::Serif, None),
            ],
            "{family}"
        );
        let r = Runner::boot(
            plan,
            NoData,
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        let k = r.kernel();
        let node = k.node_by_key(k.find_by_test_id("text")[0]).unwrap();
        assert_eq!(node.style.font_family, stack, "{family}");
    }

    for family in [
        r#"'"Missing"', monospace"#,
        r#"'"Missing', monospace"#,
        r#"'Missing"', monospace"#,
        r#"'Say "hi"', serif"#,
    ] {
        let literal = serde_json::to_string(family).unwrap();
        let error = contract::compile(&format!(
            "component App\n  view\n    text \"x\" font-family={literal}\n"
        ))
        .unwrap_err();
        assert_eq!(error.id, "lower-font-family-list", "{error}");
        assert!(error.message.contains("quote"), "{error}");
    }
}

#[test]
fn css_quoted_commas_do_not_alias_lists_and_family_matching_ignores_case() {
    let plan = contract::compile("component App\n  view\n    column\n      text \"a\" font-family=\"'Comma, Family'\"\n      text \"b\" font-family=\"Comma, Family\"\n      text \"c\" font-family=\"Inter\"\n      text \"d\" font-family=\"inter\"\n").unwrap();
    assert_eq!(
        plan.families
            .iter()
            .filter(|f| plan.str(f.name) == "Inter")
            .count(),
        1
    );
    assert!(plan.stacks.iter().any(|s| s.members.len == 2
        && s.members
            .iter()
            .all(|id| plan.stack_member(id).kind == exact_plan::StackMemberKind::Family)));
    assert!(plan
        .families
        .iter()
        .any(|f| plan.str(f.name) == "Comma, Family"));
}

#[test]
fn font_variant_ligatures_reaches_text_and_fields_and_refuses_a_pair() {
    let source = "component App\n  state off = true\n  view\n    column\n      text \"a://b\" testId=\"text\" font-variant-ligatures=(off ? \"none\" : \"normal\")\n      input testId=\"field\" value=\"a://b\" font-variant-ligatures=\"no-contextual\" aria-label=\"Field\"\n";
    let plan = contract::compile(source).unwrap();
    let r = Runner::boot(
        plan,
        NoData,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let k = r.kernel();
    let style = |id: &str| {
        k.node_by_key(k.find_by_test_id(id)[0])
            .unwrap()
            .style
            .font_variant_ligatures
    };
    assert_eq!(
        style("text"),
        exact_kernel_style::FontVariantLigatures::bits("none").unwrap()
    );
    assert_eq!(
        style("field"),
        exact_kernel_style::FontVariantLigatures::NoContextual.keyword_bits()
    );
    let error = contract::compile(
        "component App\n  view\n    text \"1\" font-variant-ligatures=\"contextual no-contextual\"\n",
    )
    .unwrap_err();
    assert_eq!(error.id, "lower-attr-value");
    assert!(
        error.message.contains("at most one of each pair"),
        "{error}"
    );
}
