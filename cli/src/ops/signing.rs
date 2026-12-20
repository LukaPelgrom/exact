//! Offline delivery commands (LLP 1172.014 E5).
#[path = "../../../tools/signing.rs"]
mod signer;

use exact_diag::{ids, Applicability, Diagnostic, Fix};
use exact_op::{Outcome, Request};
use serde_json::json;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

fn offline(request: &Request, run: impl FnOnce(&Path, u64) -> signer::Result<Outcome>) -> Outcome {
    let input = Path::new(request.target.as_deref().unwrap());
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(Into::into)
        .and_then(|now| run(input, now.as_secs()))
        .unwrap_or_else(|error| {
            Outcome::refused(vec![Diagnostic::new(ids::SIGN_REFUSED, error.to_string())
                .lost("Nothing was published. Check the output directory before retrying.")
                .fix(Fix::command(
                    "Review the signing inputs",
                    Applicability::None,
                    ["exact", "help", request.verb],
                ))])
        })
}

pub fn keys(request: &Request) -> Outcome {
    offline(request, |config, now| {
        let dir = Path::new(request.string("out").unwrap());
        signer::keys(&request.cwd.join(dir), &request.cwd.join(config), now)?;
        let path = dir.join("delivery.json");
        Ok(Outcome {
            result: json!({"bootstrap": path}),
            text: format!(
                "Copy {} into the app. Keep the keys private and root.pk8 offline.",
                path.display()
            ),
            ..Outcome::default()
        })
    })
}

pub fn sign(request: &Request) -> Outcome {
    offline(request, |manifest, now| {
        let sequence = request.integer("sequence").unwrap() as u64;
        signer::sign(
            &request.cwd.join(request.string("keys").unwrap()),
            &request.path("bootstrap").unwrap(),
            &request.cwd.join(manifest),
            request.string("sha256").unwrap(),
            sequence,
            request.string("commit").unwrap(),
            now,
        )?;
        let path = manifest.with_file_name("update.json");
        Ok(Outcome {
            result: json!({"update": path, "sequence": sequence}),
            text: format!("Signed sequence {sequence} in {}.", path.display()),
            ..Outcome::default()
        })
    })
}
