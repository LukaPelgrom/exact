use crate::{diagnostic::unsupported, plan::Plan};
use exact_kernel_style::PropId;
use exact_plan::{EventKind, HandlersRow, Opcode, RoutePresentation, Stdlib};

pub(crate) fn admit(plan: &Plan, standalone: bool) -> Result<(), Box<exact_diag::Diagnostic>> {
    if !plan.facts.route_options.slide {
        return Ok(());
    }
    if !standalone
        || !plan.facts.route_options.client_shell
        || super::multiple_roots(plan)
        || super::split::selected(plan)
        || super::split::has_route_modal(plan)
        || plan
            .routes
            .iter()
            .any(|r| r.tab || r.presentation != RoutePresentation::Push)
    {
        return Err(unsupported(
            "web_routes.transition needs one web client stack",
            "Set web_routes.client_shell to true and use one standalone stack without tabs, splits or modals, or remove web_routes.transition",
        ));
    }
    if !plan.view_nodes().any(|(_, node)| {
        crate::plan::first_prop(plan, &node, PropId::Href).is_none()
            && node
                .handlers
                .iter()
                .any(|id| press(plan, &plan.handler(id)))
    }) {
        return Err(unsupported(
            "web_routes.transition needs a navigation press",
            "In App, bind a button directly to an action that only calls push or back on the live router and assigns it the result, or remove web_routes.transition",
        ));
    }
    Ok(())
}

// The browser captures before starting this turn. Keep commands, event
// arguments and unrelated writes on the synchronous event path.
pub(crate) fn press(plan: &Plan, handler: &HandlersRow) -> bool {
    if !plan.facts.route_options.slide || handler.event != EventKind::Press {
        return false;
    }
    let Some(router) = plan.router else {
        return false;
    };
    let action = plan.action(handler.action);
    if action.params.len != handler.args.len {
        return false;
    }
    let code = exact_plan::bytecode::instructions(plan.code(action.body))
        .flatten()
        .collect::<Vec<_>>();
    let [args @ .., call, store, end] = code.as_slice() else {
        return false;
    };
    end.op == Opcode::Return
        && store.op == Opcode::StoreSlot
        && store.args[0] == u64::from(router.0)
        && call.op == Opcode::Call
        && matches!(
            Stdlib::from_wire(call.args[0] as u8),
            Some(Stdlib::Push | Stdlib::Back)
        )
        && !args.iter().any(|i| super::moves::statement(i.op))
        && super::moves::stores_live(plan, &code, u64::from(router.0), true).is_some()
}

pub(crate) fn handler(plan: &Plan, h: &HandlersRow, mode: &str, body: &str, link: bool) -> String {
    let turn = format!("turn(({mode})=>{{{body}}})");
    if !link && press(plan, h) {
        format!("routeSlide(()=>{turn})")
    } else {
        turn
    }
}
