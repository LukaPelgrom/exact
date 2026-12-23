use super::*;
use crate::Data;

use crate::components;

#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct A(u32);
#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct B(u32);
components! { looks: [A, B], }

#[test]
fn overlay_retains_reordered_keys_and_retires_only_absent_rows() {
    let mut view = View::default();
    for range in [0..512, 128..640, 128..640, 0..0] {
        let mut tick = view.tick();
        for i in range.clone() {
            let id = if range.start == 0 { i } else { 767 - i };
            tick.instance(&id).look(A(id));
        }
        let run = tick.run;
        view.apply(run, false, false);
        let mut actual: Vec<_> = view.looks().instances::<A>().map(|(_, a)| a.0).collect();
        actual.sort_unstable();
        assert_eq!(actual, range.collect::<Vec<_>>());
    }
}

#[cfg(debug_assertions)]
#[test]
fn overlay_publication_visits_only_its_current_bands() {
    fn highlight(view: &mut View, band: Option<u32>) -> u64 {
        let before = view.looks.committed_band_visits();
        let mut tick = view.tick();
        if let Some(band) = band {
            tick.look(
                Entity {
                    index: band * 256,
                    generation: 0,
                },
                A(1),
            );
        }
        let run = tick.run;
        view.apply(run, false, false);
        view.looks.committed_band_visits() - before
    }
    for bands in [8, 64] {
        for delayed in [true, false] {
            let mut view = View::default();
            view.looks.delay_overlay_settle = delayed;
            for band in 0..bands {
                highlight(&mut view, Some(band));
            }
            highlight(&mut view, None);
            let empty = highlight(&mut view, None);
            let one = highlight(&mut view, Some(0));
            eprintln!("{bands} bands, delayed={delayed}: empty={empty}, one={one}");
            assert_eq!((empty, one) == (0, 1), !delayed);
        }
    }
}

fn declare(view: &mut View, reversed: bool) -> ViewReport {
    let mut tick = view.tick();
    if reversed {
        tick.ordered_instance("post").look(B(2));
        tick.ordered_instance("post").look(A(1));
    } else {
        tick.ordered_instance("post").look(A(1));
        tick.ordered_instance("post").look(A(2));
    }
    let run = tick.run;
    view.apply(run, false, false)
}

#[test]
fn ordered_declarations_keep_repeated_types_and_publish_reordering() {
    let mut view = View::default();
    assert_eq!(declare(&mut view, false).added, 2);
    assert_eq!(view.looks.instances::<A>().count(), 2);
    let report = declare(&mut view, true);
    assert_eq!((report.added, report.removed), (1, 1));
    assert_eq!(view.looks.instances::<A>().count(), 1);
    assert_eq!(view.looks.instances::<B>().count(), 1);
}
