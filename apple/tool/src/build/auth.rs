//! The sign-in link unit (LLP 1172.009 E5). An app whose `app.json` selects `oauth2-pkce` links
//! `exact-apple-auth` beside its archive, compiles `AuthHost.swift`, and its `Links.swift`
//! carries the sign-in hooks for its callback. Every other app gets none of these, so its
//! session view's private fallbacks compile to nothing (P9).
use super::*;

/// The C declarations of the sign-in link unit, kept beside its source.
pub(super) const C_HEADER: &str = include_str!("../../../auth/include/exact_apple_auth.h");
const HOOKS: &str = include_str!("../../../auth/swift/Hooks.swift");
const EXAMPLE: &str = "\"com.example.app:/oauth\"";

/// The callback of an app whose manifest signs in, with the unit's header and host source
/// added; an app that does not sign in gets nothing.
pub(super) fn prepare(
    manifest: &contract::Manifest,
    header: &mut String,
    sources: &mut Vec<PathBuf>,
) -> Result<Option<String>> {
    let Some(auth) = manifest.auth()? else {
        return Ok(None);
    };
    header.push_str(C_HEADER);
    sources.push(root().join("apple/auth/swift/AuthHost.swift"));
    Ok(Some(auth.callback))
}

/// The hooks `Links.swift` carries for an app signing in on `callback`.
pub(super) fn hooks(callback: &str) -> String {
    HOOKS.replace(EXAMPLE, &format!("{callback:?}"))
}

/// The hooks' C entry the account door's host calls, kept by the link as the unit's root.
pub(super) const START: &str = "_exact_apple_auth_start";

/// Appends the sign-in link unit and the Security framework its Keychain store calls, and keeps
/// the door's C entry, which reaches the sheet, its framework and the Rust launch check.
pub(super) fn link(args: &mut Vec<String>, auth: bool, simulator: bool) -> Result<()> {
    if auth {
        let archive = delivery::build_archive(catalogue::target(simulator), "auth", None, false)?;
        args.extend(strings(&[
            "-framework",
            "Security",
            "-Xlinker",
            "-u",
            "-Xlinker",
            START,
        ]));
        args.push(archive.display().to_string());
    }
    Ok(())
}

#[cfg(test)]
#[path = "auth_tests.rs"]
mod tests;
