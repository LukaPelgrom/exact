#[cfg(target_os = "linux")]
mod samples;

exact_linux::desktop_main!(samples::installed());
