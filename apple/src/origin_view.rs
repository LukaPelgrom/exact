// Both origin products expose these operations through their own view handles.
// Each entry names the plain origin symbol first and the account symbol second.
// The view supplies access to its engine and decides when to post input.
impl View {
    fn remember<T>(&mut self, result: Result<T, impl Into<String>>) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(error) => {
                self.error = error.into();
                None
            }
        }
    }

    fn verdict(
        &mut self,
        remedy: &str,
        f: impl FnOnce(&mut ViewEngine) -> Verdict,
        accepted: &[Verdict],
    ) -> bool {
        self.call(|engine| {
            let verdict = f(engine);
            accepted
                .contains(&verdict)
                .then_some(())
                .ok_or_else(|| format!("{verdict:?}; {remedy}"))
        })
        .is_some()
    }

    fn run_engine(&mut self) -> bool {
        let accepted = [Verdict::Accepted, Verdict::Idle, Verdict::Dropped];
        let ran = self.verdict("inspect the engine record", Engine::run, &accepted);
        self.prune();
        ran
    }
}

fn read<'a>(bytes: *const u8, len: usize) -> Result<&'a str, String> {
    let bytes = match len {
        0 => &[],
        // SAFETY: the applier lends this buffer for the duration of the entry.
        _ => unsafe { slice::from_raw_parts(bytes, len) },
    };
    std::str::from_utf8(bytes).map_err(|e| format!("{e}; supply UTF-8"))
}

fn location<'a>(url: *const u8, len: usize) -> Result<std::borrow::Cow<'a, str>, String> {
    let url = read(url, len)?;
    Ok(exact_apple_session::strip_app_scheme(url))
}

entry!(exact_origin_view_resize | exact_account_view_resize(s, width: f32, height: f32, font: f32) -> bool {
    s.verdict(
        "supply positive finite viewport and body font",
        |engine| engine.resize(Viewport { width, height, font }),
        &[Verdict::Accepted],
    )
});

entry!(exact_origin_view_take | exact_account_view_take(s) -> *mut c_void {
    s.call(Engine::take_revision)
        .flatten()
        .map_or(ptr::null_mut(), |revision| Box::into_raw(Box::new(revision)).cast())
});

entry!(exact_origin_view_delivery_checked | exact_account_view_delivery_checked(s, status: u8, seq: u64, staged: bool) -> bool {
    s.verdict("check the delivery state", |engine| engine.delivery_checked(status, seq, staged), &[Verdict::Accepted])
});

entry!(exact_origin_view_error | exact_account_view_error(s, len: *mut usize) -> *const u8 {
    s.output = std::mem::take(&mut s.error);
    *len = s.output.len();
    s.output.as_ptr()
});

entry!(exact_origin_view_press | exact_account_view_press(s, target: *const Target) -> bool {
    let target = *target;
    s.input(target, Event::Press { node: target.node })
});

entry!(exact_origin_view_text | exact_account_view_text(s, target: *const Target, bytes: *const u8, len: usize) -> bool {
    let target = *target;
    let decoded = read(bytes, len);
    let Some(text) = s.remember(decoded) else {
        return false;
    };
    s.input(target, Event::Text { node: target.node, text: text.into() })
});

#[cfg(exact_native)]
entry!(exact_origin_view_native | exact_account_view_native(
    s,
    target: *const Target,
    kind: u32,
    request: u64,
    bytes: *const u8,
    len: usize
) -> bool {
    let target = *target;
    let Some(kind) = exact_scene::NativeEvent::of(kind) else {
        s.error = format!("unknown native event kind {kind}");
        return false;
    };
    let decoded = read(bytes, len);
    let Some(text) = s.remember(decoded) else {
        return false;
    };
    let value = text.to_owned();
    s.input(
        target,
        Event::Native {
            target,
            kind,
            request,
            value,
        },
    )
});

#[cfg(exact_native)]
entry!(exact_origin_view_acknowledge_dialogs | exact_account_view_acknowledge_dialogs(
    s,
    ack: *const Acknowledgement,
    context: *mut c_void,
    receive: exact_apple_session::captured_session::DialogReceiver
) -> bool {
    s.call(|engine| {
        let commands = engine.acknowledge_dialogs(*ack)
            .map_err(|v| format!("dialog acknowledgement {v:?}; acknowledge the applied revision"))?;
        exact_apple_session::captured_session::deliver_dialog_commands(commands, context, receive)
    }).is_some()
});

// As on the account path, this core neither distinguishes interactive reports
// nor rebinds a row in place. Keep both callbacks on the origin session.
// The door's engine reads its scroll reports at rest, so whether a scroll is a person's own
// changes nothing it does.
entry!(exact_origin_view_scroll_interactive | exact_account_view_scroll_interactive(v, active: bool) -> () {
    let _ = (v, active);
});

// The door's engine never rebinds a row to another key, so no image or scroll view of a
// row is ever renewed for the host to reset.
entry!(exact_origin_view_take_renewed | exact_account_view_take_renewed(v, context: *mut c_void, emit: extern "C" fn(*mut c_void, u32)) -> () {
    let _ = (v, context, emit);
});
