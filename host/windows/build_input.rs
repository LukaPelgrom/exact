use std::fmt::Display;

pub fn diagnostic(path: &str, problem: impl Display) -> String {
    format!("{}:{problem}", path.trim_start_matches("../"))
}

pub fn require<T>(path: &str, result: Result<T, impl Display>) -> T {
    result.unwrap_or_else(|problem| fail(diagnostic(path, problem)))
}

pub fn fail(message: impl Display) -> ! {
    eprintln!("{message}");
    std::process::exit(1)
}
