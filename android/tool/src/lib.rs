#[cfg(windows)]
include!("preflight.rs");
#[cfg(unix)]
include!("tool.rs");

#[cfg(all(test, unix))]
include!("tool_tests.rs");
