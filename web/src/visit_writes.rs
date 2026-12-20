//! Sensitive controls and build-time value dependencies (LLP 1172.007.000 D5).
use crate::{
    address_check::{self, Sink},
    plan::Plan,
    projection::props,
};
use exact_kernel_style::{NodeType, PropId};
use exact_plan::bytecode::instructions;
use exact_plan::{Code, NodesRow, Opcode, RegionKind, Stdlib, StrId};
use std::{
    cell::OnceCell,
    collections::{BTreeMap, BTreeSet},
};

pub(crate) fn first_sensitive_field(plan: &Plan) -> Option<usize> {
    // Classification may lower expressions, but it must not select page helpers.
    let probe = Plan::new(plan);
    let mut failures = vec![None; plan.regions.len()];
    probe
        .nodes
        .iter()
        .enumerate()
        .find_map(|(site, node)| sensitive(&probe, &mut failures, site, &node).then_some(site))
}

fn sensitive(plan: &Plan, failures: &mut [Option<bool>], site: usize, node: &NodesRow) -> bool {
    let could_be_input = if node.node_type == NodeType::TextInput as u8 {
        true
    } else {
        match crate::projection::nodes::plan_element(plan, node) {
            Ok((tag, _)) if tag == "select" => false,
            Ok((tag, _)) if tag != "input" => return false,
            _ => true,
        }
    };
    let mut property = |id, test: &dyn Fn(&str) -> bool| {
        props::binding(plan, site, id).is_some_and(|binding| {
            if let Some(value) = crate::routes::split::literal_value(plan, binding.expr) {
                return test(value);
            }
            let mut scope = crate::expr::Scope::with_arm_cache(plan, node.arm, failures);
            scope.finite_items = true;
            scope.budget = Some(Default::default());
            crate::expr::finite(
                plan,
                binding.expr,
                &scope,
                &mut |value| match value.as_str() {
                    Some(value) if !test(value) => Ok(String::new()),
                    _ => Err("field can be sensitive".into()),
                },
            )
            .is_err()
        })
    };
    if could_be_input
        && property(PropId::Type, &|value| {
            value.eq_ignore_ascii_case("password")
        })
    {
        return true;
    }
    // HTML autofill processing step 8 falls back to the default for a token
    // list ending in off. Excluding it here also covers ambiguous lists.
    // Step 15 records webauthn as a credential type and keeps the preceding
    // autofill field, so username webauthn leaves the username text ordinary.
    property(PropId::Autocomplete, &|value| autofill(value, true))
}

fn autofill(value: &str, sensitive: bool) -> bool {
    value.split_ascii_whitespace().any(|token| {
        let token = token.to_ascii_lowercase();
        token.starts_with("cc-")
            || matches!(
                token.as_str(),
                "one-time-code" | "current-password" | "new-password"
            )
            || sensitive
                && matches!(
                    token.as_str(),
                    "off" | "transaction-currency" | "transaction-amount"
                )
    })
}

fn credential<'p>(
    raw: &'p exact_plan::Plan,
    probe: &OnceCell<Plan<'p>>,
    failures: &mut [Option<bool>],
    site: usize,
    node: &exact_plan::NodesRow,
) -> bool {
    let mut property = |id, test: fn(&str) -> bool| {
        props::binding(raw, site, id).is_some_and(|binding| {
            if let Some(value) = crate::routes::split::literal_value(raw, binding.expr) {
                return test(value);
            }
            let plan = probe.get_or_init(|| Plan::new(raw));
            let mut scope = crate::expr::Scope::with_arm_cache(plan, node.arm, failures);
            scope.finite_items = true;
            crate::expr::any_finite_alternative(plan, binding.expr, &scope, test)
        })
    };
    property(PropId::Type, |value| value.eq_ignore_ascii_case("password"))
        || property(PropId::Autocomplete, |value| autofill(value, false))
}

#[path = "address_payloads.rs"]
mod address_payloads;

pub(crate) fn addresses(raw: &exact_plan::Plan) -> Result<Vec<(usize, Sink)>, String> {
    if !address_payloads::has_credential_events(raw) {
        return Ok(Vec::new());
    }
    let probe = OnceCell::new();
    let mut failures = vec![None; raw.regions.len()];
    let sites: Vec<_> = raw
        .nodes
        .iter()
        .enumerate()
        .filter_map(|(site, node)| {
            (address_payloads::control(&node)
                && credential(raw, &probe, &mut failures, site, &node))
            .then_some(site)
        })
        .collect();
    if sites.is_empty() {
        return Ok(Vec::new());
    }
    let plan = probe.get_or_init(|| Plan::new(raw));
    let fields = address_payloads::seeds(plan, sites);
    if fields.is_empty() {
        return Ok(Vec::new());
    }
    let mut graph = Graph::new(plan)?;
    graph.walk(plan)?;
    address_payloads::attach(&mut graph, plan)?;
    let mut leaks = BTreeSet::new();
    for (site, origins) in fields {
        let seeds: Vec<_> = origins
            .into_iter()
            .map(|(action, param)| graph.actions[action].params + param)
            .collect();
        let marked = graph.close(&seeds);
        leaks.extend(
            graph
                .sinks
                .iter()
                .filter_map(|&(sink, vertex)| marked[vertex].then_some((site, sink))),
        );
    }
    Ok(leaks.into_iter().collect())
}

// A vertex names a value. Sharing intermediate vertices keeps each operand,
// including each reference to a derive or a local, to one edge per use.
struct Graph {
    edges: Vec<Vec<usize>>,
    clean: usize,
    sinks: Vec<(Sink, usize)>,
    url_args: BTreeMap<StrId, Vec<usize>>,
    derives: usize,
    arms: usize,
    outer_arms: Vec<usize>,
    actions: Vec<Action>,
}

struct Action {
    params: usize,
    captures: BTreeMap<usize, usize>,
}

struct Branch {
    end: usize,
    base: usize,
    callbacks: usize,
    locals: usize,
    last_local: Option<usize>,
    otherwise: Option<usize>,
    yes: Option<usize>,
    short_circuit: bool,
}

impl Graph {
    fn new(plan: &Plan) -> Result<Self, String> {
        let derives = plan.slots.len();
        let arms = derives + plan.derives.len();
        let clean = arms + plan.arms.len();
        let mut next = clean + 1;
        let actions = plan
            .actions
            .iter()
            .map(|action| {
                let params = next;
                next += action.params.len as usize;
                Action {
                    params,
                    captures: BTreeMap::new(),
                }
            })
            .collect();
        let mut graph = Self {
            edges: vec![Vec::new(); next],
            clean,
            sinks: Vec::new(),
            url_args: address_check::url_arguments(plan)?,
            derives,
            arms,
            outer_arms: Vec::new(),
            actions,
        };
        graph.outer_arms = plan
            .arms
            .iter()
            .map(|arm| {
                let owner = plan.region(arm.region);
                graph.scope(owner.arm)
            })
            .collect();
        Ok(graph)
    }

    fn walk(&mut self, plan: &Plan) -> Result<(), String> {
        for (id, slot) in plan.slots.iter().enumerate() {
            let value = self.code(plan, slot.init, 0, self.scope(slot.owner), None)?;
            self.edge(value, id);
        }
        for (id, action) in plan.actions.iter().enumerate() {
            self.code(
                plan,
                action.body,
                self.actions[id].params,
                self.clean,
                Some(id),
            )?;
        }
        for site in &plan.component_uses {
            let def = plan.component_def(site.def);
            let scope = self.scope(plan.caller_arm(site));
            for (arg, prop) in site.args.iter().zip(def.props.iter()) {
                let value = self.code(plan, plan.arg(arg).expr, 0, scope, None)?;
                self.edge(value, self.derives + prop.0 as usize);
            }
        }
        for frame in &plan.component_use_frames {
            let site = plan.component_use(frame.use_id);
            let Some(def) = plan.def_frame(site.def) else {
                continue;
            };
            let scope = self.scope(plan.caller_arm(site));
            for (id, prop) in frame.action_args.iter().zip(def.action_props.iter()) {
                let binding = plan.component_use_action(id);
                let target = self.actions[binding.target.0 as usize].params;
                let mut params =
                    (0..plan.action(binding.target).params.len as usize).map(|i| target + i);
                for (arg, param) in binding.curried.iter().zip(&mut params) {
                    let value = self.code(plan, plan.arg(arg).expr, 0, scope, None)?;
                    self.edge(value, param);
                }
                let first = self.actions[prop.0 as usize].params;
                for (i, param) in params
                    .take(plan.action(prop).params.len as usize)
                    .enumerate()
                {
                    self.edge(first + i, param);
                }
            }
        }
        for (id, derive) in plan.derives.iter().enumerate() {
            let value = self.code(plan, derive.body, 0, self.scope(derive.owner), None)?;
            self.edge(value, self.derives + id);
        }
        for (id, resource) in plan.resources.iter().enumerate() {
            self.resource_address(plan, id, resource)?;
        }
        for region in &plan.regions {
            let outer = self.scope(region.arm);
            let bound = if region.kind != RegionKind::When {
                self.code(plan, region.subject, 0, outer, None)?
            } else {
                self.clean
            };
            if let Some(arm) = region.arms.iter().next() {
                self.edge(bound, self.scope(Some(arm)));
            }
        }
        for (site, node) in plan.nodes.iter().enumerate() {
            let scope = self.scope(node.arm);
            for handler in node.handlers.iter().map(|id| plan.handler(id)) {
                let action = handler.action.0 as usize;
                let params = self.actions[action].params;
                for (i, arg) in handler.args.iter().enumerate() {
                    let value = self.code(plan, plan.arg(arg).expr, 0, scope, None)?;
                    self.edge(value, params + i);
                }
                for (depth, target) in self.actions[action].captures.clone() {
                    self.edge(self.frame_at(scope, depth), target);
                }
            }
            for property in address_check::PROPERTIES {
                if let Some(binding) = props::binding(plan, site, property) {
                    let value = self.code(plan, binding.expr, 0, scope, None)?;
                    self.sink(Sink::Property { site, property }, [value]);
                }
            }
        }
        Ok(())
    }

    fn resource_address(
        &mut self,
        plan: &Plan,
        id: usize,
        resource: &exact_plan::ResourcesRow,
    ) -> Result<(), String> {
        let Some(arguments) = self.url_args.get(&resource.source).cloned() else {
            return Ok(());
        };
        let param = if let Some((list, _)) = plan.resource_each(resource) {
            self.code(plan, list, 0, self.clean, None)?
        } else {
            self.clean
        };
        let mut url = Vec::new();
        for (i, arg) in resource.args.iter().enumerate() {
            if arguments.contains(&i) {
                url.push(self.code(plan, plan.arg(arg).expr, param, self.clean, None)?);
            }
        }
        self.sink(Sink::Resource(id), url);
        Ok(())
    }

    fn frame_at(&self, mut frame: usize, depth: usize) -> usize {
        for _ in 0..depth {
            if frame == self.clean {
                break;
            }
            frame = self.outer_arms[frame - self.arms];
        }
        frame
    }

    fn capture(&mut self, action: usize, depth: usize) -> usize {
        if let Some(&vertex) = self.actions[action].captures.get(&depth) {
            return vertex;
        }
        let vertex = self.value([]);
        self.actions[action].captures.insert(depth, vertex);
        vertex
    }

    fn sink(&mut self, sink: Sink, values: impl IntoIterator<Item = usize>) {
        let vertex = self.value(values);
        self.sinks.push((sink, vertex));
    }

    fn scope(&self, arm: Option<exact_plan::ArmsId>) -> usize {
        arm.map_or(self.clean, |id| self.arms + id.0 as usize)
    }

    fn edge(&mut self, read: usize, write: usize) {
        if read != self.clean {
            self.edges[read].push(write);
        }
    }

    fn value(&mut self, inputs: impl IntoIterator<Item = usize>) -> usize {
        let vertex = self.edges.len();
        self.edges.push(Vec::new());
        for input in inputs {
            self.edge(input, vertex);
        }
        vertex
    }

    fn close(&self, seeds: &[usize]) -> Vec<bool> {
        let mut marked = vec![false; self.edges.len()];
        let mut pending = Vec::new();
        for &seed in seeds {
            if !marked[seed] {
                marked[seed] = true;
                pending.push(seed);
            }
        }
        while let Some(read) = pending.pop() {
            for &write in &self.edges[read] {
                if !marked[write] {
                    marked[write] = true;
                    pending.push(write);
                }
            }
        }
        marked
    }

    fn code(
        &mut self,
        plan: &Plan,
        code: Code,
        params: usize,
        frame: usize,
        action: Option<usize>,
    ) -> Result<usize, String> {
        use Opcode::*;
        let mut stack = Vec::new();
        let mut locals = Vec::new();
        let mut branches: Vec<Branch> = Vec::new();
        let mut callbacks = Vec::new();
        let shape = || "visit writes need a structured expression stack".to_string();
        let pop = |stack: &mut Vec<usize>| stack.pop().ok_or_else(shape);
        for instruction in instructions(plan.code(code)) {
            let op = instruction
                .map_err(|error| format!("visit writes need valid plan code: {error:?}"))?;
            loop {
                if branches.last().is_some_and(|branch| {
                    branch.end == op.pc && branch.callbacks == callbacks.len()
                }) {
                    let branch = branches.pop().unwrap();
                    if let std::option::Option::Some(yes) = branch.yes {
                        let no = pop(&mut stack)?;
                        let result = if branch.short_circuit {
                            self.clean
                        } else {
                            self.value([yes, no])
                        };
                        stack.push(result);
                    }
                } else if callbacks.last().is_some_and(|&(end, _, _)| end == op.pc) {
                    let (_, list, kind) = callbacks.pop().unwrap();
                    let body = pop(&mut stack)?;
                    locals.truncate(locals.len().checked_sub(2).ok_or_else(shape)?);
                    stack.push(if kind == Filter { list } else { body });
                } else {
                    break;
                }
            }
            let id = op.args[0] as usize;
            let (arity, produces) = plan.stack_effect(&op).ok_or_else(shape)?;
            let start = stack.len().checked_sub(arity).ok_or_else(shape)?;
            let args = &stack[start..];
            let mut value = self.clean;
            match op.op {
                LoadSlot => value = id,
                LoadDerive => value = self.derives + id,
                LoadParam => value = params + id,
                LoadItem | LoadBound => {
                    value = match action {
                        std::option::Option::Some(action) => self.capture(action, id),
                        _ => self.frame_at(frame, id),
                    };
                }
                LoadLocal => value = *locals.get(id).ok_or_else(shape)?,
                BindLocal => locals.push(args[0]),
                DropLocal => {
                    pop(&mut locals)?;
                }
                CallActionProp => {
                    if arity != plan.actions[id].params.len as usize {
                        return Err(shape());
                    }
                    for (i, &arg) in args.iter().enumerate() {
                        self.edge(arg, self.actions[id].params + i);
                    }
                }
                Command => {
                    let name = StrId(id as u32);
                    if let std::option::Option::Some(action) = action {
                        let sink = Sink::Command {
                            action,
                            pc: op.pc,
                            name,
                        };
                        match plan.str(name) {
                            "openURL" => self.sink(sink, [*args.first().ok_or_else(shape)?]),
                            "share" => self.sink(sink, [*args.get(2).ok_or_else(shape)?]),
                            _ => {}
                        }
                    }
                }
                StoreSlot => {
                    if let std::option::Option::Some(action) = action.filter(|_| {
                        plan.router == std::option::Option::Some(exact_plan::SlotsId(id as u32))
                    }) {
                        self.sink(Sink::Route { action, pc: op.pc }, [args[0]]);
                    } else {
                        self.edge(args[0], id);
                    }
                }
                Send => {
                    let source = StrId(op.args[1] as u32);
                    if let (std::option::Option::Some(action), std::option::Option::Some(indices)) =
                        (action, self.url_args.get(&source))
                    {
                        let values = indices
                            .iter()
                            .map(|i| args.get(*i).copied().ok_or_else(shape))
                            .collect::<Result<Vec<_>, _>>()?;
                        self.sink(
                            Sink::Mutation {
                                action,
                                mutation: id,
                                source,
                            },
                            values,
                        );
                    }
                }
                JumpIfFalse | JumpIfNone => {
                    let tested = pop(&mut stack)?;
                    let otherwise = (op.op == JumpIfNone).then_some(tested);
                    branches.push(Branch {
                        end: usize::MAX,
                        base: stack.len(),
                        callbacks: callbacks.len(),
                        locals: locals.len(),
                        last_local: locals.last().copied(),
                        otherwise,
                        yes: std::option::Option::None,
                        short_circuit: false,
                    });
                    stack.extend(otherwise);
                    continue;
                }
                Jump => {
                    let branch = branches.last_mut().ok_or_else(shape)?;
                    branch.end = id;
                    match stack.len().checked_sub(branch.base) {
                        std::option::Option::Some(0) => {}
                        std::option::Option::Some(1) => {
                            branch.yes = std::option::Option::Some(pop(&mut stack)?)
                        }
                        _ => return Err(shape()),
                    }
                    stack.extend(branch.otherwise);
                    // Short circuit drops its saved left operand in each arm.
                    match branch.locals.checked_sub(locals.len()) {
                        std::option::Option::Some(0) => {}
                        std::option::Option::Some(1) => {
                            locals.extend(branch.last_local);
                            branch.short_circuit = true;
                        }
                        _ => return Err(shape()),
                    }
                    continue;
                }
                Map | Filter => {
                    let list = pop(&mut stack)?;
                    callbacks.push((id, list, op.op));
                    locals.extend([list, self.clean]);
                    continue;
                }
                Not | Eq | Ne | Lt | Le | Gt | Ge => {}
                Call if !address_check::carries(Stdlib::from_wire(id as u8).ok_or_else(shape)?) => {
                }
                _ if produces && arity > 0 => value = self.value(args.iter().copied()),
                _ => {}
            }
            stack.truncate(start);
            if produces {
                stack.push(value);
            }
        }
        if !callbacks.is_empty() || !branches.is_empty() || stack.len() > 1 {
            return Err(shape());
        }
        Ok(stack.pop().unwrap_or(self.clean))
    }
}

#[cfg(test)]
#[path = "visit_writes_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "../tests/routes/sensitive_fields.rs"]
mod sensitive_fields;
