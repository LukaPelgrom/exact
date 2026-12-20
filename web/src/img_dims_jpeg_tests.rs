use super::decode;

fn minimal_jpeg(marker: u8, w: u16, h: u16) -> Vec<u8> {
    let mut out = vec![0xff, 0xd8];
    out.extend_from_slice(&[0xff, marker, 0x00, 0x0b, 8]);
    out.extend_from_slice(&h.to_be_bytes());
    out.extend_from_slice(&w.to_be_bytes());
    out.extend_from_slice(&[1, 1, 0x11, 0, 0xff, 0xd9]);
    out
}

/// An Exif payload whose directory holds ImageWidth, then Orientation.
fn exif(little: bool, orientation: u16, kind: u16, count: u32) -> Vec<u8> {
    let short = if little {
        u16::to_le_bytes
    } else {
        u16::to_be_bytes
    };
    let long = if little {
        u32::to_le_bytes
    } else {
        u32::to_be_bytes
    };
    let mut out = b"Exif\0\0".to_vec();
    out.extend_from_slice(if little { b"II" } else { b"MM" });
    out.extend_from_slice(&short(42));
    out.extend_from_slice(&long(8));
    out.extend_from_slice(&short(2));
    out.extend_from_slice(&short(0x0100));
    out.extend_from_slice(&short(4));
    out.extend_from_slice(&long(1));
    out.extend_from_slice(&long(640));
    out.extend_from_slice(&short(0x0112));
    out.extend_from_slice(&short(kind));
    out.extend_from_slice(&long(count));
    out.extend_from_slice(&short(orientation));
    out.extend_from_slice(&short(0));
    out.extend_from_slice(&long(0));
    out
}

fn app1(payload: &[u8]) -> Vec<u8> {
    let len = (payload.len() as u16 + 2).to_be_bytes();
    [&[0xff, 0xe1], &len, payload].concat()
}

fn exif_jpeg(payload: &[u8]) -> Vec<u8> {
    let mut out = minimal_jpeg(0xc0, 640, 480);
    out.splice(2..2, app1(payload));
    out
}

#[test]
fn seeded_jpeg_dimensions() {
    assert_eq!(decode(&minimal_jpeg(0xc0, 640, 480)), Some((640, 480)));
    assert_eq!(decode(&minimal_jpeg(0xc2, 1600, 900)), Some((1600, 900)));
    assert_eq!(decode(&minimal_jpeg(0xc0, 640, 0)), None);
    assert_eq!(decode(b"\xff\xd8\xff\xc0\x00\x04"), None);
}

#[test]
fn exif_orientation_turns_the_size_of_a_jpeg() {
    for little in [false, true] {
        for orientation in 0..=9 {
            let size = match orientation {
                5..=8 => (480, 640),
                _ => (640, 480),
            };
            assert_eq!(
                decode(&exif_jpeg(&exif(little, orientation, 3, 1))),
                Some(size),
                "orientation {orientation}, little-endian {little}"
            );
        }
        let turned = exif(little, 6, 3, 1);
        // The main image needs no pointer to the thumbnail directory.
        for end in 0..turned.len() - 4 {
            let cut = exif_jpeg(&turned[..end]);
            assert_eq!(decode(&cut), Some((640, 480)), "{end} bytes of Exif");
        }
        let mut outside = turned;
        outside[10..14].fill(0xff);
        assert_eq!(decode(&exif_jpeg(&outside)), Some((640, 480)));
    }
}

#[test]
fn a_missing_later_entry_does_not_hide_a_complete_orientation() {
    let mut payload = exif(false, 6, 3, 1);
    // The directory declares a third entry after Orientation.
    payload[14..16].copy_from_slice(&3u16.to_be_bytes());
    assert_eq!(decode(&exif_jpeg(&payload)), Some((480, 640)));
}

#[test]
fn seeded_exif_orientation_requires_one_short() {
    for little in [false, true] {
        for (kind, count) in [(4, 1), (3, 0), (3, 2)] {
            let malformed = exif(little, 6, kind, count);
            assert_eq!(decode(&exif_jpeg(&malformed)), Some((640, 480)));
        }
    }
}

#[test]
fn first_exif_block_sets_orientation_and_xmp_is_skipped() {
    let mut jpeg = exif_jpeg(&exif(false, 6, 3, 1));
    jpeg.splice(2..2, app1(b"http://ns.adobe.com/xap/1.0/\0"));
    assert_eq!(decode(&jpeg), Some((480, 640)));
    jpeg.splice(2..2, app1(&exif(true, 1, 3, 1)));
    assert_eq!(decode(&jpeg), Some((640, 480)));
}

#[test]
fn exif_between_the_frame_and_the_first_scan_turns_the_size() {
    let mut jpeg = minimal_jpeg(0xc2, 640, 480);
    let end = jpeg.len() - 2;
    jpeg.splice(end..end, app1(&exif(false, 6, 3, 1)));
    assert_eq!(decode(&jpeg), Some((480, 640)));
    jpeg.splice(end..end, [0xff, 0xda]);
    assert_eq!(decode(&jpeg), Some((640, 480)));
}
