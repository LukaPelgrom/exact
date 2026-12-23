//! Each measured plan compiled, with the core links its product would generate, as
//! `engine/core-engine`'s product example builds Hello's: Hello, Hello with a button that
//! counts presses, the E18 Rows plan, that plan in a scroll container and with a label on
//! its rows' parent, its rows as a keyed list mounted whole and windowed, and Notes.
use std::{env, fs, path::PathBuf};

#[path = "src/sources.rs"]
mod sources;

fn main() {
    let output = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output directory"));
    let hello = "../../apps/hello/app.contract";
    let rows = "../cost/src/rows.contract";
    let notes = "../../apps/notes/app.contract";
    for path in [hello, rows, notes, "src/sources.rs"] {
        println!("cargo:rerun-if-changed={path}");
    }
    let hello = fs::read_to_string(hello).unwrap();
    let rows = fs::read_to_string(rows).unwrap();
    let compile = |source: &str| contract::compile(source).unwrap();
    let plans = [
        ("hello", compile(&hello)),
        ("press", compile(&sources::press(&hello))),
        ("rows", compile(&rows)),
        ("scroll", compile(&sources::scroll(&rows))),
        ("parent", compile(&sources::parent(&rows))),
        ("list", compile(&sources::list(&rows, false))),
        ("window", compile(&sources::list(&rows, true))),
        (
            "notes",
            contract::compile_path(std::path::Path::new(notes)).unwrap(),
        ),
    ];
    for (name, plan) in plans {
        fs::write(output.join(format!("{name}.plan")), plan.encode()).unwrap();
        let links = exact_core_link::emit(&plan).unwrap();
        fs::write(output.join(format!("{name}.links.rs")), links).unwrap();
    }
}
