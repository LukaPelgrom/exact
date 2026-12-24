//! Native form owners for single-line submit actions.
use crate::{active::events, control_emission::choose, plan::Plan, projection::props};
use exact_kernel_style::{NodeType, PropId};
use exact_plan::EventKind;
use std::collections::BTreeMap;

// Labels and layout containers can separate the fields. An arm boundary
// can change which instances mount, so pair only within one arm.
fn logins<'a>(plan: &'a Plan) -> &'a BTreeMap<usize, usize> {
    plan.facts.login_forms.get_or_init(|| {
        let mut pairs = BTreeMap::new();
        if !plan.handlers.iter().any(|h| h.event == EventKind::Submit) {
            return pairs;
        }
        let mut pending = BTreeMap::new();
        for (site, node) in plan.view_nodes() {
            if node.node_type != NodeType::TextInput as u8 {
                continue;
            }
            let previous = pending.remove(&node.arm);
            let Some(tokens) = props::direct(plan, site, PropId::Autocomplete) else {
                continue;
            };
            let mut tokens = tokens.split_ascii_whitespace();
            let Some(field) = tokens.rfind(|t| !t.eq_ignore_ascii_case("webauthn")) else {
                continue;
            };
            let section = tokens.map(str::to_ascii_lowercase).collect::<Vec<_>>();
            if (field.eq_ignore_ascii_case("username") || field.eq_ignore_ascii_case("email"))
                && !super::textarea(plan, &node)
            {
                pending.insert(node.arm, (site, section));
            } else if field.eq_ignore_ascii_case("current-password")
                && props::direct(plan, site, PropId::Type)
                    .is_some_and(|s| s.eq_ignore_ascii_case("password"))
                && events::form(plan, &node)
            {
                if let Some((user, _)) = previous.filter(|(_, scope)| *scope == section) {
                    pairs.insert(user, site);
                    pairs.insert(site, site);
                }
            }
        }
        pairs
    })
}

fn owner(plan: &Plan, site: usize, fragment: Option<&str>) -> Option<(String, bool)> {
    let password = logins(plan).get(&site)?;
    let prefix = fragment.unwrap_or_default();
    Some((
        format!("_exact_login_{prefix}@{password}"),
        site == *password,
    ))
}

fn scoped(plan: &Plan, site: usize) -> bool {
    !plan.component_defs.is_empty() || props::idref::repeated_site(plan, site)
}

pub(crate) fn repeated(plan: &Plan) -> bool {
    logins(plan).keys().any(|&site| scoped(plan, site))
}

pub(crate) fn needed(plan: &Plan) -> bool {
    logins(plan)
        .keys()
        .any(|&site| crate::focus::reachable(plan, site))
}

pub(crate) const BUTTON: &str = r#"<button type="submit" hidden data-k="submit"></button>"#;

// A form with two text fields needs a default button for implicit submission.
// Keep its synthetic click out of authored presses and allow the default only
// for the password. If the username also submits, its enclosing form
// still carries that action even though the password form owns both inputs.
pub(crate) fn install(embedded: bool) -> String {
    let options = choose(
        embedded,
        "{capture:true,signal:routeEmbedAc.signal}",
        "true",
    );
    let listener = crate::events::compact_script(include_str!("login-click.js"));
    format!("r.addEventListener('click',{listener},{options});")
}

pub(crate) fn split_guard(plan: &Plan) -> String {
    crate::control_emission::optional(needed(plan), || {
        let listener = install(false);
        format!("if(!r._login){{r._login=1;{listener}}}")
    })
}

pub(crate) fn document(
    plan: &Plan,
    page: &mut crate::projection::Page,
    census: &crate::census::Census,
    runner: &exact_core_engine::DevStyleSnapshot,
) {
    if census.native || census.embed.is_some() || !needed(plan) {
        return;
    }
    if !plan.facts.tx_split && !census.split_regions {
        page.cold.login = true;
        return;
    }
    // The first request document supplies the whole continuation, even
    // when its own route has no fields and will lose its activation.
    if census.split_regions && plan.facts.route_arms.is_none() {
        if let Some(arms) = crate::regions::own_selection(plan, runner) {
            let mut route = plan.selection();
            route.facts.route_arms = Some(arms);
            if !needed(&route) {
                return;
            }
        }
    }
    // A deferred route drops its early recorder. Keep the guard ahead of
    // the fields and let later route templates share it on this root.
    let script = [
        "<script>{const s=document.currentScript,r=s.parentNode;",
        &split_guard(plan),
        "s.remove()}</script>",
    ]
    .concat();
    page.html.insert_str(0, &script);
}

pub(crate) fn cold(
    plan: &Plan,
    site: exact_plan::NodesId,
    census: &crate::census::Census,
    path: impl FnOnce() -> String,
    attrs: &mut String,
) -> Option<String> {
    let (base, password) = owner(plan, site.0 as usize, census.fragment.as_deref())?;
    let id = base + &exact_location::encode_uri_component(&path());
    if password {
        Some(id)
    } else {
        attrs.push_str(&format!(" form=\"{id}\""));
        None
    }
}

pub(crate) fn open(html: &mut String, pane: Option<String>, login: Option<&str>, key: String) {
    let mut wrapper = pane
        .filter(|a| !a.is_empty())
        .unwrap_or_else(|| format!(" style=\"{}\"", crate::projection::SUBMIT_FORM_STYLE));
    if let Some(id) = login {
        wrapper.push_str(&format!(" id=\"{id}\""));
    }
    html.push_str(&format!("<form novalidate{wrapper}{key}>"));
}

pub(crate) fn live(
    plan: &Plan,
    site: usize,
    fragment: Option<&str>,
    attrs: &mut Vec<String>,
) -> Option<String> {
    let (base, password) = owner(plan, site, fragment)?;
    let id = if scoped(plan, site) {
        format!("'{base}'+encodeURIComponent(k)")
    } else {
        format!("'{base}'")
    };
    if password {
        Some(id)
    } else {
        attrs.push(format!("form:{id}"));
        None
    }
}

pub(crate) fn form_row(
    id: usize,
    row: String,
    pane: Option<Vec<String>>,
    inert: &str,
    login: Option<String>,
) -> String {
    let mut attrs = pane.map_or_else(
        || format!("style:'{}'", crate::projection::SUBMIT_FORM_STYLE),
        |attrs| attrs.join(","),
    );
    let mut children = row;
    if let Some(owner) = login {
        attrs.push_str(&format!(",id:{owner}"));
        children
            .push_str(",{tag:'button',key:'submit',attrs:{type:'submit',hidden:''},children:[]}");
    }
    format!(
        "{{tag:'form',key:'f{id}'+k,attrs:{{novalidate:'',{attrs}}}{inert},children:[{children}]}}"
    )
}
