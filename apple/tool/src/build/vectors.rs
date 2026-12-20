//! Vector data is baked before linking; only a reached SVG selects either archive.
use super::*;

pub(super) fn swift(
    out: &Path,
    sdk: &str,
    triple: &str,
    development: bool,
    cache: &Path,
    host: Option<&mut Vec<String>>,
) -> Result<PathBuf> {
    let archive = out.join("libExactVectors.a");
    let mut args = swift_link::optimized_module("ExactVectors", "5", sdk, triple);
    args.extend(strings(&["-emit-library", "-static"]));
    if let Some(host) = host {
        let dir = native_views::reuse::sdk_directory(out, "ExactVectors", host)?;
        swift_link::emit_module(&mut args, &dir, "ExactVectors");
        args.extend(native_views::reuse::cache_flags(cache)?);
    } else {
        swift_link::emit_module(&mut args, out, "ExactVectors");
    }
    if development {
        args.extend(strings(&["-D", "VECTOR_SEEDS"]));
    } else {
        args.extend(strings(&["-Xfrontend", "-disable-reflection-metadata"]));
    }
    source_paths(&mut args, out, sdk);
    super::paths::link_paths(&mut args);
    args.extend(["VectorRecord", "VectorView"].map(|n| {
        root()
            .join(format!("apple/vectors/swift/{n}.swift"))
            .display()
            .to_string()
    }));
    args.extend(["-o".into(), archive.display().to_string()]);
    run_swift(&args, cache)?;
    Ok(archive)
}
