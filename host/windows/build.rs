//! Native builds compile the hardware tally's HLSL once (LLP 1197 D4).
#[cfg(all(windows, feature = "quads"))]
#[path = "src/win32/compiler.rs"]
mod compiler;

#[cfg(feature = "baked")]
mod build_input;
mod manifest;

fn main() {
    manifest::main();
    println!("cargo:rustc-check-cfg=cfg(exact_markdown_labels)");
    #[cfg(feature = "sheet")]
    script("sheet", ["tableText"], ["calculate", "sortRows"]);
    #[cfg(feature = "local-chat")]
    script("local-chat", [], ["transcript"]);
    #[cfg(feature = "chat")]
    script("chat", ["conversationText", "embeddedPicture"], ["history"]);
    #[cfg(feature = "hello")]
    bake("hello", "../../apps/hello/app.contract");
    #[cfg(feature = "files")]
    bake("files", "../../apps/files/app.contract");
    #[cfg(feature = "player")]
    {
        bake("player", "../../apps/player/app.contract");
        bake("review", "../../apps/player/review.contract");
    }
    println!("cargo:rustc-check-cfg=cfg(exact_baked_quads)");
    println!("cargo:rerun-if-changed=src/win32/quads.hlsl");
    #[cfg(all(windows, feature = "quads"))]
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
        let (vertex, pixel) = compiler::programs().expect("compile the Win32 tally shaders");
        std::fs::write(out.join("vertex.dxbc"), vertex).expect("write the vertex shader");
        std::fs::write(out.join("pixel.dxbc"), pixel).expect("write the pixel shader");
        println!("cargo:rustc-cfg=exact_baked_quads");
    }
}

#[cfg(feature = "baked")]
fn bake(name: &str, path: &str) -> exact_plan::Plan {
    println!("cargo:rerun-if-changed={path}");
    let source = build_input::require(path, std::fs::read_to_string(path));
    let plan = build_input::require(path, contract::compile_native(&source));
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    std::fs::write(out.join(format!("{name}.plan")), plan.encode()).expect("write plan");
    plan
}

#[cfg(feature = "script-file")]
fn script<const N: usize, const E: usize>(name: &str, native: [&str; N], exports: [&str; E]) {
    let dir = format!("../../apps/{name}");
    use exact_js_ts_build::{app_bytecode, BuildMode};
    use std::{fs, path::Path};
    println!("cargo:rerun-if-changed={dir}");
    println!("cargo:rerun-if-env-changed=EXACT_TS_TOOLS_DIR");
    let path = format!("{dir}/app.contract");
    let plan = std::sync::Arc::new(bake(name, &path));
    #[cfg(feature = "local-chat")]
    if name == "local-chat" {
        let path = format!("{dir}/app.json");
        let manifest = build_input::require(&path, fs::read_to_string(&path));
        let stream = exact_core_link::PostStream::from_manifest(&plan, &manifest)
            .and_then(|post| post.ok_or_else(|| "declare the Local Chat POST stream".to_owned()));
        build_input::require(&path, stream);
    }
    let types = build_input::require(
        &path,
        contract::typescript_exporting(&plan, None, &native.map(String::from)),
    );
    let exports = exports.map(String::from);
    let code = app_bytecode(Path::new(&dir), &types, &exports, BuildMode::Release)
        .unwrap_or_else(|problem| build_input::fail(format_args!("apps/{name}/{problem}")));
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    fs::write(out.join(format!("{name}.ibc")), code).expect("write bytecode");
}
