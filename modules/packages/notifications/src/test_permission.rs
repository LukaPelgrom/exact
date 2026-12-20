//! A hostless test answers the prompt for the operation it imported.
use exact_plan::Plan;

/// Only the declared local operation uses this permission. An app-owned
/// operation with the same spelling must still provide its own reply.
pub struct Permission {
    pub source: String,
    pub name: &'static str,
    pub denial: &'static str,
}

pub fn permission(plan: &Plan) -> Option<Permission> {
    let row = plan.modules.iter().find(|row| {
        super::provider_interface(plan.str(row.package)) == "@exact/notifications"
            && plan.str(row.declared) == "scheduleLocal"
    })?;
    Some(Permission {
        source: plan.str(plan.source(row.source).name).to_owned(),
        name: "permission.notifications",
        denial: "PermissionDenied",
    })
}
