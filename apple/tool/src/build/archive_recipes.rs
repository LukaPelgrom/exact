// Both flavors use Cargo's release profile. Only development hosts select this fact.
const IOS_DEVELOPMENT: &str = "exact_ios_development";

fn rust_archive_in(target: &str, directory: &str, package: &str) -> Vec<String> {
    let mut args = strings(&["rustc", "--locked"]);
    args.extend(staticlib_args(target, directory, package));
    args
}

fn staticlib_args(target: &str, directory: &str, package: &str) -> Vec<String> {
    strings(&[
        "-p",
        package,
        "--release",
        "--lib",
        "--target",
        target,
        "--crate-type",
        "staticlib",
        "--target-dir",
        directory,
        "--config",
        catalogue::RELEASE_CONFIG,
    ])
}

fn cfgs<const N: usize>(flags: [(bool, &str); N]) -> impl Iterator<Item = &str> {
    selected(flags).flat_map(|flag| ["--cfg", flag])
}

fn catalogue_flags(flags: &mut Vec<&str>, catalogue: &str, images: bool) {
    let base = catalogue.strip_suffix("-images").unwrap_or(catalogue);
    let vectors = base.starts_with("rust-vectors");
    let admission = matches!(base, "rust-admission" | "rust-vectors-admission");
    let native = admission || matches!(base, "rust-native" | "rust-vectors-native");
    let typography =
        native || images || matches!(base, "rust-typography" | "rust-vectors-typography");
    flags.extend(cfgs([
        (vectors, "exact_vectors"),
        (typography, "exact_typography"),
        (native, "exact_native"),
        (admission, "exact_scene_admission"),
        (images, "exact_canvas_images"),
        (images && vectors, "exact_vector_images"),
    ]));
}

// Both flavors use Cargo's release profile. Only shipping archives trade
// extra code generation time for a smaller executable (LLP 1258.002 D3).
// The device wrapper exempts crates built for speed from forced outlining.
fn macos_release_flags(target: &str, development: bool) -> &'static [&'static str] {
    const FLAGS: &[&str] = &[
        "-Cpasses=mergefunc",
        "-Cllvm-args=-mergefunc-use-aliases",
        "-Cllvm-args=-tail-merge-size=2",
        "-Cllvm-args=-enable-machine-outliner=always",
        "-Cllvm-args=-machine-outliner-reruns=2",
    ];
    match (development, target) {
        (false, "aarch64-apple-darwin") => FLAGS,
        (false, t) if t.ends_with("-apple-darwin") => &FLAGS[..3],
        _ => &[],
    }
}

fn push_rustflags(args: &mut Vec<String>, flags: &[&str]) {
    if !flags.is_empty() {
        args.push("--config".into());
        args.push(format!("build.rustflags=['{}']", flags.join("','")));
    }
}

#[cfg(any(unix, test))]
fn archive_recipes(simulator: bool) -> Vec<Vec<String>> {
    let mut recipes = Vec::new();
    let target = catalogue::target(simulator);
    let mut add = |catalogue: &str, packages: &[&str]| {
        let mut flags = Vec::new();
        catalogue_flags(&mut flags, catalogue, false);
        if catalogue.ends_with("-images") {
            flags.extend(["--cfg", "exact_vector_images"]);
        }
        let directory = format!("target/skelios/{catalogue}");
        for &package in packages {
            let mut args = rust_archive_in(target, &directory, &format!("exact-apple-{package}"));
            if catalogue == "rust" && package == "session" {
                let mut fixed = Vec::new();
                for cfg in ["exact_core_product", "exact_core_no_std", "exact_text_root"] {
                    fixed.extend(["--cfg", cfg]);
                }
                push_rustflags(&mut args, &fixed);
            } else {
                push_rustflags(&mut args, &flags);
            }
            push_rustflags(&mut args, &["--cfg", "exact_literal_timers"]);
            recipes.push(args);
        }
    };
    let vectors = ["vectors", "image-reports", "images-shown"];
    for suffix in ["", "-typography", "-native", "-admission"] {
        let catalogue = format!("rust-vectors{suffix}");
        add(&catalogue, &vectors);
        add(&format!("{catalogue}-images"), &vectors);
    }
    let native = [
        "transport",
        "session",
        "images",
        "inputs",
        "image-reports",
        "shown",
        "images-shown",
    ];
    add("rust-native", &native);
    add("rust-admission", &native);
    add(
        "rust-typography",
        &[
            "session",
            "images",
            "image-reports",
            "shown",
            "images-shown",
        ],
    );
    add(
        "rust",
        &[
            "images",
            "inputs",
            "transport",
            "session",
            "image-reports",
            "shown",
            "images-shown",
        ],
    );
    recipes
}
