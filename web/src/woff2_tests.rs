use super::*;
use std::io::Read;

/// A font of `squares` simple glyphs after an empty one, with short offsets.
/// Each square takes 26 bytes. A decoder rebuilds it in 25 and pads it
/// to 28 (§5.1), so 4,681 squares rebuild to 131,068 bytes and 4,682 to 131,096.
fn squares(squares: u16) -> (Vec<u8>, Vec<u8>) {
    let mut glyf = Vec::new();
    let mut loca = vec![0, 0, 0, 0];
    for _ in 0..squares {
        glyf.extend([0, 1, 0, 0, 0xff, 0xf6, 0x01, 0xf4, 0x02, 0x4e]); // 1 contour, bbox
        glyf.extend([0, 3, 0, 0]); // the last point, no instructions
        glyf.extend([0x15, 0x21, 0x11, 0x21]); // on curve
        glyf.extend([0x01, 0xf4, 0xfe, 0x0c]); // x: +500, -500
        glyf.extend([10, 0x02, 0x58, 0]); // y: -10, +600, padding
        loca.extend(((glyf.len() / 2) as u16).to_be_bytes());
    }
    (glyf, loca)
}

#[test]
fn one_extra_flag_brings_the_rebuilt_table_to_exactly_128_kib() {
    // 4,679 squares and two 16-byte composites rebuild to 131,044 bytes.
    let (mut glyf, mut loca) = squares(4_679);
    for _ in 0..2 {
        glyf.extend([0xff, 0xff, 0, 0, 0xff, 0xf6, 0x01, 0xf4, 0x02, 0x4e]);
        glyf.extend([0, 2, 0, 1, 0, 0]);
        loca.extend(((glyf.len() / 2) as u16).to_be_bytes());
    }
    // Four identical point flags take two bytes after run-length encoding.
    // Setting OVERLAP_SIMPLE on the first point splits the run. The last glyph
    // grows from 24 to 25 bytes, or 28 with padding, reaching 131,072 exactly.
    glyf.extend([0, 1, 0, 2, 0, 1, 0, 6, 0, 6, 0, 3, 0, 0]);
    let first_flag = glyf.len();
    glyf.extend([0x37; 4]);
    glyf.extend([2, 1, 1, 2, 1, 2, 2, 1]);
    loca.extend(((glyf.len() / 2) as u16).to_be_bytes());
    for (overlap, format) in [(0, 0), (0x40, 1)] {
        glyf[first_flag] = 0x37 | overlap;
        let transformed = transform_glyf(&glyf, &loca, 4_683, false).unwrap();
        assert_eq!(u16_at(&transformed, 6), Some(format));
    }
}

#[test]
fn long_offsets_stay_long_even_when_short_offsets_would_fit() {
    let (glyf, _) = squares(1);
    let loca = [0u32, 0, glyf.len() as u32].map(u32::to_be_bytes);
    let transformed = transform_glyf(&glyf, loca.as_flattened(), 2, true).unwrap();
    assert_eq!(u16_at(&transformed, 6), Some(1));
}

#[test]
fn directory_and_headers_agree_on_the_rebuilt_offsets() {
    for (count, long) in [(4_681, false), (4_682, true)] {
        let (glyf, loca) = squares(count);
        let mut head = vec![0u8; 54];
        head[12..16].copy_from_slice(&0x5f0f_3cf5u32.to_be_bytes());
        let glyphs = count + 1;
        let [hi, lo] = glyphs.to_be_bytes();
        let maxp = [0, 0, 0x50, 0, hi, lo];
        let tables: [(&[u8; 4], &[u8]); 4] = [
            (b"glyf", &glyf),
            (b"head", &head),
            (b"loca", &loca),
            (b"maxp", &maxp),
        ];
        let mut sfnt = vec![0, 1, 0, 0, 0, 4, 0, 0x40, 0, 2, 0, 0];
        let mut offset = 12 + 16 * tables.len();
        let mut body = Vec::new();
        for (tag, data) in tables {
            sfnt.extend_from_slice(tag);
            sfnt.extend([0; 4]);
            sfnt.extend((offset as u32).to_be_bytes());
            sfnt.extend((data.len() as u32).to_be_bytes());
            body.extend_from_slice(data);
            body.resize(body.len().next_multiple_of(4), 0);
            offset = 12 + 16 * tables.len() + body.len();
        }
        sfnt.extend(body);
        let woff2 = encode(&sfnt).unwrap();
        // The transformed loca entry follows glyf and occupies no stream bytes (§5.3).
        let mut at = 48;
        let base128 = |at: &mut usize| {
            let mut value = 0usize;
            loop {
                let byte = woff2[*at];
                *at += 1;
                value = value << 7 | usize::from(byte & 0x7f);
                if byte & 0x80 == 0 {
                    return value;
                }
            }
        };
        assert_eq!(woff2[at], 10); // glyf
        at += 1;
        base128(&mut at);
        let glyf_len = base128(&mut at);
        assert_eq!(woff2[at], 11); // loca
        at += 1;
        let loca_len = (usize::from(glyphs) + 1) * if long { 4 } else { 2 };
        assert_eq!(base128(&mut at), loca_len, "{count} squares in loca");
        assert_eq!(base128(&mut at), 0);
        for tag in [1, 4] {
            // head, maxp
            assert_eq!(woff2[at], tag);
            at += 1;
            base128(&mut at);
        }
        let compressed = u32_at(&woff2, 20).unwrap() as usize;
        let mut stream = Vec::new();
        brotlic::DecompressorReader::new(&woff2[at..at + compressed])
            .read_to_end(&mut stream)
            .unwrap();
        let format = Some(u16::from(long));
        assert_eq!(u16_at(&stream, 6), format, "{count} squares in glyf");
        assert_eq!(
            u16_at(&stream, glyf_len + 50),
            format,
            "{count} squares in head"
        );
    }
}
