//! Hello on the core linking `driver_flex_without_inline` (block + flex, no inline).
mod frame;

frame::first_frame!("hello", exact_core_layout::driver_flex_without_inline);
