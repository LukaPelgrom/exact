//! Hello on the core linking `driver_all_without_inline` (block + flex + grid + ButtonFrame).
mod frame;

frame::first_frame!("hello", exact_core_layout::driver_all_without_inline);
