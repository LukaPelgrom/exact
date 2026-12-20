use super::*;
struct Probe;
impl Pane for Probe {
    fn widget(&self) -> Widget {
        unreachable!()
    }
    fn present(&mut self, revision: u64, bytes: &[u8]) -> bool {
        assert!(
            matches!(revision, 1 | 3 | 4),
            "a stale or duplicate frame was replayed"
        );
        bytes == b"ok"
    }
}

#[test]
fn seeded_region_rejects_stale_frames_before_mount_and_keeps_the_last_good_child() {
    let mut packet = Packet {
        key: Key {
            site: 1,
            row: Some("m".into()),
        },
        projection: Projection {
            create: Box::new(|| Box::new(Probe)),
            frame: None,
        },
    };
    let mut m = Mount::new(&packet);
    assert!(!m.update(&packet.projection));
    for (r, b, visible) in [
        (1, "bad", false),
        (1, "ok", false),
        (3, "ok", true),
        (2, "bad", true),
        (4, "bad", true),
    ] {
        packet.projection.frame = Some((r, Arc::from(b.as_bytes())));
        assert_eq!(m.update(&packet.projection), visible);
    }
    packet.projection.frame = None;
    assert!(m.update(&packet.projection));
    assert!(!Mount::new(&packet).update(&packet.projection));
}
