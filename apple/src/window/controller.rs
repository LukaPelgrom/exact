#[macro_export]
macro_rules! controller_entry {
    (@forward $prefix:literal, $export:meta, $symbol:literal, $name:ident($($arg:ident: $ty:ty),*) => $($value:expr),+) => {
        /// # Safety
        /// The session is live and exclusive. Non-null inputs are readable during this call.
        #[cfg_attr($export, export_name = concat!($prefix, $symbol))]
        pub unsafe extern "C" fn $name(
            raw: *mut c_void,
            owner: $crate::ContentOwnerId,
            sample: *const $crate::OwnerSample,
            margins: $crate::ControllerMargins,
            keyboard: *const f32,
            $($arg: $ty,)*
        ) -> i32 {
            exact_session_update_controller_native(
                raw, owner, sample, margins, keyboard, $($value,)+ ::core::ptr::null(),
            )
        }
    };
    ($prefix:literal, $session:ty, $export:meta) => {
        $crate::window_entries!(@reports $prefix, $session, $export;
            exact_session_update_owner(owner: $crate::ContentOwnerId, sample: *const $crate::OwnerSample)
                => "update_owner", -1, Some(owner) => update_owner(owner, sample.as_ref().copied());
            exact_session_update_owner_with_keyboard(
                owner: $crate::ContentOwnerId, sample: *const $crate::OwnerSample, keyboard: f32
            ) => "update_owner_with_keyboard", -1,
                Some(owner) => update_owner_with_keyboard(owner, sample.as_ref().copied(), keyboard);
        );
        $crate::controller_entry!(@forward $prefix, $export, "update_controller",
            exact_session_update_controller() => ::core::ptr::null(), ::core::ptr::null(), 0
        );
        $crate::controller_entry!(@forward $prefix, $export, "update_controller_regions",
            exact_session_update_controller_regions(regions: *const $crate::LayoutRegions)
                => regions, ::core::ptr::null(), 0
        );
        $crate::controller_entry!(@forward $prefix, $export, "update_controller_chain",
            exact_session_update_controller_chain(
                regions: *const $crate::LayoutRegions, chain: *const $crate::NativeBand, count: usize
            ) => regions, chain, count
        );

        /// # Safety
        /// The session is exclusive. Non-null samples and all count rows are readable for this call.
        #[cfg_attr($export, export_name = concat!($prefix, "update_controller_native"))]
        pub unsafe extern "C" fn exact_session_update_controller_native(
            raw: *mut c_void,
            owner: $crate::ContentOwnerId,
            sample: *const $crate::OwnerSample,
            margins: $crate::ControllerMargins,
            keyboard: *const f32,
            regions: *const $crate::LayoutRegions,
            chain: *const $crate::NativeBand,
            count: usize,
            reserved: *const $crate::ReservedRegions,
        ) -> i32 {
            #[cfg(not(exact_apple_canvas))]
            {
                let s = &mut *raw.cast::<$session>();
                let Some(&report) = sample.as_ref() else {
                    return -1;
                };
                let Some(entries) = $crate::native_report(chain, count, reserved) else {
                    return -1;
                };
                s.report_layout(Some(owner), |engine| {
                    engine.update_controller_native(
                        owner,
                        report,
                        keyboard.as_ref().copied(),
                        margins,
                        regions.as_ref().copied().unwrap_or_default(),
                        entries,
                    )
                })
            }
            #[cfg(exact_apple_canvas)]
            {
                let _ = (
                    raw, owner, sample, margins, keyboard, regions, chain, count, reserved,
                );
                -1
            }
        }
    };
}
