//! Expand bounded DOM construction before a single class check.
mod measured;
pub(crate) use measured::Measurements;

use super::{columns, css_name, skip_comments, Input, Rule, Selectors, MAX_ACTIONS};
use scraper::{ElementRef, Html};
use std::{collections::BTreeSet, fmt::Write, ops::Range};

impl<'a> Input<'a> {
    pub(super) fn choices<T>(
        &mut self,
        names: &mut BTreeSet<&'a str>,
        count: &mut usize,
        read: impl Fn(&mut Self) -> Option<T>,
    ) -> Option<(&'a str, Vec<T>)> {
        self.exact_word("for")?;
        self.expect("(")?;
        self.exact_word("let")?;
        let name = self.fresh_name(names)?;
        self.exact_word("of")?;
        self.expect("[")?;
        let mut values = vec![read(self)?];
        while self.eat(",") {
            if values.len() == MAX_ACTIONS / *count {
                return None;
            }
            values.push(read(self)?);
        }
        *count *= values.len();
        self.expect("]")?;
        self.expect(")")?;
        self.expect("{")?;
        Some((name, values))
    }

    fn create(&mut self, names: &mut BTreeSet<&'a str>, tag: &str) -> Option<&'a str> {
        let name = self.global_binding("let", names)?;
        self.expect("document.createElement(")?;
        self.exact_literal(tag)?;
        self.expect(");")?;
        Some(name)
    }

    fn append(&mut self, parent: &str, child: &str) -> Option<()> {
        self.exact_word(parent)?;
        self.expect(".appendChild(")?;
        self.exact_word(child)?;
        self.expect(");")
    }

    fn square(&mut self, name: &str, width: &str, height: &str) -> Option<&'a str> {
        for prop in [width, height] {
            self.exact_word(name)?;
            self.expect(prop)?;
            self.expect("=")?;
        }
        let size = self.literal()?;
        self.expect(";")?;
        (size.len() <= 5
            && size.bytes().all(|b| b.is_ascii_digit())
            && size.parse::<u16>().ok()? > 0)
            .then_some(size)
    }
}

fn class(value: &str) -> Option<&str> {
    (value.len() <= 64 && css_name(value)).then_some(value)
}

fn clones<'a>(input: &mut Input<'a>) -> Option<(&'a str, &'a str, String)> {
    let mut names = BTreeSet::new();
    let canvas = input.create(&mut names, "canvas")?;
    let side = input.square(canvas, ".width", ".height")?;
    let item = input.create(&mut names, "div")?;
    input.append(item, canvas)?;
    let expected = input.square(item, ".dataset.expectedWidth", ".dataset.expectedHeight")?;
    let container = input.create(&mut names, "div")?;
    input.append(container, item)?;
    let wrapper = input.global_binding("let", &mut names)?;
    input.expect("document.getElementById(")?;
    let id = input.literal()?;
    if id.is_empty() || id == "log" {
        return None;
    }
    input.expect(");")?;

    let mut count = 1;
    let (label, labels) = input.choices(&mut names, &mut count, |i| class(i.literal()?))?;
    input.exact_word(container)?;
    input.expect(".className")?;
    input.expect("=")?;
    let outer = class(input.literal()?.strip_suffix(' ')?)?;
    input.expect("+")?;
    input.exact_word(label)?;
    input.expect(";")?;

    let (flag, flags) = input.choices(&mut names, &mut count, |i| match i.word()? {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    })?;
    input.exact_word(item)?;
    input.expect(".className")?;
    input.expect("=")?;
    let inner = class(input.literal()?)?;
    input.expect("+")?;
    input.expect("(")?;
    input.exact_word(flag)?;
    input.expect("?")?;
    let extra = input.literal()?;
    if inner == outer || class(extra.strip_prefix(' ')?)? == outer {
        return None;
    }
    input.expect(":")?;
    input.exact_literal("")?;
    input.expect(");")?;

    let (basis, bases) = input.choices(&mut names, &mut count, |i| {
        let value = i.literal()?;
        (value == "auto" || crate::model_names::size_keyword(value).is_some()).then_some(value)
    })?;
    input.exact_word(item)?;
    input.expect(".style.flexBasis")?;
    input.expect("=")?;
    input.exact_word(basis)?;
    input.expect(";")?;
    input.exact_word(wrapper)?;
    input.expect(".appendChild(")?;
    input.exact_word(container)?;
    input.expect(".cloneNode(true));")?;
    for _ in 0..3 {
        input.expect("}")?;
    }

    let mut output = String::new();
    for label in labels {
        for &flag in &flags {
            let suffix = if flag { extra } else { "" };
            for basis in &bases {
                write!(
                    output,
                    r#"<div class="{outer} {label}"><div class="{inner}{suffix}"
                        style="flex-basis:{basis};" data-expected-width="{expected}"
                        data-expected-height="{expected}"><canvas width="{side}"
                        height="{side}"></canvas></div></div>"#
                )
                .ok()?;
            }
        }
    }
    Some((id, outer, output))
}

pub(crate) fn expand(
    source: &str,
    html: &Html,
    rules: &[Rule],
) -> Option<(Html, Selectors, Construction)> {
    let mut input = Input(source);
    let (wrapper, class, output) = match Input(source).word()? {
        "addEventListener" => return measured::expand(input, html, rules),
        "for" if rules.is_empty() => {
            let (class, output) = columns::parse(&mut input)?;
            (None, class, output)
        }
        // Class selectors cannot reach the unstyled wrapper or the preceding log.
        "let" if rules.iter().all(Rule::scoped_to_classes) => {
            let Some((id, class, output)) = clones(&mut input) else {
                return copy_groups(Input(source), html, rules);
            };
            (Some(id), class, output)
        }
        _ => return None,
    };
    let selectors = final_check(&mut input, class)?;
    let fragment = Html::parse_fragment(&output);
    if !fragment.errors.is_empty() {
        return None;
    }
    let mut count = 0;
    let mut log = false;
    let mut body = None;
    let mut target = None;
    for el in html
        .root_element()
        .descendants()
        .filter_map(ElementRef::wrap)
    {
        count += 1;
        if el.attr("class").is_some() || el.attr("style").is_some() {
            return None;
        }
        match el.value().name() {
            "html" if el.value().attrs.is_empty() => (),
            "body" if el.value().attrs.is_empty() => {
                if el.children().any(|child| {
                    child
                        .value()
                        .as_text()
                        .is_some_and(|text| !text.chars().all(crate::css::space))
                }) {
                    return None;
                }
                body = Some(el.id());
            }
            "div"
                if !log
                    && el.value().attrs.len() == 1
                    && !el.has_children()
                    && el.parent()?.id() == body? =>
            {
                let id = el.attr("id")?;
                if id == "log" {
                    log = true;
                } else if wrapper == Some(id) && target.is_none() {
                    target = Some((el.id(), count));
                } else {
                    return None;
                }
            }
            name if crate::document::metadata(name)
                && (wrapper.is_none() || el.attr("id").is_none()) =>
            {
                ()
            }
            _ => return None,
        }
    }
    let (parent, start) = if wrapper.is_some() {
        target?
    } else {
        (body?, count)
    };
    let len = fragment
        .root_element()
        .descendants()
        .skip(1)
        .filter_map(ElementRef::wrap)
        .count();
    let mut tree = html.clone();
    let root = tree.tree.extend_tree(fragment.tree).first_child()?.id();
    tree.tree.get_mut(parent)?.reparent_from_id_append(root);
    Some((
        tree,
        selectors,
        Construction {
            range: start..start + len,
            ..Construction::default()
        },
    ))
}

/// Elements in `range` receive positional style rules. In their place the
/// reading starts with `template`, empty when the script creates every box.
#[derive(Default)]
pub struct Construction {
    pub range: Range<usize>,
    pub template: String,
    pub measurements: Option<Box<Measurements>>,
}

fn final_check(input: &mut Input<'_>, class: &str) -> Option<Selectors> {
    input.expect("checkLayout(")?;
    let query = input.literal()?;
    input.expect(")")?;
    input.eat(";");
    if !skip_comments(input.0).ok()?.is_empty() || query.strip_prefix('.')? != class {
        return None;
    }
    Selectors::stable_check(query)
}

impl<'a> Input<'a> {
    fn add_class(&mut self, group: &str) -> Option<&'a str> {
        self.exact_word(group)?;
        self.expect(".classList.add(")?;
        let name = class(self.literal()?)?;
        self.expect(");")?;
        Some(name)
    }

    fn heights(&mut self, group: &str, bindings: &BTreeSet<&'a str>) -> Option<(&'a str, &'a str)> {
        self.exact_word("for")?;
        self.expect("(")?;
        self.exact_word("let")?;
        let item = self.name()?;
        if bindings.contains(item) {
            return None;
        }
        self.exact_word("of")?;
        self.exact_word(group)?;
        self.expect(".querySelectorAll(")?;
        let target = class(self.literal()?.strip_prefix('.')?)?;
        self.expect(")")?;
        self.expect(")")?;
        self.expect("{")?;
        self.exact_word(item)?;
        self.expect(".dataset.expectedHeight")?;
        self.expect("=")?;
        let height = self.literal()?;
        self.expect(";")?;
        self.expect("}")?;
        (!height.is_empty() && height.len() <= 5 && height.bytes().all(|b| b.is_ascii_digit()))
            .then_some((target, height))
    }
}

fn group_size(
    root: ElementRef<'_>,
    selectors: &Selectors,
    group: &str,
    classes: [&str; 2],
) -> Option<usize> {
    // Charge the group query, clone, class additions, two lists, insertion
    // and final check, plus every cloned node and each dataset write.
    let mut cost = 8;
    let mut elements = 0;
    let mut targets = 0;
    for node in root.descendants() {
        cost += 1;
        if cost > MAX_ACTIONS
            || node
                .value()
                .as_text()
                .is_some_and(|text| !text.chars().all(crate::css::space))
        {
            return None;
        }
        let Some(el) = ElementRef::wrap(node) else {
            continue;
        };
        elements += 1;
        if !matches!(el.value().name(), "div" | "span")
            || el.value().attrs().any(|(key, value)| match key {
                "class" => value.split_ascii_whitespace().any(|c| {
                    class(c).is_none() || classes.contains(&c) || c == group && el.id() != root.id()
                }),
                "style" => value.contains('!'),
                _ => true,
            })
        {
            return None;
        }
        if selectors.matches(el) {
            if el.value().name() != "div" || el.child_elements().next().is_some() {
                return None;
            }
            targets += 1;
        }
    }
    (targets > 0 && cost + 2 * targets <= MAX_ACTIONS).then_some(elements)
}

fn template<'a>(
    html: &'a Html,
    group: &str,
    selectors: &Selectors,
    classes: [&str; 2],
) -> Option<(Range<usize>, ElementRef<'a>)> {
    let mut found = None;
    let mut body = None;
    let mut log = false;
    let mut elements = html
        .root_element()
        .descendants()
        .filter_map(ElementRef::wrap)
        .enumerate();
    while let Some((at, el)) = elements.next() {
        match el.value().name() {
            "html" if el.value().attrs.is_empty() => (),
            "body" if el.value().attrs.is_empty() => {
                body = Some(el.id());
                if el.children().any(|node| {
                    node.value()
                        .as_text()
                        .is_some_and(|t| !t.chars().all(crate::css::space))
                }) {
                    return None;
                }
            }
            "div" if el.parent()?.id() == body? && found.is_none() => {
                if el.attr("class") == Some(group) {
                    let len = group_size(el, selectors, group, classes)?;
                    found = Some((at..at + 2 * len, el));
                    for _ in 1..len {
                        elements.next()?;
                    }
                } else if !log
                    && el.attr("id") == Some("log")
                    && el.value().attrs.len() == 1
                    && !el.has_children()
                {
                    log = true;
                } else {
                    return None;
                }
            }
            name if crate::document::metadata(name)
                && el.attr("class").is_none()
                && el.attr("id").is_none()
                && el.attr("style").is_none() =>
            {
                ()
            }
            _ => return None,
        }
    }
    found
}

fn copy_groups(
    mut input: Input<'_>,
    html: &Html,
    rules: &[Rule],
) -> Option<(Html, Selectors, Construction)> {
    let mut bindings = BTreeSet::new();
    let first = input.global_binding("let", &mut bindings)?;
    input.expect("document.querySelector(")?;
    let group = class(input.literal()?.strip_prefix('.')?)?;
    input.expect(");")?;
    let second = input.global_binding("let", &mut bindings)?;
    input.exact_word(first)?;
    input.expect(".cloneNode(true);")?;
    let classes = [input.add_class(first)?, input.add_class(second)?];
    let (target, original) = input.heights(first, &bindings)?;
    let (other, copy) = input.heights(second, &bindings)?;
    if other != target
        || BTreeSet::from([group, target, classes[0], classes[1]]).len() != 4
        || rules
            .iter()
            .any(|rule| rule.reads_id() || rule.reads_later_siblings())
    {
        return None;
    }
    input.exact_word(first)?;
    input.expect(".after(")?;
    input.exact_word(second)?;
    input.expect(");")?;
    let selectors = final_check(&mut input, target)?;
    let (range, root) = template(html, group, &selectors, classes)?;
    let template = crate::reading::group_template(root)?;

    let mut tree = html.clone();
    let clone = tree.tree.get_mut(root.id())?.clone_subtree().id();
    tree.tree.get_mut(root.id())?.insert_id_after(clone);
    for (id, added, value) in [(root.id(), classes[0], original), (clone, classes[1], copy)] {
        let mut node = tree.tree.get_mut(id)?;
        let updated = crate::document::element_for_class_edit(node.value())?;
        let (class_attribute, names) = updated
            .attrs
            .iter_mut()
            .find(|(k, _)| k.local.as_str() == "class")?;
        *names = format!("{group} {added}").into();
        let mut height_attribute = class_attribute.clone();
        height_attribute.local = "data-expected-height".into();
        let selected: Vec<_> = tree
            .tree
            .get(id)?
            .descendants()
            .filter_map(ElementRef::wrap)
            .filter(|el| selectors.matches(*el))
            .map(|el| el.id())
            .collect();
        for item in selected {
            let mut node = tree.tree.get_mut(item)?;
            let scraper::Node::Element(target) = node.value() else {
                return None;
            };
            target.attrs.push((height_attribute.clone(), value.into()));
            target.attrs.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        }
    }
    Some((
        tree,
        selectors,
        Construction {
            range,
            template,
            measurements: None,
        },
    ))
}
