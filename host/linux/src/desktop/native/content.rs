//! Accessible names and authoritative edits of live widget content.
use super::*;
use gtk4::ffi::{self, GTK_ACCESSIBLE_STATE_BUSY, GTK_ACCESSIBLE_STATE_HIDDEN};

pub(super) fn set_flags(w: &gtk4::Accessible, hidden: bool, busy: bool) {
    let mut keys = [GTK_ACCESSIBLE_STATE_HIDDEN, GTK_ACCESSIBLE_STATE_BUSY];
    let values = [hidden.to_value(), busy.to_value()];
    let flags = values.as_ptr().cast();
    // SAFETY: Value wraps GValue transparently. Both arrays live for this
    // synchronous call, with a matching boolean for each state in order.
    unsafe { ffi::gtk_accessible_update_state_value(w.as_ptr(), 2, keys.as_mut_ptr(), flags) }
}

pub(super) fn label_value(name: &str) -> glib::Value {
    match name {
        "" => glib::Value::from_static_str(glib::gstr!("")),
        text => text.to_value(),
    }
}

pub(super) fn set_name(w: &gtk4::Accessible, name: &str) {
    let mut label = ffi::GTK_ACCESSIBLE_PROPERTY_LABEL;
    let value = label_value(name);
    // SAFETY: The widget, label key and its string GValue stay live for
    // this synchronous GTK call. A single property needs no vectors.
    unsafe { ffi::gtk_accessible_update_property_value(w.as_ptr(), 1, &mut label, value.as_ptr()) }
}

// Clearing a selection releases PRIMARY on X11. A delayed loss of
// ownership can then erase the restored selection. Move both ends to
// the replacement before removing the original text.
pub(super) fn replace_entry(field: &Entry, source: &str) {
    let Some(text) = field.delegate().filter(|text| text.is_focus()) else {
        field.set_text(source);
        return;
    };
    let cursor = text.position();
    let anchor = text.selection_bound();
    if anchor != cursor {
        let buffer = field.buffer();
        let old = buffer.length();
        let undo = text.enables_undo();
        text.set_enable_undo(false);
        // The two strings may exceed GTK's entry buffer limit together.
        let inserted = buffer.insert_text(old, source);
        if usize::from(inserted) == source.chars().count() {
            let shift = |i: i32| i32::from(old) + i.min(i32::from(inserted));
            field.select_region(shift(anchor), shift(cursor));
            buffer.delete_text(0, Some(old));
            text.set_enable_undo(undo);
            return;
        }
        text.set_enable_undo(undo);
    }
    field.set_text(source);
    let end = i32::from(field.text_length());
    field.select_region(anchor.min(end), cursor.min(end));
}

pub(in crate::desktop) fn replace_text(field: &TextView, source: &str) {
    let buffer = field.buffer();
    if !field.is_focus() || !field.is_editable() {
        buffer.set_text(source);
        return;
    }
    let cursor = buffer.cursor_position();
    let anchor = buffer.iter_at_mark(&buffer.selection_bound()).offset();
    if cursor == anchor {
        buffer.set_text(source);
        buffer.place_cursor(&buffer.iter_at_offset(cursor.min(buffer.char_count())));
        return;
    }
    let old = buffer.char_count();
    buffer.begin_irreversible_action();
    buffer.insert(&mut buffer.end_iter(), source);
    let length = buffer.char_count() - old;
    let shift = |i: i32| buffer.iter_at_offset(old + i.min(length));
    buffer.select_range(&shift(cursor), &shift(anchor));
    buffer.delete(&mut buffer.start_iter(), &mut buffer.iter_at_offset(old));
    buffer.end_irreversible_action();
}

const PAINTED: &str = "exact-last-paint";

pub(in crate::desktop) fn mark_paint(clock: &gdk::FrameClock, content: bool) {
    // SAFETY: `PAINTED` holds an `i64` written and read only on this GTK thread.
    unsafe {
        if content || clock.data::<i64>(PAINTED).is_some() {
            clock.set_data(PAINTED, glib::monotonic_time());
        }
    }
}

// An input arriving just after paint can miss the next refresh.
// Advance only the pending clock source. GTK still runs layout and paint.
pub(in crate::desktop) fn draw_input(widget: &Widget) {
    use glib::translate::{from_glib_none, ToGlibPtr};
    let context = glib::MainContext::default();
    let Some(clock) = widget.frame_clock().filter(|_| {
        context.is_owner()
            && widget.is_mapped()
            && !widget
                .root()
                .and_then(|r| r.surface())
                .and_downcast::<gdk::Toplevel>()
                .is_some_and(|t| t.state().contains(gdk::ToplevelState::MINIMIZED))
    }) else {
        return;
    };
    // SAFETY: GTK owns the clock and its sources on this thread. Keep the
    // clock live and take a source reference before returning to the loop.
    let source: Option<glib::Source> = unsafe {
        from_glib_none(glib::ffi::g_main_context_find_source_by_user_data(
            context.to_glib_none().0,
            clock.as_ptr().cast(),
        ))
    };
    if let Some(source) = source {
        let now = glib::monotonic_time();
        // SAFETY: `PAINTED` holds an `i64` written only on this GTK thread.
        let last = unsafe { clock.data::<i64>(PAINTED).map_or(0, |p| *p.as_ref()) };
        advance_frame(&source, now, clock.refresh_info(now).0, last);
    }
}

pub(super) fn advance_frame(source: &glib::Source, now: i64, interval: i64, last_paint: i64) {
    let remaining = source.ready_time().saturating_sub(now);
    // After an idle paint GTK can add a 60 Hz period on a faster display.
    let limit = interval.saturating_add(interval.max(16_667));
    if interval <= 0 || !(1..=limit).contains(&remaining) {
        return;
    }
    // Source names are implementation details. Leave unknown schedulers alone.
    let expected = match source.name().as_deref() {
        Some("[gtk] gdk_frame_clock_flush_idle") => glib::ffi::G_PRIORITY_DEFAULT + 1,
        Some("[gtk] gdk_frame_clock_paint_idle") => gdk::PRIORITY_REDRAW as i32,
        _ => return,
    };
    if source.priority() == expected {
        let ready = match (last_paint > 0).then(|| last_paint.saturating_add(interval)) {
            Some(due) if due >= source.ready_time() => return,
            Some(due) if due > now => due,
            _ => 0,
        };
        use glib::translate::ToGlibPtr;
        // SAFETY: the reference keeps the source alive. Setting ready_time
        // keeps normal dispatch without calling GTK reentrantly.
        unsafe { glib::ffi::g_source_set_ready_time(source.to_glib_none().0, ready) };
    }
}

// The engine has measured this text and its size request holds the result. Asked for its
// own size, a label would shape the text at several widths.
pub(super) fn keep_measured(label: &Label) {
    label.set_layout_manager(Some(glib::Object::new::<Measured>()));
}

glib::wrapper! {
    struct Measured(ObjectSubclass<MeasuredLayout>) @extends gtk4::LayoutManager;
}

#[derive(Default)]
struct MeasuredLayout;

#[glib::object_subclass]
impl ObjectSubclass for MeasuredLayout {
    const NAME: &'static str = "ExactDesktopMeasured";
    type Type = Measured;
    type ParentType = gtk4::LayoutManager;
}

impl ObjectImpl for MeasuredLayout {}
impl LayoutManagerImpl for MeasuredLayout {
    fn request_mode(&self, _: &Widget) -> gtk4::SizeRequestMode {
        gtk4::SizeRequestMode::ConstantSize
    }

    fn measure(&self, _: &Widget, _: gtk4::Orientation, _: i32) -> (i32, i32, i32, i32) {
        (0, 0, -1, -1)
    }

    // The label wraps its lines at the new width here.
    fn allocate(&self, label: &Widget, width: i32, height: i32, baseline: i32) {
        if let Some(allocate) = label.class().as_ref().size_allocate {
            // SAFETY: GTK calls this with the live widget whose own class supplies the function.
            unsafe { allocate(label.as_ptr(), width, height, baseline) }
        }
        // GTK centres a single line even in a box too short for it.
        let label = label.downcast_ref::<Label>().unwrap();
        let short = label.layout().pixel_size().1 > height;
        label.set_yalign(if short { 0. } else { 0.5 });
    }
}
