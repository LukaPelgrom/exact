//! Hello on the core linking `driver_flex_buttons_without_inline` (block + flex + ButtonFrame).
mod frame;

frame::first_frame!(
    "hello",
    exact_core_layout::driver_flex_buttons_without_inline
);
