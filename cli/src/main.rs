//! `exact`: the one command. Everything it does is a row of
//! `tables/operations.toml`.

mod dev_preflight;
#[cfg(unix)]
mod session;
mod static_web;
mod tui;

fn main() {
    if let Err(error) = parts() {
        std::process::exit(refused(error));
    }
    let first = std::env::args_os().nth(1);
    match first.as_deref().and_then(std::ffi::OsStr::to_str) {
        #[cfg(unix)]
        Some("--session") => return session::main(),
        Some("--static-web") => return static_web::main(),
        Some("dev-preflight") => return dev_preflight::main(),
        Some("tui") => return tui::main(),
        _ => {}
    }
    std::process::exit(exact_cli::main(std::env::args_os().skip(1).collect()));
}

// This is executable composition; operation handlers retain their existing inputs.
fn parts() -> exact_toolchain::Result<()> {
    use exact_toolchain::Use;
    let Some(root) = std::env::var_os("EXACT_TOOLCHAIN_ROOT") else {
        return Ok(());
    };
    let Ok(args) = std::env::args_os()
        .skip(1)
        .map(std::ffi::OsString::into_string)
        .collect::<std::result::Result<Vec<_>, _>>()
    else {
        return Ok(());
    };
    if !args.first().is_some_and(|s| s == "--static-web")
        && !args.iter().find(|s| !s.starts_with('-')).is_some_and(|s| {
            matches!(s.as_str(), "dev" | "build")
                || (cfg!(unix) && matches!(s.as_str(), "open" | "studio" | "verify"))
        })
    {
        return Ok(());
    }
    let opening = std::env::current_dir()
        .ok()
        .and_then(|cwd| exact_cli::parse::parse(&exact_cli::grammar(), &args, &cwd).ok())
        .filter(|(_, r)| {
            ["open", "studio declare", "verify", "dev", "build"].contains(&r.verb)
                && (r.verb != "build" || !r.flag("plan"))
                && r.cwd.join("app.contract").is_file()
        });
    // A bootstrap that names no app launched this command in its app: the command's own
    // directory is the one a part is separated from and whose record admits a complete one
    // (a command that opens nothing asks for no part, and its app is not read).
    let own = opening.as_ref().map(|(_, r)| r.cwd.clone());
    let usage = if (args.first().is_some_and(|s| s == "--static-web")
        && static_web::parse(&args[1..]).is_ok())
        || opening.as_ref().is_some_and(|(_, r)| {
            (r.verb == "dev"
                && r.host != Some("macos")
                && !(r.host == Some("ios") && r.flag("once")))
                || (r.verb == "build" && matches!(r.host, None | Some("web")))
        }) {
        Use::WebBuild
    } else if opening.is_some_and(|(_, r)| r.host == Some("web")) {
        Use::Browser
    } else {
        Use::Hostless
    };
    exact_cli::install_parts(root.as_ref(), usage, &own.unwrap_or_default())
}

fn refused(error: exact_toolchain::Refusal) -> i32 {
    use exact_diag::{ids, Applicability, Diagnostic, Fix};
    use exact_op::{Envelope, Outcome, Receipt};
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|s| s.to_string_lossy().into_owned())
        .collect();
    let parsed = std::env::current_dir()
        .ok()
        .and_then(|cwd| exact_cli::parse::parse(&exact_cli::grammar(), &args, &cwd).ok());
    let diagnostic = if error.code == "toolchain.browser-missing" {
        Diagnostic::new(ids::CLI_HOST_UNSUPPORTED, error.to_string())
            .lost("No browser started.")
            .host_fact("web", "an installed browser is required")
    } else if error.code == "toolchain.invalid-root" {
        Diagnostic::new(ids::BUILD_HOST_UNAVAILABLE, error.reason)
            .actual(error.code)
            .fix(Fix::command(
                "Check the host after correcting EXACT_TOOLCHAIN_ROOT",
                Applicability::None,
                ["exact", "setup", "--check", "--json"],
            ))
    } else {
        exact_cli::internal(&error.to_string(), None)
    };
    let envelope = Envelope::new(
        parsed.as_ref().map(|(op, _)| op.verb),
        Outcome::refused(vec![diagnostic]),
        Receipt {
            tool: "exact".into(),
            version: exact_cli::VERSION.into(),
            argv: exact_cli::parse::CommandLine::new(&args).argv,
            input: parsed
                .as_ref()
                .map(|(op, r)| op.receipt_input(r))
                .unwrap_or(serde_json::Value::Null),
            elapsed_ms: 0,
        },
        false,
    );
    exact_cli::emit(
        &envelope,
        args.iter().any(|s| s == "--json"),
        &mut std::io::stdout().lock(),
        &mut std::io::stderr().lock(),
    )
}
