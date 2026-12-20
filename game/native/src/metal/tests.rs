use super::{admit, restart_due, unserved, REPACE};
use std::time::{Duration, Instant};

type Gpu = Result<(bool, String), String>;

/// The Metal screen serves an Apple GPU, and names why it serves no other
/// system: the GPU that is not Apple's by its name, and a system the
/// executor makes no device on by the executor's refusal. The cause alone:
/// what follows it is the entry's to say.
fn serves(unserved: impl Fn(&Gpu) -> Option<String>) -> Result<(), String> {
    if let Some(cause) = unserved(&Ok((true, "Apple M1".into()))) {
        return Err(format!("an Apple GPU was unserved: {cause}"));
    }
    for (gpu, wanted) in [
        (
            Ok((false, "Intel Iris Plus".to_string())),
            "this Mac's GPU (Intel Iris Plus) is not Apple's, and the Metal executor is admitted on Apple GPUs",
        ),
        (
            Err("no Metal device".to_string()),
            "the Metal executor refuses this system (no Metal device)",
        ),
    ] {
        match unserved(&gpu) {
            Some(cause) if cause == wanted => {}
            other => return Err(format!("{gpu:?} was {other:?}")),
        }
    }
    Ok(())
}

#[test]
fn the_metal_screen_names_why_it_does_not_serve_a_system() {
    serves(unserved).unwrap();
}

#[test]
fn seeded_a_gpu_that_is_not_apples_served_is_refused() {
    let refusal = serves(|gpu| unserved(gpu).filter(|_| gpu.is_err())).unwrap_err();
    assert!(
        refusal.contains("Intel Iris Plus\")) was None"),
        "{refusal}"
    );
}

#[test]
fn seeded_a_cause_that_tells_the_caller_to_build_is_refused() {
    let fixed = |gpu: &Gpu| unserved(gpu).map(|cause| format!("{cause}; fix: build it"));
    let refusal = serves(fixed).unwrap_err();
    assert!(refusal.contains("fix: build it"), "{refusal}");
}

/// A Mac whose GPU is not Apple's is refused by name, with the screen that
/// serves it; an Apple GPU is admitted.
fn admits(admit: impl Fn(bool) -> Result<(), String>) -> Result<(), String> {
    admit(true)?;
    match admit(false) {
        Err(refusal) if refusal.contains("Apple GPUs") && refusal.contains("wgpu") => Ok(()),
        other => Err(format!("a Mac with another GPU was {other:?}")),
    }
}

#[test]
fn a_mac_without_an_apple_gpu_is_refused_by_name() {
    admits(admit).unwrap();
}

/// A refusal names a fix its binary can take: one that holds the wgpu
/// screen is never told to build with it.
#[test]
fn a_binary_that_holds_wgpu_is_never_told_to_build_with_it() {
    let refusal = admit(false).unwrap_err();
    let builds = refusal.contains("build the game with the host's wgpu screen");
    assert_eq!(builds, !cfg!(feature = "wgpu"), "{refusal}");
    assert!(refusal.contains("exact_game_native::run"), "{refusal}");
}

#[test]
fn seeded_any_gpu_admitted_is_refused() {
    let refusal = admits(|_| Ok(())).unwrap_err();
    assert!(refusal.contains("was Ok"), "{refusal}");
}

/// A link that delivered nothing is started again at the first acquire, then
/// not again within a second, then again.
fn restarts(due: impl Fn(Option<Instant>, Instant) -> bool) -> Result<(), String> {
    let at = Instant::now();
    let cases = [
        (None, at, true),
        (Some(at), at, false),
        (Some(at), at + REPACE / 2, false),
        (Some(at), at + REPACE - Duration::from_millis(1), false),
        (Some(at), at + REPACE, true),
        (Some(at + REPACE), at, false),
    ];
    for (last, now, wanted) in cases {
        if due(last, now) != wanted {
            return Err(format!(
                "a restart {:?} after the last was {}",
                now.checked_duration_since(last.unwrap_or(at)),
                !wanted
            ));
        }
    }
    Ok(())
}

#[test]
fn a_stopped_link_is_started_again_at_most_once_a_second() {
    restarts(restart_due).unwrap();
}

#[test]
fn seeded_a_restart_at_every_acquire_is_refused() {
    let refusal = restarts(|_, _| true).unwrap_err();
    assert!(refusal.contains("was true"), "{refusal}");
}
