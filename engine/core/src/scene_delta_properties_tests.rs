use super::*;

#[test]
fn adjacent_properties_keep_one_record_per_node() {
    let mut session = crate::CoreSession::new(1);
    let (a, b) = session
        .turn(|t| {
            let a = t.create_text("a")?;
            let b = t.create_text("b")?;
            t.set_role(a, Some(2))?;
            t.set_style_choice(a, 5, 7)?;
            t.set_role(a, Some(3))?;
            t.set_heading_level(b, 4)?;
            t.clear_heading_level(b)?;
            Ok((a, b))
        })
        .unwrap();
    let before = session.reader();
    let fields = before.get(a).unwrap().properties;
    assert_eq!(fields.role(), Some(3));
    assert_eq!(fields.style_choice(5), Some(7));
    assert!(!before.get(b).unwrap().properties.present());
    assert_eq!(
        session.properties.pool.as_ref().unwrap().allocated_slots(),
        1
    );

    let mut stale = a;
    stale.generation += 1;
    assert!(session
        .turn(|t| {
            t.set_role(a, None)?;
            t.clear_style_choice(a, 5)?;
            t.set_role(stale, Some(9))
        })
        .is_err());
    assert_eq!(session.reader().get(a).unwrap().properties, fields);
    session
        .turn(|t| {
            t.set_role(a, None)?;
            t.clear_style_choice(a, 5)?;
            t.set_heading_level(b, 2)
        })
        .unwrap();
    assert!(!session.reader().get(a).unwrap().properties.present());
    assert_eq!(
        session.reader().get(b).unwrap().properties.heading_level(),
        Some(2)
    );
    assert_eq!(before.get(a).unwrap().properties, fields);
}

#[test]
fn seeded_optional_sections_do_not_duplicate_empty_fields() {
    use PropertyWrite::*;
    let mut storage = PropertyStorage::default();
    let initial = Properties::default();
    let mut styled = storage.update(&initial, &Choice(7, 4)).unwrap();
    styled = storage.update(&styled, &ChoicePair(3, [2, 5])).unwrap();
    let both = storage.update(&styled, &Role(Some(9))).unwrap();
    assert_eq!(both.role(), Some(9));
    assert_eq!(both.style_choice(7), Some(4));
    let ordinary = storage.update(&both, &ClearChoice(7)).unwrap();
    let ordinary = storage.update(&ordinary, &ClearChoicePair(3)).unwrap();
    assert_eq!(ordinary, storage.update(&initial, &Role(Some(9))).unwrap());
    let reversed = storage.update(&ordinary, &ChoicePair(3, [2, 5])).unwrap();
    let reversed = storage.update(&reversed, &Choice(7, 4)).unwrap();
    assert_eq!(reversed, both);
    let mut bytes = Vec::new();
    both.encode(&mut bytes);
    assert_eq!(&bytes[..6], &[1, 128, 9, 0, 0, 0]);
    let cleared = storage.update(&both, &Role(None)).unwrap();
    assert_eq!(cleared, styled);
    for record in [&styled, &cleared] {
        let mut bytes = Vec::new();
        record.encode(&mut bytes);
        assert_eq!(bytes.len(), record.bytes());
        assert_eq!(&bytes[..2], &[0, 128]);
        assert_eq!(record.style_choice_pair(3), Some([2, 5]));
        assert!(record.0.as_ref().unwrap().read(|r| r.own().is_none()));
    }
    let cleared = storage.update(&cleared, &ClearChoicePair(3)).unwrap();
    assert_eq!(storage.update(&cleared, &ClearChoice(7)).unwrap(), initial);
}

/// A node that sets only a property with a field of its own holds no word for carried
/// columns: its record is its role, its level and its strings, and what the node
/// holds of a record is one pooled handle, as before a node could carry a column.
#[test]
fn a_field_record_holds_no_word_for_columns() {
    use core::mem::size_of;
    let own = size_of::<(Option<u32>, Option<u32>, Strings)>();
    assert_eq!(size_of::<Fields>(), own);
    assert_eq!(size_of::<Retained>(), own);
    #[cfg(target_pointer_width = "64")]
    assert_eq!(own, 40);
    assert_eq!(
        size_of::<Properties>(),
        size_of::<Option<Handle<Retained>>>()
    );
    // A session's storage is its pool alone, as before a node could carry a column,
    // and a staged write is no larger for the column it may be.
    assert_eq!(
        size_of::<PropertyStorage>(),
        size_of::<Option<Pool<Retained>>>()
    );
    let string = size_of::<(StringProperty, Option<Text>)>();
    assert!(size_of::<PropertyWrite>() <= string + size_of::<u64>());
}

#[test]
fn compact_strings_transition_empty_one_many_and_preserve_wire_order() {
    let mut session = crate::CoreSession::new(2);
    let node = session.turn(|t| t.create_text("row")).unwrap();
    let ordered = [
        (StringProperty::Placeholder, "hint"),
        (StringProperty::TestId, "row-1"),
        (StringProperty::Label, "Title"),
        (StringProperty::Href, "/docs"),
        (StringProperty::SemanticTag, "article"),
    ];
    session
        .turn(|t| {
            t.set_string_property(node, StringProperty::Label, "first")?;
            t.set_string_property(node, StringProperty::Label, "Title")
        })
        .unwrap();
    let one = session.reader().get(node).unwrap().properties;
    assert_eq!(
        one.owned(StringProperty::Label).unwrap().as_deref(),
        Some("Title")
    );
    let mut one_bytes = Vec::new();
    one.encode(&mut one_bytes);
    assert_eq!(one_bytes.len(), one.bytes());
    let expected_mask = 1u16 << (StringProperty::Label as u8 + 2);
    assert_eq!(&one_bytes[..2], &expected_mask.to_le_bytes());

    session
        .turn(|t| {
            for (kind, value) in ordered {
                t.set_string_property(node, kind, value)?;
            }
            Ok(())
        })
        .unwrap();
    let many = session.reader().get(node).unwrap().properties;
    for (kind, value) in ordered {
        assert_eq!(many.owned(kind).unwrap().as_deref(), Some(value));
    }
    let mut wire = Vec::new();
    many.encode(&mut wire);
    assert_eq!(wire.len(), many.bytes());
    let mut expected_wire = Vec::new();
    let mask = ordered
        .iter()
        .fold(0u16, |bits, (k, _)| bits | 1u16 << (*k as u8 + 2));
    expected_wire.extend(mask.to_le_bytes());
    for text in ["row-1", "article", "Title", "/docs", "hint"] {
        expected_wire.extend((text.len() as u32).to_le_bytes());
        expected_wire.extend_from_slice(text.as_bytes());
    }
    assert_eq!(wire, expected_wire);

    session
        .turn(|t| {
            t.clear_string_property(node, StringProperty::Placeholder)?;
            t.clear_string_property(node, StringProperty::TestId)?;
            t.clear_string_property(node, StringProperty::Href)
        })
        .unwrap();
    let two = session.reader().get(node).unwrap().properties;
    assert_eq!(
        two.owned(StringProperty::Label).unwrap().as_deref(),
        Some("Title")
    );
    assert_eq!(
        two.owned(StringProperty::SemanticTag).unwrap().as_deref(),
        Some("article")
    );
    assert!(!two.has_string(StringProperty::Href));

    session
        .turn(|t| t.clear_string_property(node, StringProperty::SemanticTag))
        .unwrap();
    let back_to_one = session.reader().get(node).unwrap().properties;
    assert_eq!(back_to_one, one);

    session
        .turn(|t| t.clear_string_property(node, StringProperty::Label))
        .unwrap();
    assert!(!session.reader().get(node).unwrap().properties.present());
}

#[test]
fn recent_properties_deduplicates_sixteen_archetypes_and_shares_parts_across_unique_labels() {
    let mut session = crate::CoreSession::new(3);
    let rows: Vec<Vec<crate::SlotId>> = session
        .turn(|t| {
            let mut out = Vec::new();
            for r in 0..8usize {
                let mut row = Vec::new();
                for k in 0..16u32 {
                    let s = t.create_text("cell")?;
                    if k == 0 {
                        t.set_string_property(
                            s,
                            StringProperty::Label,
                            &alloc::format!("row-{r}"),
                        )?;
                        t.set_style_choice(s, 2, 11)?;
                        t.set_style_choice(s, 7, 19)?;
                    } else {
                        t.set_role(s, Some(k))?;
                        t.set_style_choice(s, k as u16 + 1, k * 3 + 1)?;
                        if k % 2 == 0 {
                            t.set_style_choice_pair(s, k as u16 + 10, [k, k + 1])?;
                        }
                    }
                    row.push(s);
                }
                out.push(row);
            }
            Ok(out)
        })
        .unwrap();
    let reader = session.reader();
    for k in 1..16usize {
        let first = reader.get(rows[0][k]).unwrap().properties;
        for row in &rows[1..] {
            let other = reader.get(row[k]).unwrap().properties;
            assert!(
                first.identical(&other),
                "archetype {k} was not deduplicated across >8-slot turn"
            );
        }
    }
    let p0 = reader.get(rows[0][0]).unwrap().properties;
    let p1 = reader.get(rows[1][0]).unwrap().properties;
    assert!(!p0.identical(&p1));
    assert_eq!(p0.style_choice(2), Some(11));
    assert_eq!(p1.style_choice(7), Some(19));
    let part0 = p0.0.as_ref().unwrap().read(|r| r.parts()[0].clone());
    let part1 = p1.0.as_ref().unwrap().read(|r| r.parts()[0].clone());
    assert!(
        Rc::ptr_eq(&part0, &part1),
        "identical style parts should be shared"
    );
}
