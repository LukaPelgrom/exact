//! Hello on the core linking `driver_block_with_inline` (adds `exact-text` + `exact-text-tables`).
mod frame;

frame::first_frame!("hello", exact_core_layout::driver_block_with_inline);
