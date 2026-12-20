use super::*;

#[test]
fn interleaved_templates_share_either_end_without_aliasing() {
    for reverse in [false, true] {
        let mut wires = [[0; 128]; 32];
        for (i, wire) in wires.iter_mut().enumerate() {
            // Two operands interleave bodies with two different shared tails.
            wire.fill((i / 2 % 2) as u8);
            wire[0] = (i / 2) as u8;
            wire[1] = (i % 2) as u8;
            if reverse {
                wire.reverse();
            }
        }
        let mut set: BTreeSet<_> = wires.iter().map(|w| w.as_slice()).collect();
        set.insert(&[42]);
        let Index {
            directory,
            data,
            hashed,
        } = encode(&set).unwrap();
        assert!(hashed);
        assert!(
            data.len() < core::mem::size_of_val(&wires) / 3,
            "{} bytes",
            data.len()
        );
        for mut wire in wires {
            assert!(contains::<true>(&directory, &data, &wire));
            wire[64] ^= 1;
            assert!(!contains::<true>(&directory, &data, &wire));
        }
    }
}

#[test]
fn suffix_order_alone_does_not_link_the_digest_lookup() {
    let mut wires = [[0; 128]; 32];
    for (i, wire) in wires.iter_mut().enumerate() {
        wire.fill((i % 2) as u8);
        wire[0] = i as u8;
    }
    check_literals(&wires);
}

#[test]
fn wide_operands_keep_literals_when_templates_would_grow_the_index() {
    check_literals(&[[1; 64], [2; 64], [3; 64]]);
}

fn check_literals<const N: usize>(wires: &[[u8; N]]) {
    let set = wires.iter().map(|w| w.as_slice()).collect();
    let index = encode(&set).unwrap();
    assert!(!index.hashed);
    let bytes = index.data.len();
    assert!(bytes <= core::mem::size_of_val(wires) + 8, "{bytes} bytes");
    for wire in wires {
        assert!(contains::<false>(&index.directory, &index.data, wire));
    }
    assert!(!contains::<false>(&index.directory, &index.data, &[4; N]));
}

#[test]
fn equal_cost_keeps_the_first_template_in_wire_order() {
    // Both orders make two runs of 16. The zero tail sorts first by suffix.
    let mut wires = [[0; 128]; 32];
    for (i, wire) in wires.iter_mut().enumerate() {
        wire.fill(u8::from(i < 16));
        wire[0] = i as u8;
    }
    let set = wires.iter().map(|w| w.as_slice()).collect();
    let index = encode(&set).unwrap();
    assert!(index.hashed);
    // The first row follows the marker and count.
    let first = number(&mut &index.data[8..]);
    assert!(index.data[first..].starts_with(&wires[0]));
}

#[test]
fn colliding_keys_still_require_the_entire_wire() {
    let mut wires = [[0; 1024]; 3];
    wires[1][0] = 1;
    wires[1][800] = 1;
    wires[2][300..600].fill(2);
    let set = wires.iter().map(|w| w.as_slice()).collect();
    let Index {
        directory,
        mut data,
        hashed,
    } = encode(&set).unwrap();
    assert!(hashed);
    let start = data.len() - wires.len() * 16;
    let mut foreign = wires[1];
    foreign[799] ^= 1;
    // Force one search range for every query, including the foreign wire.
    for wire in wires.iter().chain([&foreign]) {
        for digest in data[start..].chunks_exact_mut(16) {
            digest.copy_from_slice(&key(wire));
        }
        assert_eq!(
            contains::<true>(&directory, &data, wire),
            set.contains(wire.as_slice())
        );
    }
}
