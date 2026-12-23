//! An inspector reads the displayed frame and reports attachment in input order.
use super::*;
use exact_apple_session::ColumnRectC;

pub(super) fn project(engine: &CoreEngine) -> ColumnRectC {
    engine
        .inspector_column()
        .map(|r| ColumnRectC {
            column: u32::from(r.column),
            x_px: r.x_px,
            width_px: r.width_px,
            visible: r.visible,
        })
        .unwrap_or_default()
}

worker_ffi! {
    /// # Safety
    /// The main thread owns the live session.
    unsafe fn exact_worker_inspector_column(&session) -> ColumnRectC {
        session.frame_value(|frame| frame.column)
    }

    /// # Safety
    /// The caller owns the live AppKit worker session.
    unsafe fn exact_worker_attach_inspector(
        &mut session,
        visit: u64,
        owner: ContentOwnerId,
        attached: bool,
    ) -> i32 {
        session.post_window("inspector", (-1, -2), |worker| {
            worker.attach_inspector(visit, owner, attached)
        })
    }

    /// # Safety
    /// The session is exclusive. All three measurements are readable for this call.
    unsafe fn exact_worker_update_column(
        &mut session,
        owner: ContentOwnerId,
        report: *const OwnerSample,
        geometry: *const SheetGeometry,
        frames: *const WindowFrames,
    ) -> i32 {
        let_or_return!(Some(&report) = report.as_ref() => -1);
        let_or_return!(Some(&geometry) = geometry.as_ref() => -1);
        let_or_return!(Some(&frames) = frames.as_ref() => -1);
        session.post_window("column update", (-1, -2), |worker| {
            worker.update_column(owner, report, geometry, frames)
        })
    }

    /// # Safety
    /// The main thread owns the live session.
    unsafe fn exact_worker_owners_released(&session) -> bool {
        let meta = session.meta.0.lock().unwrap();
        let app = &meta.appkit;
        app.clears_sent == app.visible.as_ref().map_or(0, |f| f.clears)
    }
}
