#![forbid(unsafe_code)]

#[path = "../../../web/src/schema/page.rs"]
mod page;

use exact_game_belfry::{Belfry, BelfryArgs};
use exact_game_core::Data;

fn main() {
    // Belfry has one paged map. Keep its bare map and entry names on the wire.
    let schema = page::render_page::<Belfry>(11, BelfryArgs::shape(), true)
        .unwrap_or_else(|refused| panic!("{refused}"));
    println!("{schema}");
}
