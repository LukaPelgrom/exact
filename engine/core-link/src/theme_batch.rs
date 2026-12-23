//! A dynamic parse pass borrows one immutable plan. Keep its table for the
//! pass, but bind it only during the row setter, just as for a single parse.
use exact_kernel_style::style::theme;
use exact_plan::Plan;
use std::cell::RefCell;

struct Batch {
    plan: *const Plan,
    table: Option<theme::Table>,
}

thread_local! {
    static ACTIVE: RefCell<Option<Batch>> = const { RefCell::new(None) };
}

pub(crate) struct Guard(Option<Batch>);

impl Drop for Guard {
    fn drop(&mut self) {
        ACTIVE.replace(self.0.take());
    }
}

pub(crate) fn enter(plan: &Plan) -> Option<Guard> {
    // Admission can call back into another plan. The pointer is only compared
    // while this borrow is live, and is never dereferenced.
    (!ACTIVE.with_borrow(|active| active.as_ref().is_some_and(|b| std::ptr::eq(b.plan, plan))))
        .then(|| Guard(ACTIVE.replace(Some(Batch { plan, table: None }))))
}

pub(crate) fn run(plan: &Plan, parse: &mut dyn FnMut()) {
    let _guard = enter(plan);
    parse();
}

pub(crate) fn bind(plan: &Plan) -> theme::ThemeScope {
    ACTIVE.with_borrow_mut(|active| {
        let build = || super::plan_theme_table(plan);
        if let Some(batch) = active.as_mut().filter(|b| std::ptr::eq(b.plan, plan)) {
            theme::bind(batch.table.get_or_insert_with(build))
        } else {
            theme::bind(&build())
        }
    })
}
