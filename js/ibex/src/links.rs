//! Native prelude selection for a fixed app module. A host that accepts
//! replacement bytecode keeps the full prelude.

use ibex_bc::decode::{decode_inst, DecodedOp};
use ibex_bc::verify_module_header;

/// Append the product's native prelude selection to its generated core links.
/// A missing or undecodable program cannot prove a binding unreachable.
pub fn for_module(ibc: &[u8]) -> &'static str {
    if uses_url(ibc) == Some(false) {
        exact_plan::code_links::NO_URL
    } else {
        ""
    }
}

fn uses_url(ibc: &[u8]) -> Option<bool> {
    let view = verify_module_header(ibc).ok()?;
    for i in 0..view.header.num_strings {
        let name = view.string_entry(i)?.raw;
        if matches!(name, b"URL" | b"URLSearchParams" | b"globalThis") {
            return Some(true);
        }
    }
    // The compiler lowers globalThis directly to LoadGlobal. An alias can
    // carry it anywhere, including to a computed property read in a closure.
    for i in 0..view.header.num_functions {
        let code = view.function_code(&view.function_meta(i)?)?;
        let mut pc = 0;
        while pc < code.len() {
            let inst = decode_inst(code, pc).ok()?;
            if matches!(inst.op, DecodedOp::LoadGlobal(_)) {
                return Some(true);
            }
            pc += inst.len;
        }
    }
    Some(false)
}
