use exact_js_ts_build::{build_app, compile_to_ibc, BuildMode, BuildRequest, PublicEnv};
use serde::Deserialize;
use std::io;
use std::path::PathBuf;

#[derive(Deserialize)]
struct Request {
    app_dir: PathBuf,
    contract_dts: String,
    sources: Vec<String>,
    #[serde(default)]
    settings: std::collections::BTreeMap<String, Option<String>>,
    #[serde(default)]
    contract_reads: Vec<String>,
    dep_root: Option<PathBuf>,
    dev: bool,
    skip_typecheck: bool,
}

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let request: Request = serde_json::from_reader(io::stdin().lock())?;
    if request.skip_typecheck && !request.dev {
        return Err("skipping type checking requires a development build".into());
    }
    let mode = if request.dev {
        BuildMode::Development {
            skip_typecheck: request.skip_typecheck,
        }
    } else {
        BuildMode::Release
    };
    let req = BuildRequest {
        app_dir: &request.app_dir,
        entry_file: "app.ts",
        contract_dts: &request.contract_dts,
        expected_sources: &request.sources,
        dep_root: request.dep_root.as_deref(),
        grants: Default::default(),
        mode,
    };
    let env = PublicEnv::for_app(request.settings, request.contract_reads);
    let result = build_app(&req, &env).and_then(|built| {
        let ibc = compile_to_ibc(&built)?;
        Ok([
            built.bundle_mjs.to_string(),
            built.manifest_json,
            encode_hex(&ibc),
        ])
    });
    serde_json::to_writer(io::stdout().lock(), &result)?;
    Ok(())
}
