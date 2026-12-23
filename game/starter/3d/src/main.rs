//! The game in a window: `cargo run`. `cargo run -- --held --ticks 60 --hash` runs
//! it with no window and prints the hash it ran to; add `--screenshot frame.png` to
//! inspect a deterministic render.
#![forbid(unsafe_code)]

#[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
fn main() -> std::process::ExitCode {
    use exact_game_native::{run, Options, Start};
    use exact_game_starter_3d::{bindings, Args, TheGame, IDENTITY, SEED};
    use exact_game_web::WebGame;

    let start = Start::new(IDENTITY, Args::default())
        .seed(SEED)
        .producers(<TheGame as WebGame>::producers);
    run::<TheGame>(Options {
        title: "Starter 3D",
        start,
        bindings: Some(bindings()),
        size: [960.0, 540.0],
    })
}

#[cfg(any(target_arch = "wasm32", target_os = "android", target_os = "ios"))]
fn main() {}
