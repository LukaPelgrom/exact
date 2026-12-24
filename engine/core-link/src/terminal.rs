//! The links of a terminal session, dynamic or generated for one product (LLP 1211).

use super::{dynamic, emit_for, grid, parse_in, DYNAMIC_STYLES};
use exact_core_plan::{Links, StyleColumn, StyleUnit};
use exact_plan::Plan;
use std::fmt::Write;

const TERMINAL_STYLES: StyleUnit = StyleUnit {
    grid: Some(grid::TERMINAL_LINK),
    typography: Some(exact_core_layout::terminal::with_typography),
    parse: parse_in::<5>,
    line_height: Some(exact_core_plan::LineHeights::with_theme(parse_in::<5>)),
    ..DYNAMIC_STYLES
};

const TERMINAL_DATA: exact_core_plan::SourceLinks = exact_core_plan::DYNAMIC_SOURCES
    .with_viewport()
    .with_terminal_surface();

/// Dynamic links for a terminal session (LLP 1211 D2, D6): selects `StyleColumn::Terminal`,
/// the cell-quantized `driver_terminal` layout driver, and synchronous `exactSurface("terminal")`
/// projection. Kept separate from [`dynamic`] so mobile and web hosts link zero bytes of
/// terminal code (P9).
pub const fn terminal() -> Links {
    Links {
        layout: Some(exact_core_layout::driver_terminal),
        styles: Some(&TERMINAL_STYLES),
        data: Some(&TERMINAL_DATA),
        ..dynamic(StyleColumn::Terminal)
    }
}

/// Emit product-scoped terminal [`Links`] for `p` (LLP 1211): selects
/// `StyleColumn::Terminal`, `exact_core_layout::driver_terminal`, and only the
/// evaluators, styles, regions, clips, and sources `p` actually uses so shipped TUI
/// binaries omit `exact-core-link` and the runtime style parser (P9).
pub fn emit_terminal(p: &Plan) -> Result<String, String> {
    emit_for(p, true, false, false, None, false, false).map(|(src, _)| src)
}

/// Emit a self-contained Rust module defining `LINKS`, `DATA`, `EDITS`, `ROUTES`,
/// `SELECT`, `TerminalHost`, and `boot` for a product-linked terminal binary.
pub fn emit_terminal_module(p: &Plan) -> Result<String, String> {
    let (links, uses_data) = emit_for(p, true, false, false, None, false, false)?;
    let mut out = String::new();
    writeln!(
        out,
        "// Generated at build time by exact_core_link::emit_terminal_module.\n\
         #[allow(unused_imports)]\n\
         use exact_terminal::__links::{{\n\
             exact_core, exact_core_engine, exact_core_eval, exact_core_fetch,\n\
             exact_core_layout, exact_core_plan, exact_plan,\n\
         }};\n\n\
         pub const LINKS: exact_core_plan::Links = {links};\n\
         pub const DATA: bool = {uses_data};\n\
         pub const EDITS: bool = exact_core_engine::edits(&LINKS);\n\
         pub const ROUTES: bool = exact_core_engine::routes(&LINKS);\n\
         pub const SELECT: u32 = LINKS.selection();\n\n\
         pub type TerminalHost<C, H = ()> =\n\
             exact_terminal::Host<C, H, DATA, EDITS, ROUTES, SELECT>;\n\n\
         pub fn boot<C: exact_terminal::CallHandler, H: exact_terminal::HttpHandler>(\n\
             plan: exact_plan::Plan,\n\
             url: &str,\n\
             calls: C,\n\
             http: H,\n\
             mode: exact_terminal::Mode,\n\
             cols: usize,\n\
             rows: usize,\n\
         ) -> Result<TerminalHost<C, H>, String> {{\n\
             exact_terminal::Host::boot_product(plan, url, calls, http, mode, cols, rows, LINKS)\n\
         }}"
    )
    .unwrap();
    Ok(out)
}
