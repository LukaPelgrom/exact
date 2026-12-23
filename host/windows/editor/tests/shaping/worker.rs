include!("../../src/tsf/prepare.rs");

use windows::Win32::UI::WindowsAndMessaging::HWND_MESSAGE;

#[test]
fn seeded_undo_during_cancellation_requires_a_new_reply() -> Result<()> {
    let factory: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
    let format = Format::plain(super::field_format(&factory)?);
    let text = Rope::from_str("A");
    let key = Key {
        revision: 1,
        dpi: 96,
        font_epoch: 1,
        wrap_width: Some(406.),
    };

    // Hold the reply until the window has withdrawn the first request.
    let pending = Preparation::new(HWND_MESSAGE);
    let (request, jobs) = channel();
    let (reply, replies) = channel();
    pending.worker.replace(Some(Worker {
        request,
        replies,
        thread: thread::spawn(|| {}),
        busy: None,
        ready: Vec::new(),
    }));
    let request = |key, number, text: &Rope| Request {
        key,
        number,
        text: text.clone(),
        format: format.clone(),
        effects: None,
    };
    let submit = |revision| {
        let key = Key { revision, ..key };
        pending.requested.set(Some(key));
        pending.paragraph(request(key, 0, &text), &factory, Some((7, &text)))
    };
    assert_eq!(submit(1).unwrap_err().code(), TS_E_NOLAYOUT);
    let (job, stop) = jobs.try_recv().unwrap();
    {
        let mut slot = pending.worker.borrow_mut();
        let worker = slot.as_mut().unwrap();
        let edited = Key { revision: 2, ..key };
        worker.collect(Some(&request(edited, 1, &Rope::from_str("B"))))?;
        assert!(!stop.load(Relaxed), "discarded a potential neighbor");
        worker.collect(Some(&request(edited, 0, &Rope::from_str("B"))))?;
        assert!(stop.load(Relaxed), "continued a superseded edit");
    }
    let aborted = job.shape(&factory, Some(&stop));
    assert_eq!(aborted.as_ref().unwrap_err().code(), E_ABORT);
    reply.send(aborted).unwrap();
    assert_eq!(submit(3).unwrap_err().code(), TS_E_NOLAYOUT);
    // Even a successful reply may have crossed a cancellation.
    let (late, _) = jobs.try_recv().unwrap();
    let complete = late.shape(&factory, None)?;
    pending.finished()?;
    reply.send(Ok(complete)).unwrap();
    assert_eq!(submit(3).unwrap_err().code(), TS_E_NOLAYOUT);
    let (new, active) = jobs.try_recv().unwrap();
    assert!(!active.load(Relaxed));
    reply.send(new.shape(&factory, Some(&active))).unwrap();
    assert!(submit(3)?.1 > 0.);
    pending.finished()?;

    // Five visible rows and two margins. A distant jump to identical
    // text can still use the reply. Another distant target cannot.
    assert_eq!(submit(4).unwrap_err().code(), TS_E_NOLAYOUT);
    let (held, stop) = jobs.try_recv().unwrap();
    let key = Key { revision: 4, ..key };
    let rows = Rope::from_str("A\n\n\n\n\n\n\nB\nB\nA");
    let visit = |number, current| {
        let waiting = pending.paragraph(request(key, number, current), &factory, Some((7, &rows)));
        assert_eq!(waiting.unwrap_err().code(), TS_E_NOLAYOUT);
        assert!(jobs.try_recv().is_err());
    };
    let other = Rope::from_str("B");
    visit(7, &other);
    assert!(!stop.load(Relaxed));
    visit(9, &text);
    assert!(!stop.load(Relaxed));
    visit(8, &other);
    assert!(stop.load(Relaxed), "distant layout held up the new target");
    reply.send(held.shape(&factory, None)).unwrap();

    // An error from a live job must still reach the caller.
    assert_eq!(submit(4).unwrap_err().code(), TS_E_NOLAYOUT);
    jobs.try_recv().unwrap();
    reply.send(Err(E_ABORT.into())).unwrap();
    assert_eq!(submit(4).unwrap_err().code(), E_ABORT);

    // Split an unpainted paragraph. A different paragraph number
    // alone cannot make the original a neighbor of either half.
    let original = Rope::from_str("東京abcdef");
    let tail = Rope::from_str("abcdef");
    let submit_at = |revision, number, text: &Rope, document: &Rope, span| {
        let key = Key { revision, ..key };
        pending.requested.set(Some(key));
        let wait = pending.paragraph(request(key, number, text), &factory, Some((span, document)));
        assert_eq!(wait.unwrap_err().code(), TS_E_NOLAYOUT);
    };
    let start =
        |revision, n, text: &Rope, document: &Rope| submit_at(revision, n, text, document, 7);
    start(5, 0, &original, &original);
    let (held, stop) = jobs.try_recv().unwrap();
    for (revision, document, number, cancel) in [
        (6, "東京abcdef\r\nabcdef", 1, false),
        (7, "\nabcdef\n\n\n\n\n\n\n東京abcdef", 1, false),
        (8, "東京\nabcdef", 1, true),
    ] {
        start(revision, number, &tail, &Rope::from_str(document));
        assert_eq!(stop.load(Relaxed), cancel, "{document:?}");
        assert!(jobs.try_recv().is_err());
    }
    reply.send(held.shape(&factory, None)).unwrap();
    start(9, 0, &original, &original);
    let (retry, stop) = jobs.try_recv().unwrap();
    assert!(!stop.load(Relaxed));
    // The original exists, but one row beyond the margin.
    start(
        10,
        8,
        &tail,
        &Rope::from_str("東京abcdef\n\n\n\n\n\n\n\nabcdef"),
    );
    assert!(stop.load(Relaxed));
    reply.send(retry.shape(&factory, Some(&stop))).unwrap();
    pending.finished()?;

    // Several shorter lines can add up to more than the original.
    // The pending layout must fit a single neighbor.
    start(11, 0, &original, &original);
    let (measuring, stop) = jobs.try_recv().unwrap();
    for (revision, document, cancel) in [
        (12, "東京\nabcdef\n東京abcdef", false),
        (13, "東京\nabcdef\n東京abcdef\n", false),
        (14, "東京\nabcdef\n東京abcdef\r\n", false),
        (15, "東京\nabcdef\nabc\nabc\nabc", true),
    ] {
        start(revision, 1, &tail, &Rope::from_str(document));
        assert_eq!(stop.load(Relaxed), cancel, "{document:?}");
        assert!(jobs.try_recv().is_err());
    }
    reply.send(measuring.shape(&factory, None)).unwrap();
    start(16, 0, &original, &original);
    let (fresh, stop) = jobs.try_recv().unwrap();
    reply.send(fresh.shape(&factory, Some(&stop))).unwrap();
    pending.finished()?;

    // An unbounded jump keeps the aggregate check for large ranges.
    start(17, 0, &original, &original);
    let (_, stop) = jobs.try_recv().unwrap();
    for (revision, lines) in [(18, 65), (19, 64)] {
        let document = Rope::from_str(&format!("東京\nabcdef\n{}", "abc\n".repeat(lines - 3)));
        assert_eq!(document.len_lines(), lines);
        submit_at(revision, 1, &tail, &document, usize::MAX);
        assert_eq!(stop.load(Relaxed), lines == 64);
    }
    Ok(())
}

#[test]
fn seeded_decorated_worker_keeps_native_font_runs() -> Result<()> {
    use super::suffix::{caret, draws, format, rows};
    use windows_core::Interface;

    let factory: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
    let format = Format::plain(format(&factory, 1.)?);
    let target = exact_windows_editor::tsf::Line::software_target()?;
    let brush = unsafe { target.CreateSolidColorBrush(&Default::default(), None)? };
    let stop = Arc::new(AtomicBool::new(false));
    for (pattern, copies) in [
        ("Latin עברית كتب ", 1024),
        ("東京🦊大阪👩‍💻", 192),
        ("東京の電車と駅 ", 256),
    ] {
        let units = |s: &str| s.encode_utf16().collect::<Vec<_>>();
        let text = units(&pattern.repeat(copies));
        let n = units(pattern).len();
        let styles = [
            Decoration {
                range: 0..n,
                bold: true,
                ..Default::default()
            },
            Decoration {
                range: n..2 * n,
                italic: true,
                ..Default::default()
            },
            Decoration {
                range: text.len() - n..text.len(),
                bold: true,
                ..Default::default()
            },
        ];
        let effects = Some(Arc::from(styles.map(|span| (span, brush.clone()))));
        let shape = |interactive| {
            layout(
                &factory,
                &format,
                406.,
                &text,
                effects.clone(),
                interactive,
                interactive.then_some(&stop),
            )
        };
        let (native, ..) = shape(false)?;
        let (fast, ..) = shape(true)?;
        unsafe { fast.cast::<IDWriteTextLayout2>()?.GetFontFallback() }
            .expect("missing worker fallback for decorated text");
        assert_eq!(rows(&fast)?, rows(&native)?);
        assert_eq!(draws(&fast, 0, 0.)?, draws(&native, 0, 0.)?);
        for at in 0..=text.len() {
            for trailing in [true, false] {
                assert_eq!(
                    caret(&fast, at, trailing, 0, 0.)?,
                    caret(&native, at, trailing, 0, 0.)?,
                    "{pattern} at {at}, trailing {trailing}"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn seeded_shared_paragraph_still_checks_its_styles() -> Result<()> {
    let factory: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
    let target = exact_windows_editor::tsf::Line::software_target()?;
    let brush = unsafe { target.CreateSolidColorBrush(&Default::default(), None)? };
    let source = Rope::from_str(&"Latin עברית كتب ".repeat(4096));
    let request = Request {
        key: Key {
            revision: 1,
            dpi: 96,
            font_epoch: 1,
            wrap_width: Some(406.),
        },
        number: 0,
        text: source.line(0).into(),
        format: Format::plain(super::field_format(&factory)?),
        effects: None,
    };
    let mut next = request.clone();
    next.text = source.line(0).into();
    assert!(request.text.is_instance(&next.text));
    assert!(request.matches(&next));
    next.effects = Some(Arc::from([(
        Decoration {
            range: 0..5,
            bold: true,
            ..Default::default()
        },
        brush,
    )]));
    assert!(!request.matches(&next));
    next.effects = None;
    next.text = Rope::from_str(&source.to_string());
    assert!(!request.text.is_instance(&next.text));
    assert!(request.matches(&next));
    let last = next.text.len_chars() - 1;
    next.text.remove(last..);
    next.text.insert(last, "X");
    assert!(!request.matches(&next));
    Ok(())
}
