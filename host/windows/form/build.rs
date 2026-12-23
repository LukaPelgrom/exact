#[path = "../build_input.rs"]
mod build_input;
#[path = "../manifest.rs"]
mod manifest;

fn main() {
    manifest::main();
    bake("profile", "host/windows/form/app");
    #[cfg(feature = "note-search")]
    bake("search", "apps/notes/document/search");
    #[cfg(all(feature = "note-search", feature = "format-bar"))]
    bake("notes", "apps/notes/document/app");
}

fn bake(name: &str, source: &str) {
    let path = format!("../../../{source}.contract");
    println!("cargo:rerun-if-changed={path}");
    let text = build_input::require(&path, std::fs::read_to_string(&path));
    let plan = build_input::require(&path, contract::compile(&text));
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    std::fs::write(out.join(format!("{name}.plan")), plan.encode()).expect("write form plan");
}
