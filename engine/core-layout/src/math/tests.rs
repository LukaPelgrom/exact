use super::*;

#[test]
fn rollback_yields_between_batches_of_math_readers_and_inline_lines() {
    let shaper = Rc::new(RefCell::new(DeterministicShaper::default()));
    let driver = with_math(driver_all_with_inline(shaper), |_, env, _, _| {
        Some(LengthValue::Px(env.viewport[0]))
    })
    .unwrap();
    let mut driver = (driver as Box<dyn core::any::Any>)
        .downcast::<CoreLayoutDriver>()
        .unwrap();
    let root = SlotId::initial(0);
    let mut style = ComputedStyle::default();
    let space = Constraints::new(300 * 64, 3000 * 64);
    driver.begin();
    driver
        .mount(root, None, LayoutKind::Container, &style, "", Some(space))
        .unwrap();
    style.width = StyleValue::Math(1);
    for i in 1..=96 {
        assert!(driver
            .mount(
                SlotId::initial(i),
                Some(root),
                LayoutKind::Text,
                &style,
                "text",
                None
            )
            .unwrap());
    }
    driver
        .flush_sync(&TextSource::default(), &mut |_| Ok(()))
        .unwrap();
    let records = |d: &CoreLayoutDriver| {
        d.math.as_ref().unwrap().nodes.len() + d.inline.as_ref().unwrap().lines.len()
    };
    let mut remaining = records(&driver);
    assert_eq!(remaining, 192);
    loop {
        let done = driver.rollback_step(&mut Budget::new(1)).is_some();
        let next = records(&driver);
        assert!(
            remaining - next <= 32,
            "restored {} records in one step",
            remaining - next
        );
        remaining = next;
        if done {
            break;
        }
    }
    assert_eq!(remaining, 0);
}

#[test]
fn scalar_eligibility_agrees_with_the_calculation_tree() {
    use MathOp::*;
    let doc = LayoutEnv::default();
    let env = MathEnv::from(&doc);
    let check = |ops: &[MathOp]| {
        let root = (ops.len() - 1) as u16;
        let calc = eval_calc(ops, root, &env);
        assert_eq!(
            scalar_check(ops, root).is_some(),
            calc.as_ref().is_some_and(|c| !c.reads_basis()),
            "{ops:?}"
        );
    };
    for len in [0, 1, 31, 32, 33, 62, 63, 64] {
        for op in [Sum(0, len), Product(0, len), Min(0, len), Max(0, len)] {
            let mut ops = vec![Px(1.); usize::from(len)];
            ops.push(op);
            check(&ops);
        }
    }
    for leaf in [Number(2.), Px(2.), Percent(10.)] {
        for op in [
            Sum(0, 2),
            Product(0, 2),
            Max(0, 2),
            Clamp(0, 1, 0),
            Clamp(u16::MAX, 0, 1),
        ] {
            check(&[Px(1.), leaf, op]);
        }
    }
    check(&[
        Px(1.),
        Px(2.),
        Invert(0),
        Product(1, 2),
        Number(1.),
        Sum(3, 2),
    ]);
}

#[test]
fn reusing_fixed_padding_drops_the_scroll_ports_safe_area_credit() {
    let mut driver = with_math(driver_all_without_inline(), |_, env, signed, intern| {
        eval_ops(&[MathOp::EnvInset(0)], 0, env, signed, intern)
    })
    .unwrap();
    let slot = SlotId::initial;
    let port = slot(1);
    let mut fixed = ComputedStyle::default();
    fixed.padding[0] = StyleValue::Length(640);
    let mut inset = fixed.clone();
    inset.padding[0] = StyleValue::Math(1);
    let space = Constraints::new(6400, 6400);
    let source = TextSource::default();
    driver.begin();
    driver.set_insets([640, 0, 0, 0]).unwrap();
    driver
        .mount(port, None, LayoutKind::Scroll, &inset, "", Some(space))
        .unwrap();
    driver.flush_sync(&source, &mut |_| Ok(())).unwrap();
    while !driver.commit() {}
    let before = driver.scroll_padding(port);
    assert_eq!(before.1[0], Some(640));

    driver.begin();
    driver
        .mount(slot(2), None, LayoutKind::Scroll, &fixed, "", Some(space))
        .unwrap();
    for i in 3..=20 {
        let mut row = ComputedStyle::default();
        row.height = StyleValue::Length(i as i32 * 64);
        driver
            .mount(
                slot(i),
                Some(slot(2)),
                LayoutKind::Container,
                &row,
                "",
                None,
            )
            .unwrap();
    }
    driver.set_style(port, &fixed).unwrap();
    driver.flush_sync(&source, &mut |_| Ok(())).unwrap();
    assert_eq!(driver.scroll_padding(port), (before.0, [None; 4]));
    while driver.rollback().is_none() {}
    assert_eq!(driver.scroll_padding(port), before);

    driver.begin();
    driver.set_insets([320, 0, 0, 0]).unwrap();
    driver.flush_sync(&source, &mut |_| Ok(())).unwrap();
    assert_eq!(driver.scroll_padding(port).1[0], Some(320));
    while !driver.commit() {}
}

#[test]
fn undefined_clamp_tracks_the_same_sources_as_the_calculation_tree() {
    use MathOp::*;
    let ops = [EnvInset(0), Px(1.), Segment(0, 1, 0), Clamp(0, 1, 2)];
    let doc = LayoutEnv::default();
    let reads = Cell::new(InsetReads::default());
    let env = MathEnv {
        read: Some(&reads),
        ..MathEnv::from(&doc)
    };
    assert!(eval_calc(&ops, 3, &env).is_none());
    let expected = reads.take().window;
    assert_eq!(expected, 1);
    assert!(eval_ops(&ops, 3, env, false, &mut |_| unreachable!()).is_none());
    assert_eq!(reads.get().window, expected);
}

#[test]
fn restyling_a_table_keeps_its_tracks_and_placed_parts() {
    let mut driver = with_math(driver_all_without_inline(), |_, env, _, _| {
        Some(LengthValue::Px(env.viewport[0] / 10.))
    })
    .unwrap();
    let [table, caption, row, cell] = [1, 2, 3, 4].map(SlotId::initial);
    let mut owner = ComputedStyle::default();
    owner.width = StyleValue::Length(200 * 64);
    owner.padding[3] = StyleValue::Math(1);
    let mut label = ComputedStyle::default();
    label.height = StyleValue::Length(20 * 64);
    let mut data = ComputedStyle::default();
    data.height = StyleValue::Math(1);
    let space = |w| Constraints::new(w * 64, 400 * 64);
    let mut frames = [Rect::default(); 5];
    driver.begin();
    for (id, parent, kind, style) in [
        (table, None, LayoutKind::Table, &owner),
        (caption, Some(table), LayoutKind::TableCaption, &label),
        (
            row,
            Some(table),
            LayoutKind::TableRow,
            &ComputedStyle::default(),
        ),
        (cell, Some(row), LayoutKind::TableCell, &data),
    ] {
        while !driver
            .mount(
                id,
                parent,
                kind,
                style,
                "",
                parent.is_none().then_some(space(300)),
            )
            .unwrap()
        {}
    }
    for (turn, width) in [300, 300, 400, 300].into_iter().enumerate() {
        if turn != 0 {
            driver.begin();
        }
        if turn == 1 {
            driver.set_covered(table, true).unwrap();
            driver.set_covered(table, false).unwrap();
        }
        driver.constrain_root(table, space(width)).unwrap();
        driver
            .flush_sync(&TextSource::default(), &mut |delta| {
                frames[delta.id.slot as usize] = delta.rect;
                Ok(())
            })
            .unwrap();
        while !driver.commit() {}
        assert_eq!(
            [frames[2].x, frames[2].width, frames[3].x, frames[3].height],
            [0, 200, width / 10 + 2, width / 10].map(|v| v * 64)
        );
    }
}
