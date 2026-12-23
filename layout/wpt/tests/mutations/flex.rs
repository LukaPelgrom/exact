//! A final body script forces layout before changing a flex size.
use super::{
    css_name, global_counter, global_variable_name, skip_comments, stable_targets, Document, Input,
    ParsedScript, ScriptAction, Selectors, MAX_ACTIONS,
};

pub(crate) enum Edit {
    Borders {
        items: Vec<usize>,
        value: String,
    },
    Padding {
        item: usize,
        value: String,
    },
    Remove(Vec<usize>),
    AutoHeight {
        class: String,
        query: String,
        blocks: Vec<usize>,
    },
}

fn pixel_write<'a>(input: &mut Input<'a>) -> Option<&'a str> {
    input.expect("=")?;
    let value = input.literal()?;
    input.expect(";")?;
    let px = value.strip_suffix("px")?;
    (px.bytes().all(|b| b.is_ascii_digit()) && px.parse::<u16>().is_ok()).then_some(value)
}

fn padding(input: &mut Input<'_>, doc: &Document<'_>) -> Option<Edit> {
    input.expect("document.getElementById(")?;
    let id = input.literal()?;
    input.expect(").offsetHeight;")?;
    input.expect("document.getElementById(")?;
    input.exact_literal(id)?;
    input.expect(").style.padding")?;
    let value = pixel_write(input)?;
    if id.is_empty() {
        return None;
    }
    let item = doc.unique_id(id)?;
    // A physical shorthand can move past logical longhands in the inline
    // declaration order. The browser reading stores only physical sides.
    let style = doc.cascades().nth(item)?.ok()?;
    if [
        "padding-inline-start",
        "padding-inline-end",
        "padding-block-start",
        "padding-block-end",
    ]
    .iter()
    .any(|name| style.get(name).is_some())
    {
        return None;
    }
    Some(Edit::Padding {
        item,
        value: value.into(),
    })
}

// The collection is live. Walking backwards visits each original member
// once, so the transaction can remove them in reverse document order.
fn removals(input: &mut Input<'_>, doc: &Document<'_>) -> Option<Edit> {
    input.exact_word("var")?;
    let list = input.word()?;
    if !global_variable_name(list) {
        return None;
    }
    input.expect("=")?;
    input.expect("document.getElementsByClassName(")?;
    let class = input.literal()?;
    input.expect(");")?;
    input.exact_word("for")?;
    input.expect("(")?;
    input.exact_word("var")?;
    let index = input.word()?;
    if index == list || !global_counter(index) {
        return None;
    }
    input.expect("=")?;
    input.exact_word(list)?;
    input.expect(".length")?;
    input.expect("-")?;
    input.expect("1;")?;
    input.exact_word(index)?;
    input.expect(">=")?;
    input.expect("0;")?;
    input.exact_word(index)?;
    // A line terminator before a postfix operator is a syntax error.
    input.0 = input.0.trim_start_matches([' ', '\t']).strip_prefix("--")?;
    input.expect(")")?;
    input.expect("{")?;
    input.exact_word(list)?;
    input.expect("[")?;
    input.exact_word(index)?;
    input.expect("].remove();")?;
    input.expect("}")?;
    input.eat(";");
    if !css_name(class) {
        return None;
    }
    let items = doc.select_indices(&Selectors::stable_check(&format!(".{class}"))?);
    (!items.is_empty() && items.len() <= MAX_ACTIONS - 2).then_some(Edit::Remove(items))
}

fn class_check<'a>(mut check: Input<'a>, doc: &Document<'_>) -> Option<(&'a str, Selectors)> {
    check.expect("checkLayout(")?;
    let query = check.literal()?;
    check.expect(")")?;
    check.eat(";");
    if !skip_comments(check.0).ok()?.is_empty()
        || !css_name(query.strip_prefix('.')?)
        || !stable_targets(doc)
    {
        return None;
    }
    Some((query, Selectors::stable_check(query)?))
}

fn program(edit: Edit, selectors: Selectors) -> ParsedScript {
    let first = if matches!(edit, Edit::Borders { .. }) {
        ScriptAction::Check {
            selectors: selectors.clone(),
            done: true,
        }
    } else {
        ScriptAction::ForceLayout
    };
    ParsedScript {
        actions: vec![
            first,
            ScriptAction::Flex(edit),
            ScriptAction::Check {
                selectors,
                done: true,
            },
        ],
        has_done_call: false,
        guards: vec![],
        grid_resize: None,
    }
}

// The final body script runs both checks before the harness's load task.
// The intervening query returns a static list in document order.
pub(crate) fn border_recheck(source: &str, doc: &Document<'_>) -> Option<ParsedScript> {
    let mut input = Input(source);
    input.expect("checkLayout(")?;
    let first = input.literal()?;
    input.expect(");")?;
    input.exact_word("for")?;
    input.expect("(")?;
    let binding = match input.word()? {
        "const" | "let" => input.name()?,
        name if name != "async" && global_variable_name(name) => name,
        _ => return None,
    };
    input.exact_word("of")?;
    input.expect("document.querySelectorAll(")?;
    let query = input.literal()?;
    input.expect("))")?;
    input.expect("{")?;
    input.exact_word(binding)?;
    input.expect(".style.borderWidth")?;
    let value = pixel_write(&mut input)?;
    input.expect("}")?;
    let (second, selectors) = class_check(input, doc)?;
    if first != second || !css_name(query.strip_prefix('.')?) || !doc.stable_when_logging() {
        return None;
    }
    let items = doc.select_indices(&Selectors::stable_check(query)?);
    if items.is_empty() || items.len() > MAX_ACTIONS - 2 {
        return None;
    }
    let edit = Edit::Borders {
        items,
        value: value.into(),
    };
    Some(program(edit, selectors))
}

pub(crate) fn before_load(source: &str, doc: &Document<'_>) -> Option<ParsedScript> {
    let mut input = Input(source);
    let edit = if input.eat("document.body.offsetTop;") {
        removals(&mut input, doc)?
    } else {
        padding(&mut input, doc)?
    };
    if !skip_comments(input.0).ok()?.is_empty() {
        return None;
    }
    let body = doc.elements.iter().find(|e| e.name == "body")?;
    let (_, selectors) = class_check(Input(body.attrs.get("onload")?), doc)?;
    Some(program(edit, selectors))
}

pub(crate) fn auto_height(source: &str, doc: &Document<'_>) -> Option<ParsedScript> {
    let mut input = Input(source);
    input.expect("document.body.offsetLeft;")?;
    input.expect("document.body.classList.add(")?;
    let class = input.literal()?;
    input.expect(");")?;
    let (query, selectors) = class_check(input, doc)?;
    let body = doc.elements.iter().position(|e| e.name == "body")?;
    if !doc.elements[body].attrs.is_empty()
        || !css_name(class)
        || class.starts_with(crate::reading::BEFORE_CLASS)
    {
        return None;
    }
    let blocks = doc.select_indices(&selectors);
    if blocks.is_empty() || blocks.len() > MAX_ACTIONS - 2 {
        return None;
    }
    let checks = std::slice::from_ref(&selectors);
    for (from, to) in doc.class_cascades(body, class, checks, &blocks, "height")? {
        if !matches!(crate::values::dimension(from.get("height")?), Some((n, "px")) if n >= 0.)
            || to.get("height") != Some("auto")
        {
            return None;
        }
    }
    let edit = Edit::AutoHeight {
        class: class.into(),
        query: query.into(),
        blocks,
    };
    Some(program(edit, selectors))
}
