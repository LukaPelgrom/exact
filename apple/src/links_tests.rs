use super::*;

#[test]
fn the_c_constructor_opens_root_by_default() {
    let create: unsafe extern "C" fn() -> *mut c_void = exact_links_create;
    let links = unsafe { FixedRegistry::take(create()) };
    assert!(links.open_at_creation);
}

#[cfg(not(target_os = "android"))]
#[test]
fn border_grid_belongs_only_to_its_selected_session() {
    unsafe {
        let selected = exact_links_create_deferred();
        let plain = exact_links_create();
        exact_links_border_grid(selected, 3.);
        let links = FixedRegistry::take(selected);
        assert!(!links.open_at_creation);
        assert!(links.border_grid.is_some());
        assert!(FixedRegistry::take(plain).border_grid.is_none());
    }
}

#[test]
fn list_and_request_rows_record_selection_flags() {
    let raw = FixedRegistry::core().into_raw();
    unsafe {
        lists::select(raw);
        list_seek::select(raw);
        requests::select(raw);
        let registry = FixedRegistry::take(raw);
        assert!(registry.lists);
        assert!(registry.list_seek);
        assert!(registry.requests);
    }
}
