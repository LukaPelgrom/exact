use super::*;

#[test]
fn seeded_coasting_covers_the_distance_its_speed_allows() {
    let start = Instant::now();
    let mut fling = Fling {
        port: Target {
            visit: 1,
            node: 1,
            generation: 1,
        },
        start,
        speed: 1000.,
        done: 0.,
    };
    let mut total = 0.;
    let mut last = f64::INFINITY;
    for frame in 1..200 {
        let Some(step) = fling.step(start + Duration::from_millis(16 * frame)) else {
            break;
        };
        assert!(step > 0. && step < last);
        last = step;
        total += step;
    }
    assert!((240.0..250.0).contains(&total), "{total}");
}

#[test]
fn seeded_a_pause_before_lifting_stops_the_page() {
    // The compositor's clock can wrap during a gesture.
    let start = u32::MAX - 20;
    let mut track = Track::default();
    for i in 0..5 {
        track.add(start.wrapping_add(i * 10), 8., None);
    }
    assert!(track.speed(start.wrapping_add(45)) > 600.);
    assert_eq!(track.speed(start.wrapping_add(200)), 0.);
}
