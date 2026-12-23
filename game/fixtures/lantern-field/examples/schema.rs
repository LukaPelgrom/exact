#[path = "../../../web/src/schema/page.rs"]
mod page;

use exact_game_core::Data;
use exact_game_lantern_field::{authored::Authored, Args, LanternField};

/// With `--description <path>`, also writes the authoring description there
/// (LLP 1183.004 K14), beside the names this prints.
fn main() {
    let schema = page::render_page::<LanternField>(7_348_957, Args::shape(), false)
        .unwrap_or_else(|refused| panic!("{refused}"));
    // The command list is printed even if the description cannot be written.
    let (commands, rest) = schema.split_once('\n').expect("commands before input");
    println!("{commands}");
    let argv: Vec<String> = std::env::args().skip(1).collect();
    if let [flag, path] = &argv[..] {
        assert_eq!(
            flag, "--description",
            "usage: schema [--description <path>]"
        );
        let description = exact_game_core::authoring::describe::<LanternField, Authored>()
            .unwrap_or_else(|refused| panic!("{refused}"));
        std::fs::write(path, description.export()).expect("the description is written");
    }
    println!("{rest}");
}
