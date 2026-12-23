//! Additional laws over the same world, with recording enabled for the replay oracle.
use super::*;
use interim::Interim;
use std::fmt::Write;

fn recording() -> Interim {
    let mut w = Interim::new("{}").unwrap();
    w.tape = Some(vec![]);
    w.shaders(Format::Rgba8Unorm, 1, &mut |_| Ok(())).unwrap();
    w.view(facts()).unwrap();
    w
}
fn read(w: &mut Interim, began: u64, target: u64) -> FrameAnswer {
    w.frame(
        clock(began, target, P),
        &mut Frame {
            commands: vec![],
            bytes: vec![],
        },
    )
    .unwrap()
}
fn post(w: &mut Interim, s: u64, text: &str) {
    w.admit(Input::Post {
        at: HostTime(s),
        text,
    })
    .unwrap();
}

#[test]
fn zero_two_and_four_tick_frames_acknowledge_the_host_fifo() {
    let mut h = Host::new();

    h.frame(clock(0, 0, P)).unwrap();
    h.presented(h.drawable.unwrap(), HostTime(0));
    for (target, arrivals, expected, clamped) in [
        (P / 4, vec![4 * P, 1], 0, 0),
        (P / 2, vec![P], 0, 0),
        (2 * P, vec![0], 4, 1),
        (6 * P, vec![7 * P, 2 * P, 2 * P + 1], 3, 1),
        (7 * P, vec![], 0, 0),
    ] {
        for s in arrivals {
            h.post(s, "set 5").unwrap();
        }
        let (a, frame) = h.frame(clock(target, target, P)).unwrap();
        if target == 2 * P {
            assert_eq!(
                quad(&frame).0,
                8 + 20 + 5,
                "this frame shows the admitted command"
            );
        }
        let count = a.inputs.admitted;
        assert_eq!((count, a.inputs.clamped), (expected, clamped), "FIFO count");
        let shown = HostTime(target + 1);
        h.presented(h.drawable.unwrap(), shown);
        let presented = std::mem::take(&mut h.measurements);
        if target == 2 * P {
            assert_eq!(
                presented,
                vec![
                    (HostTime(4 * P), shown),
                    (HostTime(1), shown),
                    (HostTime(P), shown),
                    (HostTime(0), shown)
                ]
            );
        }
    }
    assert!(h.stamps.accepted.is_empty());
}

#[test]
fn every_queued_stamp_is_recorded_once_in_its_interval() {
    // 62 stamps from zero through one tenth of a period in the future, plus two ties.
    let stamps: Vec<_> = (0..=61u64).rev().chain([30, 30]).collect();
    for k in 0..=4u64 {
        let mut w = recording();
        let began = 6 * P;
        read(&mut w, began, began);
        for (id, s) in stamps.iter().enumerate() {
            post(&mut w, s * P / 10, &format!("set {id}"));
        }
        let a = read(&mut w, began, began + k * P);
        if k == 0 {
            assert_eq!(a.inputs, Counts::default());
            assert!(w.tape.as_ref().unwrap().is_empty());
        }
        let played = if k == 0 { 4 } else { k };
        let counts = if k == 0 {
            read(&mut w, began, began + played * P).inputs
        } else {
            a.inputs
        };
        let mut expected = vec![vec![]; played as usize];
        let mut clamped = 0;
        for s in 0..=61 {
            let ids: Vec<_> = stamps
                .iter()
                .enumerate()
                .filter(|(_, stamp)| **stamp == s)
                .map(|(id, _)| id)
                .collect();
            let offset = (1..=played).rev().find(|j| s > 60 - (played - j + 1) * 10);
            if offset.is_none() {
                clamped += ids.len();
            }
            expected[offset.unwrap_or(1) as usize - 1].extend(ids);
        }
        let actual: Vec<Vec<usize>> = w
            .tape
            .as_ref()
            .unwrap()
            .iter()
            .map(|tick| {
                tick.inputs
                    .iter()
                    .map(|m| {
                        let Message::Post(s) = m else {
                            panic!("recorded another input")
                        };
                        s.strip_prefix("set ").unwrap().parse().unwrap()
                    })
                    .collect()
            })
            .collect();
        assert_eq!(actual, expected, "recorded intervals");
        assert_eq!(
            counts,
            Counts {
                admitted: 64,
                clamped
            }
        );
        assert_eq!(
            read(&mut w, began, began + (played + 1) * P).inputs,
            Counts::default()
        );
    }
}

row!(
    replay_of_ticks_needs_no_clock_or_stamps,
    seeded_replay_drops_a_tick,
    "stamp-free replay",
    |bad| {
        let mut live = recording();
        let mut replay = live.play.clone();
        read(&mut live, 0, 0);
        live.admit(Input::Device {
            at: HostTime(P),
            event: E::Key {
                code: 32,
                down: true,
            },
        })
        .unwrap();
        post(&mut live, 2 * P, "\u{1}origin:wake\u{1}set 20");
        read(&mut live, 4 * P, 4 * P);
        // A pending down keeps its recorded event across interruption but cannot reacquire the key.
        live.admit(Input::Device {
            at: HostTime(4 * P),
            event: E::Key {
                code: 32,
                down: true,
            },
        })
        .unwrap();
        live.state(Event::Hide, WallTime(5 * P)).unwrap();
        live.state(Event::Interrupt, WallTime(6 * P)).unwrap();
        live.state(Event::Show, WallTime(7 * P)).unwrap();
        live.state(Event::Restore, WallTime(9 * P)).unwrap();
        read(&mut live, 9 * P, 9 * P);
        read(&mut live, 11 * P, 11 * P);
        let tape = live.tape.as_ref().unwrap();
        assert_eq!(
            tape.iter().filter_map(|t| t.away).collect::<Vec<_>>(),
            [4 * P]
        );
        assert!(matches!(
            &tape[4].inputs[..],
            [Message::Device {
                event: E::Key { down: true, .. },
                released: true
            }]
        ));
        assert!(
            matches!(&tape[1].inputs[..], [Message::Post(s)] if &**s=="\u{1}origin:wake\u{1}set 20")
        );
        for tick in tape.iter().skip(usize::from(bad)) {
            tick.replay(&mut replay);
        }
        assert_eq!(replay, live.play, "stamp-free replay");
    }
);

row!(
    a_refused_envelope_survives_every_later_save,
    seeded_unreadable_envelope_overwritten,
    "original save kept aside",
    |bad| {
        let original = b"Q9\0kept";
        let mut h = Host::mount("{}", Some(original), Format::Rgba8Unorm).unwrap();
        assert_eq!(text(&mut h), "{}");
        h.frame(clock(0, 0, P)).unwrap();
        if bad {
            h.fault = Some(Fault::LoseQuarantine);
        }
        for i in 1..=3 {
            h.post(i * P, &format!("set {i}")).unwrap();
            h.frame(clock(i * P, i * P, P)).unwrap();
            let current = h.checkpoint(WallTime(0));
            assert_eq!(
                h.aside.as_deref(),
                Some(&original[..]),
                "original save kept aside"
            );
            let mut restored = Host::mount("{}", Some(&current), Format::Rgba8Unorm).unwrap();
            assert_eq!(restored.aside, None);
            assert_eq!(text(&mut restored), value(i as i32));
            let mut invalid = current;
            invalid[21] = 255;
            assert_eq!(
                Host::mount("{}", Some(&invalid), Format::Rgba8Unorm)
                    .unwrap()
                    .aside,
                Some(invalid)
            );
        }
    }
);

#[test]
fn record_accepts_the_exact_byte_limit_and_rejects_growth_atomically() {
    let mut r = Record::<usize>::default();
    let mut out = String::new();
    let chunk = "x".repeat(1024);
    let json = |out: &mut dyn Write, n: usize| {
        out.write_str(r#"{"label":""#)?;
        let length = n - 12;
        for _ in 0..length / 1024 {
            out.write_str(&chunk)?;
        }
        out.write_str(&chunk[..length % 1024])?;
        out.write_str(r#""}"#)
    };
    assert_eq!(
        r.write(1, "label", &mut out, |w| json(w, MAX_RECORD_BYTES))
            .unwrap(),
        Some(1)
    );
    let refused = r.write(2, "label", &mut out, |w| json(w, MAX_RECORD_BYTES + 1));
    assert_eq!(out.len(), MAX_RECORD_BYTES, "record byte bound");
    assert!(refused.unwrap_err().0.contains("label"));
    assert_eq!(
        r.write(1, "label", &mut out, |_| panic!("retained value rebuilt"))
            .unwrap(),
        None
    );
    assert_eq!(
        r.write(2, "label", &mut out, |w| w.write_str("{}"))
            .unwrap(),
        Some(2)
    );
}

#[cfg(debug_assertions)]
fn writer_calls(reassemble: bool) -> Result<(), &'static str> {
    for n in [8, 64] {
        let mut r = Record::<u8>::default();
        let mut out = String::new();
        let mut calls = 0;
        for _ in 0..n {
            if reassemble {
                r.whole();
            }
            r.write(1, "value", &mut out, |w| {
                calls += 1;
                w.write_str(&value(42))
            })
            .unwrap();
        }
        if calls != 1 {
            return Err("unchanged record ran the writer");
        }
    }
    Ok(())
}
#[cfg(debug_assertions)]
#[test]
fn an_unchanged_record_writes_once_over_eight_and_sixty_four_reads() {
    writer_calls(false).unwrap();
}
#[cfg(debug_assertions)]
#[test]
fn seeded_repeated_record_assembly_is_refused() {
    assert_eq!(writer_calls(true), Err("unchanged record ran the writer"));
}

// Execute the two pixel operations in this fixture independently of the resource validator.
pub(super) fn pixels(frame: &Frame, texture: Handle<Texture>) -> Vec<u8> {
    let (width, height) = frame
        .commands
        .iter()
        .find_map(|cmd| match cmd {
            Command::CreateTexture(h, d) if *h == texture => {
                Some((d.size.width as usize, d.size.height as usize))
            }
            _ => None,
        })
        .unwrap();
    let mut result = Vec::new();
    let mut tile = None;
    for cmd in &frame.commands {
        match cmd {
            Command::BeginRenderPass(pass) => {
                let exact_gpu_device::ColorLoad::Clear(channels) = pass.colors[0].load else {
                    panic!("clear the picture")
                };
                let clear = channels.map(|c| (c.value() * 255.) as u8);
                result = clear.repeat(width * height);
            }
            Command::WriteTexture(h, _, range, pitch, _) => {
                tile = Some((*h, range.offset as usize, *pitch as usize));
            }
            Command::CopyTexture {
                source,
                target,
                x,
                y,
                region,
            } => {
                let (h, start, pitch) = tile.unwrap();
                assert_eq!((*source, *target), (h, texture));
                for row in 0..region.height {
                    let src = start + (region.y + row) as usize * pitch + region.x as usize * 4;
                    let dst = ((y + row) as usize * width + *x as usize) * 4;
                    let len = region.width as usize * 4;
                    result[dst..dst + len].copy_from_slice(&frame.bytes[src..src + len]);
                }
            }
            _ => {}
        }
    }
    result
}

row!(
    both_formats_read_back_the_same_rgba_picture,
    seeded_bgra_read_as_rgba,
    "RGBA pixels",
    |bad| {
        for format in [Format::Rgba8Unorm, Format::Bgra8Unorm] {
            let mut h = Host::mount("{}", None, format).unwrap();
            let (a, f) = h.frame(clock(0, 0, P)).unwrap();
            let mut rgba = pixels(&f, a.picture.unwrap());
            let reported = if bad { Format::Rgba8Unorm } else { format };
            rgba_readback(reported, &mut rgba).unwrap();
            for (i, pixel) in rgba.as_chunks::<4>().0.iter().enumerate() {
                let in_quad = (2..10).contains(&(i / 128)) && (8..16).contains(&(i % 128));
                let expected = if in_quad {
                    [192, 64, 16, 255]
                } else {
                    [0, 0, 0, 255]
                };
                assert_eq!(*pixel, expected, "RGBA pixels");
            }
        }
        let mut partial = [7, 8, 9];
        assert!(rgba_readback(Format::Bgra8Unorm, &mut partial).is_err());
        assert_eq!(partial, [7, 8, 9]);
        assert!(rgba_readback(Format::Rgba8UnormSrgb, &mut []).is_err());
    }
);

row!(
    a_skipped_submission_keeps_its_stamps_for_the_next_present,
    seeded_skip_forgets_accepted_stamps,
    "stamps at present",
    |bad| {
        let mut h = Host::new();
        h.frame(clock(0, 0, P)).unwrap();
        h.presented(h.drawable.unwrap(), HostTime(10));
        h.post(0, "set 1").unwrap();
        h.frame(clock(P, P, P)).unwrap();
        let skipped = h.drawable.unwrap();
        h.post(2 * P, "set 2").unwrap();
        h.frame(clock(2 * P, 2 * P, P)).unwrap();
        let displayed = h.drawable.unwrap();
        let shown = HostTime(2 * P + 10);
        // The later drawable can report before the earlier skip.
        h.presented(displayed, shown);
        assert_eq!(h.measurements, [(HostTime(2 * P), shown)]);
        if bad {
            h.fault = Some(Fault::ForgetSkipped);
        }
        h.replies(&[Reply {
            submission: skipped.submission,
            generation: skipped.generation,
            body: ReplyBody::PresentSkipped { surface: SURFACE },
        }]);
        assert_eq!(
            h.measurements,
            [(HostTime(2 * P), shown), (HostTime(0), shown)],
            "stamps at present"
        );
    }
);

row!(
    origin_bytes_share_the_post_budget_with_every_waiting_post,
    seeded_mark_omitted_from_byte_count,
    "mark counted",
    |bad| {
        let mut h = Host::new();
        let body = "a".repeat(MAX_POST_BYTES - 1);
        let marked = format!("\u{1}origin:tool\u{1}{body}");
        assert!(
            h.post(0, if bad { &body } else { &marked }).is_err(),
            "mark counted"
        );
        h.post(0, &body).unwrap();
        assert!(h.post(0, "ø").is_err());
        h.post(0, "x").unwrap();
        h.frame(clock(0, 0, P)).unwrap();
        assert_eq!(h.frame(clock(P, P, P)).unwrap().0.inputs.admitted, 2);
    }
);

#[test]
fn a_full_mixed_queue_refuses_the_next_input_atomically() {
    let mut h = Host::new();
    for _ in 0..MAX_INPUTS {
        h.admit(Input::Focus {
            at: HostTime(0),
            focused: true,
        })
        .unwrap();
    }
    assert!(h.post(1, "set 9").is_err(), "shared input limit");
    h.frame(clock(0, 0, P)).unwrap();
    let (a, _) = h.frame(clock(P, P, P)).unwrap();
    assert_eq!(a.inputs.admitted, MAX_INPUTS);
    assert_eq!(text(&mut h), "{}");
}
