use crate::plan::Plan;

pub(crate) fn surface_paint(
    plan: &Plan,
    census: &mut crate::census::Census,
    site: usize,
    binding: exact_plan::BindingsRow,
    property: &str,
    text: &str,
) -> Result<(), String> {
    use exact_kernel_style::StyleId;
    let parts = contract_lower::part_colors::components(property, text)?;
    let tuples = crate::mode::control_tuples(plan, exact_plan::NodesId(site as u32));
    let color = exact_plan::BindingsRow {
        kind: exact_plan::BindingKind::Style,
        id: StyleId::TextColor as u16,
        ..binding
    };
    let mut colors = Vec::with_capacity(parts.len());
    for part in parts {
        let (leaf, _) =
            crate::mode::leaf(plan, &color, &exact_plan::Value::str(part), &tuples, census)?;
        census.paired_paint |= leaf.paired;
        let css = leaf
            .text
            .strip_prefix("color:")
            .and_then(|s| s.strip_suffix(';'))
            .ok_or("expected a color declaration")?;
        colors.push(css.to_owned());
    }
    let value = if colors.is_empty() {
        "auto".into()
    } else {
        colors.join(" ")
    };
    let rule = census.control_paint.entry(site).or_default();
    use std::fmt::Write;
    let owner = format!(r#"[data-exact-control="{site}"]"#);
    if let Some(property) = property.strip_prefix("::backdrop ") {
        write!(rule, "dialog{owner}::backdrop{{{property}:{value}}}").unwrap();
    } else if let Some(property) = property.strip_prefix("::selection ") {
        // Each originating element inherits its nearest selection theme, including a field's editor.
        let var = format!("--exact-selection-{property}");
        write!(rule, "@media (forced-colors:none){{{owner}{{{var}:{value}}}:where({owner},{owner} *)::selection{{{property}:var({var})}}}}").unwrap();
    } else {
        write!(
            rule,
            "@media (forced-colors:none){{{owner}{{scrollbar-color:{value}}}}}"
        )
        .unwrap();
    }
    Ok(())
}

pub(crate) fn part_rule(plan: &Plan, name: &str, value: &str) -> Result<(), String> {
    let Some(&(part, _, property)) = contract_lower::dataset::PAINT_PARTS
        .iter()
        .find(|&&(_, key, _)| name.strip_prefix("data-") == Some(key))
    else {
        return Ok(());
    };
    if !contract_lower::dataset::part_value(property, value) {
        return Err(format!("invalid {part}"));
    }
    let mut rules = plan.facts.part_rules.borrow_mut();
    if matches!(property, "transition" | "box-shadow") {
        // Active wins over hover regardless of the order of the collected rules.
        let (pointer, state) = match part.split_once("::").map(|(state, _)| state) {
            Some(":active") => ("", ":enabled:active"),
            Some(":hover") => (" and (any-hover:hover)", ":enabled:where(:hover)"),
            _ => ("", ""),
        };
        let motion = "(prefers-reduced-motion:no-preference) and ";
        let motion = crate::control_emission::pick(property == "transition", motion);
        for pseudo in ["::-webkit-slider-thumb", "::-moz-range-thumb"] {
            rules.insert(format!("@media {motion}(forced-colors:none){pointer}{{input[{name}=\"{value}\"]{state}{pseudo}{{{property}:{value}}}}}"));
        }
    } else if part.starts_with("::slider-") {
        let scalar = if matches!(property, "height" | "width") {
            format!("{}px", value.strip_suffix("px").unwrap_or(value))
        } else {
            value.to_owned()
        };
        rules.insert(format!(
            "input[{name}=\"{value}\"]{{--{}:{scalar}}}",
            &name[5..]
        ));
        rules.insert(include_str!("slider.css").trim().to_owned());
    } else if part.starts_with("::color-swatch ") {
        let input = format!("input[type=color][{name}=\"{value}\"]");
        let size = value.strip_suffix("px").unwrap_or(value);
        rules.insert(format!(
            "{input}::-webkit-color-swatch-wrapper{{padding:0}}"
        ));
        for pseudo in ["::-webkit-color-swatch", "::-moz-color-swatch"] {
            rules.insert(format!("{input}{pseudo}{{{property}:{size}px}}"));
        }
    } else {
        rules.insert(format!(
            "dialog[{name}=\"{value}\"]::backdrop{{{property}:{value}}}"
        ));
    }
    Ok(())
}

/// Checks a `backgroundMaterial` name, records its rule on `plan` and tells whether it paints.
pub(super) fn material(plan: Option<&Plan>, name: Option<&str>) -> Result<bool, String> {
    if name == Some("none") {
        return Ok(false);
    }
    let (name, row) = name
        .and_then(|name| Some((name, exact_kernel_style::generated::material(name)?)))
        .ok_or("backgroundMaterial needs a material's name or none")?;
    let marked = format!("[data-exact-material={name}]");
    // An authored background replaces the tint, so the tint has no specificity. A pressable's
    // inline reset would beat that, so it reads the property. The filter beats an authored one.
    let paint = |tint: &str, filter: &str| {
        format!(":where({marked}){{background-color:{tint}}}{marked}{{--exact-tint:{tint}!important;backdrop-filter:{filter}!important}}")
    };
    let [light, dark] = [row.light, row.dark].map(|c| format!("#{:08x}", u32::from_be_bytes(c)));
    let tint = format!("light-dark({light},{dark})");
    let filter = format!("blur({}px) saturate({}%)", row.blur, row.saturate);
    let (material, opaque) = (paint(&tint, &filter), paint("Canvas", "none"));
    let query = "@media (prefers-reduced-transparency:reduce),(forced-colors:active)";
    let rule = format!("{material}{query}{{{opaque}}}");
    if let Some(plan) = plan {
        plan.facts.materials.borrow_mut().insert(rule);
    }
    Ok(true)
}

/// The attribute of a material that state selects.
pub(super) fn live_material(
    plan: &Plan,
    code: exact_plan::Code,
    scope: &crate::expr::Scope,
) -> Result<String, String> {
    let mut paints = false;
    let mut print = |value: &exact_plan::Value| {
        paints |= material(Some(plan), value.as_str())?;
        Ok(crate::resource::quote(value.as_str().unwrap_or_default()))
    };
    let name = match crate::bindings::fixed_value(plan, code) {
        Some(value) => print(&value)?,
        None => crate::expr::finite(plan, code, scope, &mut print)?.0,
    };
    // Live attributes must clear the previous material when its branch stops matching.
    Ok(if paints {
        super::script_attribute("data-exact-material", &name)
    } else {
        "...{}".into()
    })
}

/// A route template brings the material rules that the opening document may lack.
pub(crate) fn install_materials(plan: &Plan) -> String {
    let rules: String = plan.facts.materials.take().into_iter().collect();
    crate::control_emission::optional(!rules.is_empty(), || {
        format!(
            "document.head.append(Object.assign(document.createElement('style'),{{textContent:{}}}));",
            crate::resource::quote(&rules)
        )
    })
}

/// A pressable drops its browser look. Its own property keeps an outer material's tint out.
pub(crate) fn pressable_reset(plan: &Plan, site: usize) -> String {
    use crate::projection::{props, RESET};
    let id = exact_kernel_style::PropId::BackgroundMaterial;
    let unpainted = props::binding(plan, site, id).is_none_or(|row| {
        let fixed = crate::bindings::fixed_value(plan, row.expr);
        fixed.is_some_and(|name| name.as_str() == Some("none"))
            || props::literal(plan, site, id).as_deref() == Some("none")
    });
    if unpainted {
        return RESET.into();
    }
    let tint = "--exact-tint:initial;background:var(--exact-tint,none)";
    RESET.replacen("background:none", tint, 1)
}
