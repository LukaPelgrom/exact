//! A route module holds the views only that route can draw. Routes that share a
//! large view load one additional module on first use (LLP 1191 D2.3).
//! A moved arm reads the shared library through `$a`. Its stub draws through
//! the module once the loader has installed it.
//!
//! A missing view rolls its turn back until the module arrives. A session with blur
//! handlers keeps separate retries for an arrived entry and a competing action.
//! A new visit retires both. If the field's module fails to load, the
//! browser still owns the arrival, so the turn follows it without the field edit.
//! An ordinary action stays refused until a new attempt (LLP 1177.022 I1).
//! A document loads its own routes before activation.
use super::data_library::{read, splice, through};
use crate::{census::Census, plan::Plan};
use exact_plan::{Opcode as O, RegionKind, Stdlib, StrId};
use std::collections::{BTreeMap, BTreeSet};

/// A route module's handle on the library.
const ARMS: &str = "$a";
/// How a route module that holds its view exports it.
pub(super) const ARM_EXPORT: &str = "export function regionArm($a){";
/// The least view code worth a fetch of its own.
pub(super) const ARM_BYTES: usize = 1_024;
const HEAD: &str = "function regionLibrary($c){";
/// The names the moved views add to the library and read from the runtime module.
const NAMES: [&str; 9] = [
    "regionTurn",
    "regionWait",
    "regionArm",
    "regionArms",
    "regionScope",
    "regionVisit",
    "regionEntry",
    "regionLoaded",
    "regionModule",
];

pub(super) const GROUP: &str = "$group:";

/// Direct comparisons need no evaluation. A stack row must refer to the entry
/// at its own lexical depth, even inside the implicit not-found conditional.
fn direct<'p>(plan: &'p Plan, id: usize) -> Option<&'p str> {
    let row = &plan.regions[id];
    if let Some(name) = super::direct_name_guard(plan, row.subject) {
        return Some(name);
    }
    let test = exact_plan::bytecode::instructions(plan.code(row.subject))
        .map(|i| i.map(|i| (i.op, i.args[0])))
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    let [entry @ .., (O::Str, name), (O::Eq, _), (O::Return, _)] = test.as_slice() else {
        return None;
    };
    let name = plan.str(StrId(*name as u32));
    #[cfg(test)]
    if plan.facts.publication_work.any_route_test {
        return Some(name);
    }
    let router =
        |code, f: Stdlib| crate::route_scroll::router_projection(plan, code, O::Call, f as u64);
    if let [(O::LoadDerive, id), (O::Field, 1)] = entry {
        let d = &plan.derives[*id as usize];
        return (d.owner.is_none() && router(d.body, Stdlib::Top)).then_some(name);
    }
    let [(O::LoadItem, depth), (O::Field, 1)] = entry else {
        return None;
    };
    #[cfg(test)]
    if plan.facts.publication_work.item_frame_zero && *depth != 0 {
        return None;
    }
    let arm = row.arm?;
    let each = crate::expr::Scope::at_arm(plan, arm).frame_region(*depth)?;
    let row = plan.region(each);
    (row.kind == RegionKind::Each
        && (router(row.subject, Stdlib::Stack)
            || crate::route_scroll::entry_tabs(plan, each).is_some()))
    .then_some(name)
}

#[derive(Default)]
pub(crate) struct RouteTargets {
    direct: BTreeMap<usize, String>,
    possible: BTreeMap<usize, BTreeSet<String>>,
    seen: BTreeSet<String>,
}

impl RouteTargets {
    pub(crate) fn contains(&self, id: usize) -> bool {
        self.direct.contains_key(&id) || self.possible.contains_key(&id)
    }

    /// Only a false result independent of changing inputs rules out a route.
    /// Use the snapshot's tracked reads so a short-circuited state read in
    /// `isTool && open` leaves a proof on every non-tool route.
    pub(crate) fn observe(&mut self, plan: &Plan, runner: &exact_core_engine::DevStyleSnapshot) {
        let Ok(name) = super::route_name(runner) else {
            return;
        };
        if self.seen.is_empty() {
            let names: BTreeSet<String> = plan
                .routes
                .iter()
                .map(|r| plan.str(r.name).into())
                .collect();
            for (id, row) in plan.regions.iter().enumerate() {
                if row.kind != RegionKind::When {
                    continue;
                }
                if let Some(route) = direct(plan, id) {
                    if names.contains(route) {
                        self.direct.insert(id, route.into());
                    }
                } else if super::route_name_guard(plan, row.subject, true).is_some() {
                    self.possible.insert(id, names.clone());
                }
            }
        }
        if !self.seen.insert(name.clone()) {
            return;
        }
        for (&id, routes) in &mut self.possible {
            if super::false_reads(plan, runner, plan.regions[id].subject, false)
                .is_some_and(|slots| slots.is_empty())
            {
                routes.remove(&name);
            }
        }
    }

    pub(super) fn target(&self, id: usize, total: usize) -> Option<String> {
        if let Some(route) = self.direct.get(&id) {
            return Some(route.clone());
        }
        let routes = self.possible.get(&id)?;
        match routes.len() {
            0 => None,
            1 => routes.first().cloned(),
            n if n * 2 <= total => Some(format!(
                "{GROUP}{}",
                routes.iter().cloned().collect::<Vec<_>>().join("+")
            )),
            _ => None,
        }
    }
}

/// The statements reachable from `from`, entering no statement `stop` refuses after the first.
fn reach(
    edges: &[BTreeSet<usize>],
    from: &[usize],
    stop: impl Fn(usize) -> bool,
) -> BTreeSet<usize> {
    let (mut seen, mut pending): (BTreeSet<usize>, Vec<usize>) = (BTreeSet::new(), from.to_vec());
    while let Some(at) = pending.pop() {
        if !seen.insert(at) {
            continue;
        }
        pending.extend(edges[at].iter().filter(|&&to| !stop(to)));
    }
    seen
}

/// Whether `source` parses as a module.
fn parses(source: &str) -> Result<(), String> {
    let allocator = oxc_allocator::Allocator::default();
    let parsed = oxc_parser::Parser::new(&allocator, source, oxc_span::SourceType::mjs()).parse();
    match parsed.diagnostics.first() {
        Some(error) => Err(format!("A data split module does not parse: {error:?}")),
        None => Ok(()),
    }
}

/// Moves each route's view into its module, given each routed module by route name and the
/// conditionals the view emitted that select a route, and returns the library that remains.
/// Nothing moves when the library declares no `turn` to refuse with, or binds a name the move
/// needs.
pub(super) fn split(
    library: &str,
    modules: &BTreeMap<&str, String>,
    views: &mut BTreeMap<String, String>,
    plan: &Plan,
    census: &Census,
) -> Result<Option<String>, String> {
    let body = library
        .strip_prefix(HEAD)
        .and_then(|rest| rest.strip_suffix('}'))
        .ok_or("The shared library does not open as one function")?;
    let a = read(&format!("export default function($c){{{body}}}"))?;
    let taken = |name: &str| a.symbols.contains(name) || a.globals.iter().any(|(g, _)| g == name);
    let turn = a
        .statements
        .iter()
        .position(|s| s.hoisted && s.names == ["turn"]);
    let Some(turn) = turn.filter(|_| {
        !a.bound["turn"].iter().any(|u| u.write)
            && a.statements.iter().any(|s| s.names == ["routeTop"])
            && !NAMES.iter().chain([&ARMS]).any(|n| taken(n))
    }) else {
        return Ok(None);
    };
    let declares: BTreeMap<_, _> = a.declarations().collect();
    let references = a.references();
    let edges: Vec<BTreeSet<_>> = references
        .iter()
        .map(|uses| {
            uses.iter()
                .filter_map(|(n, _)| declares.get(n).copied())
                .collect()
        })
        .collect();
    // Move a function only when every call selects the same route set.
    let mut sites = BTreeMap::<&str, Vec<String>>::new();
    for pair in &a.dispatches {
        if let Some(&id) = census.route_selectors.get(pair) {
            if let Some(route) = census.route_targets.target(id, plan.routes.len()) {
                sites.entry(&pair.1).or_default().push(route);
            }
        }
    }
    let mut roots = BTreeMap::<&str, Vec<usize>>::new();
    for (callee, uses) in &sites {
        let route = uses[0].as_str();
        let members = route.strip_prefix(GROUP).unwrap_or(route);
        let Some(&at) = declares.get(callee) else {
            continue;
        };
        // Each dispatch is a distinct reference bound in the library's scope.
        if uses.len() == a.bound[*callee].len()
            && uses.iter().all(|r| r == route)
            && a.statements[at].hoisted
            && at != turn
            && (plan.facts.route_options.client_shell
                || members.split('+').all(|name| modules.contains_key(name)))
        {
            #[cfg(test)]
            if census.publication_work.keep_data_views
                || census.publication_work.one_data_arm && roots.contains_key(route)
            {
                continue;
            }
            roots.entry(route).or_default().push(at);
        }
    }
    let arms: BTreeSet<usize> = roots.values().flatten().copied().collect();
    let entries: Vec<usize> = (0..a.statements.len())
        .filter(|&i| a.statements[i].names.is_empty())
        .collect();
    let base = reach(&edges, &entries, |i| arms.contains(&i));
    let reached: BTreeMap<&str, BTreeSet<usize>> = roots
        .iter()
        .map(|(route, at)| (*route, reach(&edges, at, |i| arms.contains(&i))))
        .collect();
    let (mut moved, mut stubs, mut context) = (BTreeSet::new(), BTreeMap::new(), BTreeMap::new());
    'routes: for (route, at) in &roots {
        let own: BTreeSet<usize> = reached[route]
            .iter()
            .copied()
            .filter(|i| !base.contains(i))
            .filter(|i| !reached.iter().any(|(r, set)| r != route && set.contains(i)))
            .filter(|&i| a.statements[i].hoisted || !a.statements[i].live)
            .collect();
        let bytes: usize = own
            .iter()
            .map(|&i| a.statements[i].end - a.statements[i].start)
            .sum();
        let minimum = if route.starts_with(GROUP) {
            32 * 1024
        } else {
            ARM_BYTES
        };
        if bytes < minimum {
            continue;
        }
        let mut reads = BTreeMap::new();
        let mut text = ARM_EXPORT.to_owned();
        for &i in &own {
            let s = &a.statements[i];
            let mut points = vec![];
            for &(name, u) in &references[i] {
                if declares.get(name).is_some_and(|d| own.contains(d)) {
                    continue;
                }
                if u.destructures {
                    continue 'routes;
                }
                *reads.entry(name.to_owned()).or_insert(false) |= u.write;
                points.extend(through(ARMS, name, u));
            }
            text.push_str(&splice(&a.source, s.start..s.end, &points, &[]));
            if !text.ends_with([';', '}']) {
                text.push(';');
            }
        }
        let names: Vec<&str> = at
            .iter()
            .map(|&i| a.statements[i].names[0].as_str())
            .collect();
        text.push_str(&format!("return{{{}}}}}", names.join(",")));
        parses(&text)?;
        views.insert((*route).into(), text);
        for (name, written) in reads {
            *context.entry(name).or_insert(false) |= written;
        }
        moved.extend(own);
        stubs.extend(at.iter().map(|&i| (i, *route)));
    }
    if stubs.is_empty() {
        return Ok(None);
    }
    let blur = declares.contains_key("routeBlur");
    let fields = a.context_fields(&declares, &context);
    let mut out = if plan.facts.route_options.client_shell {
        "function regionLibrary(regionModule,$c){".to_owned()
    } else {
        HEAD.to_owned()
    };
    for (i, s) in a.statements.iter().enumerate() {
        if let Some(route) = stubs.get(&i) {
            out.push_str(&format!(
                "function {0}(...a){{return regionArm({1}).{0}(...a)}}",
                s.names[0],
                crate::resource::quote(route)
            ));
            continue;
        }
        if moved.contains(&i) {
            continue;
        }
        if i + 1 == a.statements.len() {
            if blur || !plan.route_guards.is_empty() {
                // A guarded visit can outlive a session change even without a field.
                // Capture clears the old wait before the entry listener installs the new one.
                out.push_str(&crate::routes::select_template(
                    include_str!("blur-retry.js"),
                    "field-retry",
                    blur,
                ));
            } else {
                out.push_str(concat!(
                    "function turn(...a){const o=routeTop(),v=regionTurn(...a),p=v==='CommitRefused'&&turn.error?.regionPending;",
                    "if(routeTop()[0]!==o[0])regionVisit++;",
                    "if(!p)return v;",
                    "const t=++regionVisit,u=location.href,tr=traversing;regionEntry=historyEntry().key;",
                    "p.then(()=>{if(t!==regionVisit||tr===true&&u!==location.href)return;",
                    "traversing=tr;try{if(turn(...a)!=='Accepted')return}finally{traversing=false}",
                    "if(tr===true)routeRestore()},e=>console.error(e));",
                    "return 'Deferred'}",
                    "let regionScope,regionVisit=0,regionEntry;addEventListener('popstate',()=>{const k=historyEntry().key;if(!globalThis.navigation||k!==regionEntry){regionEntry=k;regionVisit++;}});",
                ));
            }
            out.push_str(concat!(
                "const regionArms=new Map();",
                "function regionArm(name){let f=regionArms.get(name);if(!f){const m=regionLoaded.get(name);",
                "if(!m)throw{regionPending:regionModule(name)};",
            ));
            out.push_str(&format!(
                "regionArms.set(name,f=m.regionArm(regionScope??={{{fields}}}));}}return f}}"
            ));
        }
        let text = a.text(s);
        if i == turn {
            let rest = text
                .strip_prefix("function turn(")
                .ok_or("The library's turn is not one function declaration")?;
            out.push_str("function regionTurn(");
            out.push_str(rest);
        } else {
            out.push_str(text);
        }
        if !out.ends_with([';', '}']) {
            out.push(';');
        }
    }
    out.push('}');
    parses(&out)?;
    Ok(Some(out))
}
