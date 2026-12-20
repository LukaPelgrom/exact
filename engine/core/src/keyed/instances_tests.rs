use super::*;
use alloc::{format, string::ToString, vec};

fn site(map: &mut Instances<u32>, key: &str) {
    map.bind(key.into(), 0, &Context::default());
}

#[test]
fn staged_fields_keep_the_rendered_entries() {
    let mut live = Instances::default();
    let mut render = Instances::default();
    for slot in 0..64 {
        live.set_fields(SlotId::initial(slot), vec![(Field::Role, Some(slot))]);
    }
    for slot in 32..96 {
        render.set_fields(SlotId::initial(slot), vec![(Field::Role, Some(slot + 100))]);
    }
    let old = SlotId::initial(7);
    let fresh = SlotId {
        generation: 1,
        ..old
    };
    let updated = SlotId::initial(35);
    render.set_fields(fresh, vec![(Field::Role, Some(107))]);
    let staged = live.staged(&[], &[old, updated], render.clone());
    assert!(staged.fields(old).is_empty());
    assert_eq!(live.fields(old)[0].1, Some(7));
    assert_eq!(live.fields(updated)[0].1, Some(35));
    assert_eq!(staged.fields(fresh)[0].1, Some(107));
    assert_eq!(staged.fields(updated)[0].1, Some(135));
    for (key, entry) in render.fields.iter() {
        assert!(core::ptr::eq(staged.fields.get(key).unwrap(), entry));
    }
}

/// A patch removes what a replaced prefix holds, a path separator apart, but for what
/// the render holds, and keeps keys that only share the prefix's text.
#[test]
fn a_patch_replaces_under_its_prefixes_only() {
    let mut live = Instances::default();
    for key in [
        "/0:3:a/b",
        "/0:3:a/b/1",
        "/0:3:a/b/1/0:2:k1/0",
        "/0:3:a/bc",
        "/0/2",
    ] {
        site(&mut live, key);
    }
    let mut render = Instances::default();
    site(&mut render, "/0:3:a/b/1");
    let before = live.clone();
    live.patch(&["/0:3:a/b".into()], &[], render);
    let held: Vec<_> = live.sites.keys().map(|k| format!("{k}")).collect();
    assert_eq!(held, ["/0/2", "/0:3:a/b/1", "/0:3:a/bc"]);
    assert_eq!(
        before.sites.len(),
        5,
        "the instances a patch began from stand"
    );
}

/// Cost law: staging one occurrence's render over n held occurrences copies at most
/// 2·(1.45 log2 n + 2) index nodes, at 1,000 and at 8,000 occurrences, and shares
/// every other. The seed stages by copying every entry, and the same check refuses it.
#[test]
fn staging_one_occurrence_copies_only_its_paths() {
    for seed in [false, true] {
        let mut refused = 0;
        for n in [1_000usize, 8_000] {
            let mut live = Instances::<u32>::default();
            for i in 0..n {
                site(&mut live, &format!("/0:{}:{i}/0", i.to_string().len()));
            }
            let id = (n / 2).to_string();
            let key = format!("/0:{}:{id}/0", id.len());
            let mut render = Instances::default();
            site(&mut render, &key);
            let replaced = vec![format!("/0:{}:{id}", id.len())];
            let next = if seed {
                let mut copied = Instances::default();
                for (k, v) in live.sites.iter() {
                    copied.sites.insert(Rc::from(&**k), v.clone());
                }
                copied.patch(&replaced, &[], render);
                copied
            } else {
                live.staged(&replaced, &[], render)
            };
            let log = usize::BITS - n.leading_zeros();
            let bound = 2 * (log as usize * 3 / 2 + 2);
            if next.copied_from(&live) > bound {
                refused += 1;
            }
            assert_eq!(next.sites.len(), n);
        }
        assert_eq!(refused, if seed { 2 } else { 0 }, "seed={seed}");
    }
}

#[test]
fn patches_share_the_local_address_and_preserve_other_sites() {
    let mut live = Instances::<u32>::default();
    let writes = LocalWrites::new();
    let root = Context::default();
    let address = "/0:1:a/2";
    for i in 0..7 {
        let key = format!("/0:1:a/{i}");
        let ctx = live
            .enter(
                &Instances::default(),
                &writes,
                &root,
                key.clone(),
                None,
                i,
                || Ok::<_, ()>(BTreeMap::from([(0, i as u32)])),
            )
            .unwrap();
        live.bind(key, i as u32, &ctx);
    }
    site(&mut live, "/0:1:b/0");
    live.make("/0:1:tab".into());

    let mut render = Instances::default();
    let ctx = render
        .enter(&live, &writes, &root, address.into(), None, 0, || {
            Err("reinitialized a retained local")
        })
        .unwrap();
    render.bind(address.into(), 2, &ctx);
    let next = live.staged(&["/0:1:a".into(), "/0:1:b".into()], &[], render);
    let (key, _) = next.frames.get_key_value(address).unwrap();
    let (owner, value) = next.site(address).unwrap().1.owner_slot(0).unwrap();
    assert_eq!((owner, *value), (address, 2));
    assert!(
        core::ptr::eq(owner, &**key),
        "frame still holds a second address"
    );
    assert_eq!(next.sites.len(), 1);
    assert_eq!(next.frames.len(), 2);
    assert!(next.made("/0:1:tab"));
    assert_eq!(live.sites.len(), 8);

    let retained = live.frames.get(address).unwrap().locals.as_ref().unwrap();
    let current = next.frames.get(address).unwrap().locals.as_ref().unwrap();
    assert!(Rc::ptr_eq(retained, current));
    let writes = LocalWrites::from([(address.into(), BTreeMap::from([(0, 42)]))]);
    let (_, updated) = next
        .locals(address.into(), &writes, || Err("lost local"))
        .unwrap();
    let updated = updated.unwrap();
    assert_eq!(updated.len(), 1);
    assert_eq!(*updated[0].1.value.borrow(), 42);
    assert_eq!(*retained[0].1.value.borrow(), 2);
}

#[test]
fn patch_handles_partially_empty_target_tables() {
    let ctx = Context::default();
    let mut base = Instances::<u32>::default();
    base.make("/0/panel".into());
    let mut render = Instances::<u32>::default();
    for i in 0..8u32 {
        render.bind(format!("/0/row/{i}"), i, &ctx);
    }
    let next = base.staged(&[], &[], render.clone());
    assert_eq!(next.sites.copied_from(&render.sites), 0);
    assert!(next.made("/0/panel"));
    assert_eq!(next.sites.len(), 8);
    for i in 0..8u32 {
        assert_eq!(next.site(&format!("/0/row/{i}")).map(|(v, _)| *v), Some(i));
    }

    let mut base2 = Instances::<u32>::default();
    site(&mut base2, "/0/keep/0");
    let mut render2 = Instances::<u32>::default();
    render2.make("/0/fresh".into());
    let next2 = base2.staged(&[], &[], render2.clone());
    assert_eq!(next2.frames.copied_from(&render2.frames), 0);
    assert!(next2.made("/0/fresh"));
    assert_eq!(next2.sites.len(), 1);
}
