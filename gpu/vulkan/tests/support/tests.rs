use super::*;

#[test]
fn visible_native_present_ends_queue_classification() {
    check_native_present_classification(false);
}

#[test]
#[should_panic(expected = "classification must stop at the first visible native present")]
fn seeded_classification_scanning_past_a_visible_present_is_refused() {
    check_native_present_classification(true);
}

fn check_native_present_classification(scan_tail: bool) {
    use std::cell::Cell;

    for count in [75, 600] {
        let texture = Handle::new(0, 1);
        let mut frame = Frame {
            commands: vec![
                Command::Present {
                    target: PresentTarget::Surface {
                        surface: SurfaceId(0),
                        texture
                    },
                };
                count
            ],
            bytes: vec![],
        };
        let visits = Cell::new(0);
        let mut commands = frame
            .commands
            .iter()
            .inspect(|_| visits.set(visits.get() + 1));
        let began = Instant::now();
        let work = encode::classify(&mut commands, |_| true);
        if scan_tail {
            commands.for_each(drop);
        }
        eprintln!(
            "{count} presents: {} classified in {:?}",
            visits.get(),
            began.elapsed()
        );
        assert_eq!(
            visits.get(),
            1,
            "classification must stop at the first visible native present"
        );
        assert_eq!(work, encode::Work::NativePresent { tail: 1 });
        assert!(!work.records_after_skipped_acquires(&frame));
        frame
            .commands
            .push(Command::ReadTexture { texture, into: 1 });
        assert!(work.records_after_skipped_acquires(&frame));
        assert_eq!(
            encode::classify(frame.commands.iter(), |_| false),
            encode::Work::Commands
        );
    }
}
use std::time::{Duration, Instant};

pub(super) fn clear(clear: [f32; 4]) -> Frame {
    let texture = Handle::new(0, 1);
    let view = Handle::new(0, 1);
    Frame {
        commands: vec![
            Command::CreateTexture(
                texture,
                TextureDesc {
                    size: Size {
                        width: 3,
                        height: 2,
                    },
                    format: Format::Rgba8Unorm,
                    usage: TextureUsage::RENDER_ATTACHMENT | TextureUsage::COPY_SRC,
                    samples: SampleCount::One,
                    layers: 0,
                },
            ),
            Command::CreateTextureView(view, texture),
            Command::BeginRenderPass(PassDesc {
                colors: vec![ColorAttachment {
                    view,
                    resolve: None,
                    load: ColorLoad::Clear(clear.map(Scalar::new)),
                    store: Store::Store,
                }],
                depth: None,
                reads: vec![],
                pass: 0,
            }),
            Command::EndRenderPass,
            Command::ReadTexture { texture, into: 1 },
        ],
        bytes: vec![],
    }
}

fn check_clear(color: [f32; 4]) {
    let mut device = VulkanDevice::new(Capabilities::default()).unwrap();
    device.submit(SubmissionId(1), &clear(color));
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut committed = false;
    loop {
        for reply in device.poll() {
            assert_eq!((reply.generation, reply.submission), (1, SubmissionId(1)));
            match reply.body {
                ReplyBody::Committed => committed = true,
                ReplyBody::Readback { bytes, .. } => {
                    assert!(committed);
                    assert_eq!(bytes, [255, 0, 0, 255].repeat(6), "clear pixels");
                    return;
                }
                ReplyBody::PassTime { .. } => {}
                // A frame with a picture is answered once more: nothing here observes a display.
                ReplyBody::Presentation(exact_gpu_device::Presentation::NotReported) => {}
                other => panic!("unexpected reply {other:?}"),
            }
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
#[ignore = "requires a Vulkan driver"]
fn offscreen_clear_reads_back() {
    check_clear([1., 0., 0., 1.]);
}

#[test]
#[ignore = "requires a Vulkan driver"]
#[should_panic(expected = "clear pixels")]
fn seeded_changed_clear_is_refused_by_readback() {
    check_clear([0., 0., 1., 1.]);
}

#[test]
#[ignore = "requires a Vulkan driver"]
fn picture_spare_follows_one_texture_id_until_completion_or_loss() {
    use Command::*;

    let mut gpu = VulkanDevice::for_readback(Capabilities::default()).unwrap();
    let picture = Handle::new(0, 1);
    let marker = Handle::new(1, 1);
    let buffer = Handle::new(0, 1);
    let mut frame = clear([1., 0., 0., 1.]);
    frame.commands.extend([
        CreateTexture(
            marker,
            TextureDesc {
                size: Size {
                    width: 1,
                    height: 1,
                },
                format: Format::R8Unorm,
                usage: TextureUsage::COPY_SRC,
                samples: SampleCount::One,
                layers: 0,
            },
        ),
        CreateBuffer(
            buffer,
            BufferDesc {
                size: 4,
                usage: BufferUsage::COPY_SRC,
            },
        ),
    ]);
    let submit = |gpu: &mut VulkanDevice, serial, frame: &Frame| {
        let id = SubmissionId(serial);
        gpu.submit(id, frame);
        if !gpu.flight.is_empty() {
            gpu.wait_oldest().unwrap();
        }
        let mut replies = gpu.poll().into_iter().filter_map(move |r| {
            assert_eq!((r.generation, r.submission), (1, id));
            (!matches!(r.body, ReplyBody::PassTime { .. })).then_some(r.body)
        });
        assert_eq!(replies.next(), Some(ReplyBody::Committed));
        replies
    };
    let pixels = |body: ReplyBody, tag| match body {
        ReplyBody::Readback { id, bytes, .. } if id == tag => bytes,
        other => panic!("expected texture {tag}, got {other:?}"),
    };
    let first = pixels(submit(&mut gpu, 1, &frame).next().unwrap(), 1);
    let storage = first.as_ptr();
    gpu.return_readback(2, vec![7; 64]);
    gpu.return_readback(1, first);
    frame.commands = vec![
        ReadTexture {
            texture: marker,
            into: 2,
        },
        ReadBuffer {
            buffer,
            offset: 0,
            size: 4,
            into: 1,
        },
        ReadTexture {
            texture: marker,
            into: 1,
        },
        ReadTexture {
            texture: picture,
            into: 1,
        },
    ];
    let mut reads = submit(&mut gpu, 2, &frame);
    let signal = pixels(reads.next().unwrap(), 2);
    assert_eq!(signal, [0]);
    assert_ne!(signal.as_ptr(), storage, "marker took the picture spare");
    assert_eq!(signal.capacity(), 1, "previous spare survived replacement");
    assert_eq!(
        reads.next(),
        Some(ReplyBody::BufferReadback {
            id: 1,
            bytes: vec![0; 4]
        })
    );
    let small = pixels(reads.next().unwrap(), 1);
    assert_eq!(small.as_ptr(), storage, "matching read missed the spare");
    assert_eq!(small.capacity(), 24);
    let retained = pixels(reads.next().unwrap(), 1);
    assert!(reads.next().is_none());
    assert!(gpu.belt.spare.is_none());
    gpu.return_readback(1, signal);
    let mut next = clear([0., 1., 0., 1.]);
    next.commands.drain(..2);
    let large = pixels(submit(&mut gpu, 3, &next).next().unwrap(), 1);
    assert_eq!(large, [0, 255, 0, 255].repeat(6));
    assert_eq!(retained, [255, 0, 0, 255].repeat(6));
    assert_eq!(small, [0]);
    assert!(gpu.belt.spare.is_none(), "undersized spare survived");
    gpu.return_readback(1, large);
    gpu.lose_device();
    assert!(gpu.belt.spare.is_none(), "device loss retained the spare");
    gpu.return_readback(1, retained);
    assert!(gpu.belt.spare.is_none(), "lost device accepted a spare");
}
