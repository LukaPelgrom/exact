use exact_plan::EventKind;

/// FrameNavigation for a blocked link in a document loaded with no base URL (LLP 1253.002).
#[cfg(exact_reader_links)]
pub(super) fn reader_link(request: u64, destination: &str) -> exact_plan::Value {
    use exact_plan::Value;
    Value::record(vec![
        Value::str("about:blank"),
        Value::str(destination),
        Value::Number(request as f64),
        Value::str("push"),
        Value::str(""),
        Value::list(vec![]),
        Value::Bool(false),
        Value::Bool(false),
        Value::Bool(false),
        Value::Bool(false),
        Value::str(""),
        Value::str(""),
        Value::str(""),
        Value::Bool(false),
    ])
}

/// Intrinsic measurements update layout without invoking a handler.
pub(crate) fn native_kind(kind: exact_scene::NativeEvent) -> Option<EventKind> {
    use exact_scene::NativeEvent;
    Some(match kind {
        NativeEvent::Activate => EventKind::Press,
        NativeEvent::Close => EventKind::Close,
        NativeEvent::Toggle => EventKind::Toggle,
        NativeEvent::RequestClose | NativeEvent::FileCancel => EventKind::Cancel,
        NativeEvent::Navigate => EventKind::Navigate,
        NativeEvent::Key => EventKind::Key,
        NativeEvent::HoverEnter | NativeEvent::HoverLeave => EventKind::Hover,
        NativeEvent::PointerDown => EventKind::Pointerdown,
        NativeEvent::PointerMove => EventKind::Pointermove,
        NativeEvent::PointerUp => EventKind::Pointerup,
        NativeEvent::Wheel => EventKind::Wheel,
        NativeEvent::HistorySwipe => EventKind::Historyswipe,
        NativeEvent::SwipeRight => EventKind::Swiperight,
        NativeEvent::SwipeLeft => EventKind::Swipeleft,
        NativeEvent::DetentRelease => EventKind::Detentrelease,
        NativeEvent::HeightRelease => EventKind::Heightrelease,
        NativeEvent::TransformRelease => EventKind::Transformrelease,
        NativeEvent::TransformGeometry => EventKind::Transformgeometry,
        NativeEvent::DoubleTap => EventKind::Dblclick,
        NativeEvent::LongPress => EventKind::Longpress,
        NativeEvent::Pan => EventKind::Pan,
        NativeEvent::PanCancel => EventKind::Pancancel,
        NativeEvent::PanRelease => EventKind::Panrelease,
        NativeEvent::ReorderDrop => EventKind::Reorderdrop,
        NativeEvent::Focus => EventKind::Focus,
        NativeEvent::Blur => EventKind::Blur,
        NativeEvent::Contextmenu => EventKind::Contextmenu,
        NativeEvent::DragStart => EventKind::Dragstart,
        NativeEvent::DragEnd => EventKind::Dragend,
        NativeEvent::LocalDrop | NativeEvent::LocalDropPreviewed => EventKind::Drop,
        NativeEvent::LocalEnter => EventKind::Dragenter,
        NativeEvent::LocalOver => EventKind::Dragover,
        NativeEvent::LocalLeave => EventKind::Dragleave,
        NativeEvent::SelectionChange => EventKind::Selectionchange,
        NativeEvent::ControlInput | NativeEvent::RangeReplacement | NativeEvent::MarkedInput => {
            EventKind::Input
        }
        NativeEvent::ControlChange => EventKind::Change,
        NativeEvent::Load => EventKind::Load,
        NativeEvent::ImageError => EventKind::Error,
        NativeEvent::Message => EventKind::Message,
        NativeEvent::IntrinsicSize => return None,
        NativeEvent::Submit => EventKind::Submit,
        NativeEvent::Paste => EventKind::Paste,
        NativeEvent::Refresh => EventKind::Refresh,
        NativeEvent::CompositionEnd => EventKind::Compositionend,
        NativeEvent::ScrollDragStart => EventKind::Scrolldragstart,
        #[cfg(exact_geometry_observers)]
        NativeEvent::Resize => EventKind::Resize,
        #[cfg(exact_geometry_observers)]
        NativeEvent::Intersect => EventKind::Intersect,
    })
}
