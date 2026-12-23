//! Wharf in a window on the Metal executor:
//! `cargo run -p exact-game-native --example wharf-metal`. The example loads
//! `wharf.shaders` beside the executable. See "A game's shader bundle" in
//! `game/tools/gpu-census/README.md` for the bake command and manifest pin.
//! The arrow keys or A and D move the crane, and Space, S or the down arrow drops a crate.
//!
//! It calls the Metal screen's entry in every build, and so draws on the Metal
//! executor or refuses: with no bundle beside it, a run that draws refuses the
//! missing bundle. Built without the host's wgpu screen
//! (`--no-default-features`), as a Mac's product is, it links no wgpu.
//! Build with `EXACT_WHARF_METAL_MANIFEST_SHA256` set to the lowercase SHA-256
//! printed by the validated Wharf bake. The pin covers the complete manifest
//! that follows the shader selection table.

#[cfg(target_os = "macos")]
fn main() -> std::process::ExitCode {
    baked::main(screen::run, |bundle| {
        admit_bundle(&bundle, option_env!("EXACT_WHARF_METAL_MANIFEST_SHA256"))?;
        Ok(bundle)
    })
}

#[cfg(target_os = "macos")]
fn admit_bundle(bundle: &[u8], pin: Option<&str>) -> Result<(), String> {
    let (_, manifest) = exact_game_render_core::ShaderKeys::decode(bundle)?;
    let pin = pin.ok_or(
        "Wharf has no Metal manifest pin; fix: build with EXACT_WHARF_METAL_MANIFEST_SHA256 from the validated Wharf bake",
    )?;
    let digest = exact_gpu_manifest::sha256(manifest)
        .map(|byte| format!("{byte:02x}"))
        .concat();
    if pin != digest {
        return Err(
            "Metal manifest differs from this build's pin; fix: supply the manifest from Wharf's validated shader bake".into(),
        );
    }
    Ok(())
}

/// The Metal screen is Apple's: elsewhere this refuses, naming the one to run.
#[cfg(not(target_os = "macos"))]
fn main() -> std::process::ExitCode {
    eprintln!("the Metal screen runs on macOS; fix: run --example wharf");
    std::process::ExitCode::FAILURE
}

#[cfg(target_os = "macos")]
#[path = "support/bundle.rs"]
mod bundle;
#[cfg(target_os = "macos")]
#[path = "support/wharf_keys.rs"]
mod keys;

#[cfg(target_os = "macos")]
#[path = "support/wharf_baked.rs"]
mod baked;
#[cfg(target_os = "macos")]
use exact_game_native::metal as screen;

#[cfg(all(test, target_os = "macos"))]
#[test]
#[ignore = "bakes Metal libraries with Xcode"]
fn appending_a_valid_metal_shader_refuses_the_wharf_pin() {
    use exact_gpu_bake::bake_metal;
    use exact_gpu_manifest::{encode_metal_manifest, sha256, MetalMathMode, MetalTarget};

    let bake =
        |source| bake_metal(source, &[], MetalTarget::MacOs, MetalMathMode::DefaultFast).unwrap();
    let first = bake("@vertex fn first() -> @builtin(position) vec4f { return vec4f(0.); }");
    let second = bake("@vertex fn second() -> @builtin(position) vec4f { return vec4f(1.); }");
    let manifest = encode_metal_manifest(std::slice::from_ref(&first)).unwrap();
    let pin = sha256(&manifest).map(|byte| format!("{byte:02x}")).concat();
    let table = exact_game_render_core::ShaderKeys::default().encode();
    let bundle = [table.clone(), manifest].concat();
    admit_bundle(&bundle, Some(&pin)).unwrap();
    assert!(admit_bundle(&bundle, None)
        .unwrap_err()
        .contains("no Metal manifest pin"));
    let mut entries = [first, second];
    entries.sort_by_key(|entry| entry.key);
    let extended = [table, encode_metal_manifest(&entries).unwrap()].concat();
    assert!(admit_bundle(&extended, Some(&pin))
        .unwrap_err()
        .starts_with("Metal manifest differs from this build's pin"));
}
