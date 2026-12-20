use super::*;

#[test]
fn first_pixel_releases_the_launch_reply_even_on_refusal() {
    let mut host = AppleDeliveryHost {
        session: None,
        reply: vec![0; 4096],
        error: String::new(),
    };
    // SAFETY: The host is exclusively borrowed and its reply has no readers.
    assert!(!unsafe { exact_delivery_mark_first_pixel(std::ptr::from_mut(&mut host).cast(), 0) });
    assert_eq!(host.reply.capacity(), 0);
}

#[test]
fn suspend_and_abandon_release_the_launch_reply() {
    for release in [exact_delivery_suspend, exact_delivery_abandon] {
        let mut host = AppleDeliveryHost {
            session: None,
            reply: vec![1; 8192],
            error: String::new(),
        };
        // SAFETY: The host is exclusively borrowed and its reply has no readers.
        assert!(!unsafe { release(std::ptr::from_mut(&mut host).cast()) });
        assert_eq!(host.reply.capacity(), 0);
    }
}

#[test]
fn failed_handle_preserves_existing_error_without_mutation() {
    let mut host = AppleDeliveryHost {
        session: None,
        reply: Vec::new(),
        error: "existing open failure".to_string(),
    };
    let original = host.error.as_ptr();
    let raw = std::ptr::from_mut(&mut host).cast();
    let name = b"app.plan";
    for operation in 0..4 {
        let mut ptr = std::ptr::dangling();
        let mut len = 1;
        // SAFETY: The host is exclusive, the input is live and the outputs are writable.
        let ok = unsafe {
            match operation {
                0 => exact_delivery_status(raw, &mut ptr, &mut len),
                1 => exact_delivery_open_asset(raw, name.as_ptr(), name.len(), &mut ptr, &mut len),
                2 => exact_delivery_report_unhealthy(
                    raw,
                    name.as_ptr(),
                    name.len(),
                    0,
                    &mut ptr,
                    &mut len,
                ),
                _ => exact_delivery_stage_metadata(
                    raw,
                    name.as_ptr(),
                    name.len(),
                    0,
                    &mut ptr,
                    &mut len,
                ),
            }
        };
        assert!(!ok);
        assert!(ptr.is_null());
        assert_eq!(len, 0);
        assert_eq!(host.error.as_ptr(), original);
        assert_eq!(host.error, "existing open failure");
    }
    let manifest_hex = [b'0'; 64];
    // SAFETY: `raw` is live and exclusive, `manifest_hex` is valid 64-byte hex for the call.
    assert!(!unsafe { exact_delivery_activate(raw, 0, manifest_hex.as_ptr(), manifest_hex.len()) });
    // SAFETY: The handle is exclusive and an empty bundle needs no readable bytes.
    assert!(!unsafe { exact_delivery_apply_update(raw, std::ptr::null(), 0, 0) });
    assert_eq!(host.error, "existing open failure");
    // SAFETY: Both digests borrow the same readable bytes. The path is empty.
    assert!(!unsafe {
        exact_delivery_stage_blob_file(
            raw,
            0,
            manifest_hex.as_ptr(),
            manifest_hex.len(),
            manifest_hex.as_ptr(),
            manifest_hex.len(),
            std::ptr::null(),
            0,
        )
    });
    let mut err_len = 0usize;
    // SAFETY: `raw` is live and exclusive, `err_len` is writable.
    let err_ptr = unsafe { exact_delivery_error(raw, &mut err_len) };
    assert_eq!(err_ptr, original);
    assert_eq!(err_len, host.error.len());
    assert_eq!(host.error, "existing open failure");
}
