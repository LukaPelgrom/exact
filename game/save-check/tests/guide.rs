use exact_game_core::{Identity, Sim};
use exact_game_guide::{GuideArgs, GuideGame};
fn kept() -> Vec<u8> {
    let digits: Vec<_> = include_bytes!("../../guide/tests/fixtures/content-600.save.hex")
        .iter()
        .copied()
        .filter(u8::is_ascii_hexdigit)
        .collect();
    digits
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| u8::from_str_radix(std::str::from_utf8(b).unwrap(), 16).unwrap())
        .collect()
}
#[test]
fn kept_guide_save_keeps_its_bytes_and_continuation() {
    let bytes = kept();
    let mut loaded = Sim::load::<GuideGame>(&bytes).unwrap();
    assert_eq!(loaded.save(), bytes);
    let mut reference =
        Sim::new::<GuideGame>(GuideArgs::default(), 7, Identity::default()).unwrap();
    reference.step(600);
    loaded.step(60);
    reference.step(60);
    assert_eq!(loaded.hash(), reference.hash());
}
#[test]
#[ignore = "paired load timing; no time bound is a verdict"]
fn load_timing() {
    let bytes = kept();
    for _ in 0..10 {
        std::hint::black_box(Sim::load::<GuideGame>(&bytes).unwrap());
    }
    let start = std::time::Instant::now();
    for _ in 0..200 {
        std::hint::black_box(Sim::load::<GuideGame>(&bytes).unwrap());
    }
    eprintln!("load_ns={}", start.elapsed().as_nanos() / 200);
}
