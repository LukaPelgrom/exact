//! A class loop reads the probe once and writes only size expectations.
//! No write can change the live collection, cascade or load-time checker.

use super::{
    css_name, global_counter, global_variable_name, guard_name, js_space, skip_comments,
    stable_targets, Document, Input, MeasuredSize, ParsedScript, ScriptAction, Selectors,
    MAX_ACTIONS,
};
use std::collections::BTreeSet;

impl<'a> Input<'a> {
    fn global_var(&mut self, names: &mut BTreeSet<&'a str>) -> Option<&'a str> {
        self.exact_word("var")?;
        let name = self.fresh_name(names)?;
        if !global_variable_name(name) {
            return None;
        }
        self.expect("=")?;
        Some(name)
    }

    fn marker(&mut self, item: &str) -> Option<&'a str> {
        self.exact_word(item)?;
        self.expect(".hasAttribute(")?;
        let key = self.literal()?;
        self.expect(")")?;
        guard_name(key).then_some(key)
    }

    fn size_branch(
        &mut self,
        names: &mut BTreeSet<&'a str>,
        item: &str,
        gap: &str,
        base: &str,
        attr: &str,
    ) -> Option<&'a str> {
        self.expect("{")?;
        let extra = self.global_var(names)?;
        let marker = self.marker(item)?;
        self.expect("?")?;
        self.exact_word(gap)?;
        self.expect(":")?;
        self.expect("0;")?;
        self.exact_word(item)?;
        if self.expectation()? != attr {
            return None;
        }
        self.exact_word(base)?;
        self.expect("+")?;
        self.exact_word(extra)?;
        self.expect(");")?;
        self.expect("}")?;
        Some(marker)
    }
}

pub(crate) fn measured_sizes(
    source: &str,
    doc: &Document<'_>,
    selectors: &Selectors,
) -> Option<ParsedScript> {
    if !stable_targets(doc) || !selectors.class_list() {
        return None;
    }
    let mut input = Input(source);
    let mut names = BTreeSet::new();
    let element = input.global_var(&mut names)?;
    input.expect("document.getElementById(")?;
    let id = input.literal()?;
    let probe = doc.unique_id(id)?;
    input.expect(");")?;
    let gap = input.global_var(&mut names)?;
    input.exact_word(element)?;
    input.expect(".offsetWidth")?;
    input.expect("-")?;
    input.exact_word(element)?;
    input.expect(".clientWidth;")?;

    let list = input.global_var(&mut names)?;
    input.expect("document.getElementsByClassName(")?;
    let class = input.literal()?;
    input.expect(");")?;
    input.exact_word("for")?;
    input.expect("(")?;
    let index = input.global_var(&mut names)?;
    if !global_counter(index) {
        return None;
    }
    input.expect("0;")?;
    input.exact_word(index)?;
    input.expect("<")?;
    input.exact_word(list)?;
    input.expect(".length;")?;
    input.exact_word(index)?;
    // A line break before a postfix operator changes the parse.
    input.0 = input.0.strip_prefix("++")?;
    input.expect(")")?;
    input.expect("{")?;
    let item = input.global_var(&mut names)?;
    input.exact_word(list)?;
    input.expect("[")?;
    input.exact_word(index)?;
    input.expect("];")?;
    let size = input.global_var(&mut names)?;
    let (digits, rest) = skip_comments(input.0).ok()?.split_once(';')?;
    let digits = digits.trim_end_matches(js_space);
    let base = digits.parse::<u32>().ok()?;
    if digits != base.to_string() {
        return None;
    }
    input.0 = rest;
    input.exact_word("if")?;
    input.expect("(")?;
    let height = input.marker(item)?;
    input.expect(")")?;
    let include = input.size_branch(&mut names, item, gap, size, "data-expected-height")?;
    input.exact_word("else")?;
    let other = input.size_branch(&mut names, item, gap, size, "data-expected-width")?;
    input.expect("}")?;
    if !skip_comments(input.0).ok()?.is_empty()
        || include != other
        || !css_name(class)
        || class.starts_with(crate::reading::BEFORE_CLASS)
        || id.is_empty()
    {
        return None;
    }

    // A complementary width marker may label the else branch. The script
    // itself chooses the axis solely by the presence of the height marker.
    let width = format!("{}-width", height.strip_suffix("-height")?);
    if include == height || include == width {
        return None;
    }
    let indices = doc.select_indices(&Selectors::parse(&format!(".{class}")).ok()?);
    if indices.is_empty()
        || indices.len() + 3 > MAX_ACTIONS
        || indices != doc.select_indices(selectors)
        || indices.contains(&probe)
    {
        return None;
    }
    let mut targets = Vec::with_capacity(indices.len());
    for (index, node) in doc.elements.iter().enumerate() {
        let has = |key: &str| node.attrs.contains_key(key);
        if node.attrs.keys().any(|name| name.starts_with("data-")) {
            return None;
        }
        if indices.binary_search(&index).is_ok() {
            if node.name != "div" || (has(height) && has(&width)) {
                return None;
            }
            targets.push(MeasuredSize {
                index,
                axis: usize::from(has(height)),
                add_gap: has(include),
            });
        } else if has(height) || has(&width) || has(include) {
            return None;
        }
    }
    Some(ParsedScript {
        actions: vec![
            ScriptAction::SetMeasuredSizes {
                probe,
                base,
                targets,
            },
            ScriptAction::Check {
                selectors: selectors.clone(),
                done: true,
            },
        ],
        has_done_call: false,
        guards: vec![height.into(), width, include.into()],
        grid_resize: None,
    })
}
