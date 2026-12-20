use super::*;

pub(crate) fn block(filter: &mut [u8; FILTER]) -> (Vec<u8>, Entry<'_>) {
    let mut bytes = Vec::new();
    for key in [b'a', b'b'] {
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&(POINTER_FLAG | POINTER as u32).to_le_bytes());
        bytes.push(key);
        mark(filter, hashed(&[key], None));
        bytes.extend_from_slice(&[0; POINTER]);
    }
    let sum = checksum(&[&bytes]);
    bytes.extend_from_slice(&sum.to_le_bytes());
    let entry = Entry {
        first: b"a",
        offset: HEADER,
        length: bytes.len() as u32,
        sum,
        filter,
    };
    (bytes, entry)
}

#[test]
fn a_pointer_hit_requires_the_current_leaf_sum_filter_key_length_and_fences() {
    let mut filter = [0; FILTER];
    let (bytes, entry) = block(&mut filter);
    let rows = PointerRows::checked(&entry, &bytes).unwrap();
    let mut run = run();
    let next = Some(b"c".as_slice());
    let sum = Entry {
        sum: entry.sum ^ 1,
        ..entry
    };
    let filter = Entry {
        filter: &[0; FILTER],
        ..entry
    };
    let first = Entry {
        first: b"b",
        ..entry
    };
    let accepted = [
        rows.matches(&bytes, &run, &entry, next),
        rows.matches(&bytes, &run, &sum, next),
        rows.matches(&bytes, &run, &filter, next),
        rows.matches(&bytes, &run, &first, next),
        rows.matches(&bytes, &run, &entry, Some(b"b")),
    ];
    run.max_key = 0;
    assert_eq!(
        (accepted, rows.matches(&bytes, &run, &entry, next)),
        ([true, false, false, false, false], false),
        "valid leaf, changed sum, changed filter, changed first key, overlapping next key, shortened maximum key"
    );
}

pub(crate) fn run() -> Run {
    Run::new(
        File {
            number: 1,
            length: 4096,
            checksum: 0,
        },
        (1, 1, 0, 2),
        128,
        Page::from_entries(&[], 128, LIFT + 1),
        0,
    )
}

pub(crate) fn wrong_sum<'a>(entry: &Entry<'a>) -> Entry<'a> {
    Entry {
        sum: entry.sum ^ 1,
        ..*entry
    }
}

pub(crate) fn shorter<'a>(entry: &Entry<'a>) -> Entry<'a> {
    Entry {
        length: entry.length - 1,
        ..*entry
    }
}

#[test]
fn the_layout_accounts_for_every_byte_and_every_rows_kind() {
    let mut filter = [0; FILTER];
    let (bytes, entry) = block(&mut filter);
    let stride = ENTRY_HEADER + 1 + POINTER;
    for data in [
        Vec::new(),
        bytes[..ENTRY_HEADER - 1].to_vec(),
        {
            // The final inline row is shorter than one pointer row.
            let mut rows = bytes[..stride].to_vec();
            rows.extend_from_slice(&[1, 0, 1, 0, 0, 0, b'b', 42]);
            rows
        },
        {
            // The inline rows have the same encoded width as pointer rows.
            let mut rows = bytes[..2 * stride].to_vec();
            for row in rows.chunks_exact_mut(stride) {
                row[2..6].copy_from_slice(&(POINTER as u32).to_le_bytes());
            }
            rows
        },
    ] {
        let mut encoded = data;
        let sum = checksum(&[&encoded]);
        encoded.extend_from_slice(&sum.to_le_bytes());
        let leaf = Entry {
            sum,
            length: encoded.len() as u32,
            ..entry
        };
        assert!(PointerRows::checked(&leaf, &encoded).is_none());
    }
}

#[test]
fn a_bounded_pointer_block_positions_one_interval_and_knows_its_trailing_edge() {
    let mut filter = [0; FILTER];
    let (bytes, entry) = block(&mut filter);
    let rows = PointerRows::checked(&entry, &bytes).unwrap();
    use Bound::{Excluded, Included, Unbounded};
    for (reverse, lo, hi, expected, terminal) in [
        (
            false,
            Included(&b"a"[..]),
            Excluded(&b"b"[..]),
            Some(&b"a"[..]),
            true,
        ),
        (
            true,
            Excluded(&b"a"[..]),
            Included(&b"b"[..]),
            Some(&b"b"[..]),
            true,
        ),
        (
            false,
            Included(&b"b"[..]),
            Included(&b"b"[..]),
            Some(&b"b"[..]),
            false,
        ),
        (
            true,
            Included(&b"a"[..]),
            Included(&b"a"[..]),
            Some(&b"a"[..]),
            false,
        ),
        (true, Excluded(&b"b"[..]), Unbounded, None, true),
        (false, Excluded(&b"b"[..]), Included(&b"c"[..]), None, false),
        (true, Unbounded, Excluded(&b"a"[..]), None, false),
        (false, Unbounded, Excluded(&b"a"[..]), None, true),
    ] {
        let mut cursor = Cursor::new(reverse, true, [None, None], 0);
        assert_eq!(cursor.limit_block((lo, hi)), 0);
        rows.load(&bytes, &mut cursor.data);
        cursor.index = Some(usize::from(reverse));
        assert_eq!(
            cursor.limit_block((lo, hi)),
            usize::from(expected.is_some())
        );
        assert_eq!(cursor.entry().map(|(key, _)| key), expected);
        cursor.finish_block();
        assert_eq!(cursor.entry(), None);
        assert_eq!(!cursor.lacks(), terminal);
    }
}

#[test]
fn page_offsets_fit_the_cached_bytes_and_find_each_separator() {
    let mut entries = Vec::new();
    for key in 1..=215u8 {
        entries.extend_from_slice(&1u16.to_le_bytes());
        entries.extend_from_slice(&u64::from(key).to_le_bytes());
        entries.extend_from_slice(&4096u32.to_le_bytes());
        entries.extend_from_slice(&42u32.to_le_bytes());
        entries.push(key);
    }
    let page = Page::from_entries(&entries, 0, 2);
    assert_eq!(page.data.len(), entries.len());
    assert_eq!(find(&page, Seek::Key(&[0])), None);
    for index in 0..215 {
        let key = index as u8 + 1;
        let item = page.entry_at(index).unwrap();
        assert_eq!((item.first, item.offset), (&[key][..], u64::from(key)));
        assert_eq!(find(&page, Seek::Key(&[key, 0])), Some(index));
        assert_eq!(beside(&page, index, true), index.checked_sub(1));
    }
    assert_eq!(beside(&page, 214, false), None);
}
