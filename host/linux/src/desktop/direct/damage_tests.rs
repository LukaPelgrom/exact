use super::*;

const PIXELS: (u32, u32) = (200, 200);

fn item(node: u32, rect: Rect) -> Shown {
    Shown {
        target: Target {
            visit: 1,
            node,
            generation: 1,
        },
        part: Part::Whole,
        look: (1, 0),
        rect,
        seen: rect,
        round: Vec::new(),
        opacity: 1.,
    }
}

fn page(shown: &[Shown]) -> Page {
    Page {
        key: Key {
            pixels: PIXELS,
            scale: ONE,
            ground: 0,
        },
        shown: shown.to_vec(),
    }
}

fn square(x: i32, y: i32) -> Rect {
    Rect::new(x, y, 10, 10)
}

#[test]
fn seeded_a_page_repaints_only_what_differs() {
    let (a, b, c) = (
        item(1, square(0, 0)),
        item(2, square(20, 0)),
        item(3, square(40, 0)),
    );
    let old = page(&[a.clone(), b.clone(), c.clone()]);
    let region = |next: &[Shown]| changes(&old, &page(next)).unwrap().0;
    assert!(region(&old.shown).is_empty());
    let mut moved = b.clone();
    (moved.rect, moved.seen) = (square(20, 30), square(20, 30));
    let both = region(&[a.clone(), moved, c.clone()]);
    assert_eq!(both, [square(20, 0), square(20, 30)]);
    for change in [
        |s: &mut Shown| s.look.0 = 2,
        |s: &mut Shown| s.look.1 = 9,
        |s: &mut Shown| s.opacity = 0.5,
    ] {
        let mut next = b.clone();
        change(&mut next);
        assert_eq!(region(&[a.clone(), next, c.clone()]), [square(20, 0)]);
    }
    assert_eq!(region(&[a.clone(), c.clone()]), [square(20, 0)]);
    let extra = item(4, square(60, 0));
    let added = region(&[a.clone(), b.clone(), extra, c.clone()]);
    assert_eq!(added, [square(60, 0)]);
    // Either of two swapped items can cover the other.
    assert!(region(&[a, c, b]).contains(&square(20, 0)));
}

#[test]
fn seeded_pages_of_another_size_or_ground_share_nothing() {
    let old = page(&[item(1, square(0, 0))]);
    for change in [
        |k: &mut Key| k.pixels.0 += 1,
        |k: &mut Key| k.scale += 1,
        |k: &mut Key| k.ground += 1,
    ] {
        let mut next = page(&old.shown);
        change(&mut next.key);
        assert_eq!(changes(&old, &next), None);
    }
}

#[test]
fn seeded_regions_join_when_there_are_many() {
    let mut region = Region::default();
    region.add(square(0, 0));
    region.add(Rect::new(2, 2, 3, 3));
    region.add(Rect::default());
    assert_eq!(region.0, [square(0, 0)]);
    region.add(Rect::new(0, 0, 30, 30));
    assert_eq!(region.0, [Rect::new(0, 0, 30, 30)]);
    for i in 0..LIMIT as i32 {
        region.add(square(40 + 12 * i, 50));
    }
    assert_eq!(region.0.len(), 1);
    assert!(region.touches(square(0, 0)) && region.touches(square(40, 50)));
    assert!(!Region(vec![square(0, 0)]).touches(square(10, 0)));
}
