//! A load listener measures each template twice and assigns the saved
//! client dimensions to detached copies before replacing the group.
use super::{class, Construction, ElementRef, Html, Input, Rule, Selectors, MAX_ACTIONS};
use crate::document::skip_comments;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) struct Measurements {
    pub samples: [Html; 2],
    /// In append order, the sample supplying each copy's width and height.
    pub sources: Vec<[usize; 2]>,
    pub id: String,
    pub reference: String,
    pub changed: String,
    pub complete: String,
}

struct CopyPlan<'a> {
    class: &'a str,
    sources: [Option<usize>; 2],
}

struct Plan<'a> {
    id: &'a str,
    item: &'a str,
    reference: &'a str,
    changed: &'a str,
    complete: &'a str,
    copies: Vec<CopyPlan<'a>>,
    selectors: Selectors,
}

impl<'a> Input<'a> {
    fn local_const(&mut self, names: &mut BTreeSet<&'a str>) -> Option<&'a str> {
        self.exact_word("const")?;
        let name = self.fresh_name(names)?;
        self.expect("=")?;
        Some(name)
    }
}

fn parse(mut input: Input<'_>) -> Option<Plan<'_>> {
    let mut names = BTreeSet::from(["DocumentFragment", "Promise", "requestAnimationFrame"]);
    input.expect("addEventListener(")?;
    input.exact_literal("load")?;
    input.expect(",")?;
    // A line break after async changes the grammar.
    input.expect("async function")?;
    input.expect("()")?;
    input.expect("{")?;
    let wrapper = input.local_const(&mut names)?;
    input.expect("document.getElementById(")?;
    let id = class(input.literal()?)?;
    if id == "log" {
        return None;
    }
    input.expect(");")?;
    let fragment = input.local_const(&mut names)?;
    input.exact_word("new")?;
    input.expect("DocumentFragment();")?;
    input.exact_word("for")?;
    input.expect("(")?;
    input.exact_word("let")?;
    let template = input.fresh_name(&mut names)?;
    input.exact_word("of")?;
    input.exact_word(wrapper)?;
    input.expect(".children)")?;
    input.expect("{")?;
    let item = input.add_class(template)?;
    let mut variables = Vec::new();
    while Input(input.0).word() == Some("const") {
        if variables.len() == 16 {
            return None;
        }
        variables.push(input.local_const(&mut names)?);
        input.exact_word(template)?;
        input.expect(".cloneNode(true);")?;
    }
    let mut clones = BTreeMap::new();
    for name in variables {
        clones.insert(
            name,
            CopyPlan {
                class: input.add_class(name)?,
                sources: [None; 2],
            },
        );
    }
    let mut read = BTreeMap::new();
    let mut sample = |phase| {
        let token = input.add_class(template)?;
        for (axis, property) in [".clientWidth;", ".clientHeight;"].into_iter().enumerate() {
            let value = input.local_const(&mut names)?;
            input.exact_word(template)?;
            input.expect(property)?;
            input.eat(";");
            read.insert(value, (phase, axis));
        }
        Some(token)
    };
    let reference = sample(0)?;
    let changed = sample(1)?;
    for _ in 0..2 * clones.len() {
        let copy = clones.get_mut(input.word()?)?;
        input.expect(".dataset.")?;
        let axis = match input.word()? {
            "expectedClientWidth" => 0,
            "expectedClientHeight" => 1,
            _ => return None,
        };
        input.expect("=")?;
        let &(phase, source_axis) = read.get(input.word()?)?;
        if axis != source_axis || copy.sources[axis].replace(phase).is_some() {
            return None;
        }
        input.expect(";")?;
    }
    input.exact_word(fragment)?;
    input.expect(".append(")?;
    let mut copies = vec![clones.remove(input.word()?)?];
    while input.eat(",") {
        copies.push(clones.remove(input.word()?)?);
    }
    if !clones.is_empty() {
        return None;
    }
    input.expect(");")?;
    input.expect("}")?;
    input.exact_word(wrapper)?;
    input.expect(".textContent")?;
    input.expect("=")?;
    input.exact_literal("")?;
    input.expect(";")?;
    input.append(wrapper, fragment)?;
    let complete = input.add_class(wrapper)?;
    input.exact_word("await")?;
    input.exact_word("new")?;
    input.expect("Promise(requestAnimationFrame);")?;
    input.expect("checkLayout(")?;
    let query = input.literal()?;
    let selectors = Selectors::stable_check(query)?;
    input.expect(");")?;
    input.expect("});")?;
    if query.strip_prefix('.')? != item
        || !skip_comments(input.0).ok()?.is_empty()
        || BTreeSet::from([item, reference, changed, complete]).len() != 4
    {
        return None;
    }
    Some(Plan {
        id,
        item,
        reference,
        changed,
        complete,
        copies,
        selectors,
    })
}

pub(super) fn expand(
    input: Input<'_>,
    html: &Html,
    rules: &[Rule],
) -> Option<(Html, Selectors, Construction)> {
    let plan = parse(input)?;
    if !rules.iter().all(Rule::template_classes) {
        return None;
    }
    let elements = || {
        html.root_element()
            .descendants()
            .filter_map(ElementRef::wrap)
    };
    let (start, root) = elements()
        .enumerate()
        .find(|(_, e)| e.attr("id") == Some(plan.id))?;
    if root.value().name() != "div"
        || root.value().attrs.len() != 1
        || root.parent()?.value().as_element()?.name() != "body"
    {
        return None;
    }
    let mut log = false;
    for el in elements() {
        let name = el.value().name();
        if el.id() == root.id() {
            continue;
        }
        if el.parent()?.id() == root.id() {
            if !matches!(
                name,
                "div"
                    | "button"
                    | "fieldset"
                    | "select"
                    | "img"
                    | "svg"
                    | "video"
                    | "canvas"
                    | "iframe"
            ) || el.value().attrs().any(|(key, value)| match (name, key) {
                (_, "class") => value.split_ascii_whitespace().any(|s| {
                    class(s).is_none()
                        || [plan.item, plan.reference, plan.changed, plan.complete].contains(&s)
                }),
                ("img", "src") | ("select", "multiple" | "size") => false,
                _ => true,
            }) || el
                .child_elements()
                .any(|child| name != "select" || child.value().name() != "option")
            {
                return None;
            }
        } else if name == "div"
            && !log
            && el.attr("id") == Some("log")
            && el.value().attrs.len() == 1
            && !el.has_children()
            && el.parent()?.id() == root.parent()?.id()
        {
            log = true;
        } else if crate::document::metadata(name) {
            if el
                .value()
                .attrs()
                .any(|(k, _)| matches!(k, "class" | "id" | "style") || k.starts_with("data-"))
            {
                return None;
            }
        } else if !matches!(name, "html" | "body" | "option") || !el.value().attrs.is_empty() {
            return None;
        }
    }
    // The live children collection is stable until the loop ends. Charge
    // all four client reads, three template writes, the fragment append,
    // and each copy's class and dataset writes. Bound DOM expansion separately.
    let count = plan.copies.len();
    let n = root.child_elements().count();
    let nodes = root
        .child_elements()
        .map(|el| el.descendants().count())
        .sum::<usize>();
    if n == 0 || n > (MAX_ACTIONS - 8) / (8 + 3 * count) || nodes > MAX_ACTIONS / count {
        return None;
    }
    let mut class_attribute = root.value().attrs.first()?.0.clone();
    class_attribute.local = "class".into();
    let add = |node: &mut scraper::Node, tokens: &[&str]| {
        let updated = crate::document::element_for_class_edit(node)?;
        let mut names = updated
            .attr("class")
            .unwrap_or("")
            .split_ascii_whitespace()
            .collect::<Vec<_>>();
        for token in tokens {
            if !names.contains(token) {
                names.push(token);
            }
        }
        let names = names.join(" ");
        updated.attrs.retain(|(k, _)| *k != class_attribute);
        updated.attrs.push((class_attribute.clone(), names.into()));
        updated.attrs.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        Some(())
    };
    let mut tree = html.clone();
    let mut samples = [html.clone(), html.clone()];
    for child in root.children() {
        tree.tree.get_mut(child.id())?.detach();
    }
    add(tree.tree.get_mut(root.id())?.value(), &[plan.complete])?;
    for el in root.child_elements() {
        for (i, sample) in samples.iter_mut().enumerate() {
            add(
                sample.tree.get_mut(el.id())?.value(),
                &[plan.item, plan.reference, plan.changed][..2 + i],
            )?;
        }
        for copy in &plan.copies {
            let id = tree.tree.get_mut(el.id())?.clone_subtree().id();
            add(tree.tree.get_mut(id)?.value(), &[plan.item, copy.class])?;
            tree.tree.get_mut(root.id())?.append_id(id);
        }
    }
    let len = tree
        .tree
        .get(root.id())?
        .descendants()
        .filter_map(ElementRef::wrap)
        .count();
    let measurements = Measurements {
        samples,
        sources: plan
            .copies
            .iter()
            .map(|copy| copy.sources.map(Option::unwrap))
            .collect(),
        id: plan.id.into(),
        reference: plan.reference.into(),
        changed: plan.changed.into(),
        complete: plan.complete.into(),
    };
    Some((
        tree,
        plan.selectors,
        Construction {
            range: start..start + len,
            template: root.html(),
            measurements: Some(Box::new(measurements)),
        },
    ))
}
