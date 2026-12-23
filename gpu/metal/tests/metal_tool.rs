//! What the build script says when a Metal tool does not start.
#[path = "../metal_tool.rs"]
mod metal_tool;

#[test]
fn a_tool_missing_from_the_named_toolchain_is_refused_by_path_and_variable() {
    // A file cannot contain either tool, even on a host with a working toolchain.
    let tools = std::env::current_exe().unwrap();
    for tool in ["metal", "metallib"] {
        let refusal = metal_tool::run("macosx", &[tool, "-c", "a.metal"], |key| match key {
            "EXACT_METAL_TOOLCHAIN" => Some(tools.clone().into()),
            "EXACT_METAL_SDK_MACOSX" => Some("/sdk".into()),
            _ => None,
        })
        .unwrap_err();
        for part in [
            format!("{:?} from EXACT_METAL_TOOLCHAIN", tools.join(tool)),
            format!("`\"$EXACT_METAL_TOOLCHAIN/{tool}\" --version`"),
        ] {
            assert!(refusal.contains(&part), "{part} is missing from {refusal}");
        }
        assert!(refusal.contains("unset"), "{refusal}");
    }
}

#[test]
fn a_failed_xcrun_launch_names_the_program_and_sdk_check() {
    // A NUL prevents launch without changing PATH for other tests.
    let refusal = metal_tool::run("iphonesimulator", &["metal", "\0"], |_| None).unwrap_err();
    for part in [
        "failed to run \"xcrun\"",
        "PATH",
        "Xcode",
        "`xcrun --sdk iphonesimulator metal --version`",
    ] {
        assert!(refusal.contains(part), "{part} is missing from {refusal}");
    }
}
