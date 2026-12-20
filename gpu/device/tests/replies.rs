use exact_gpu_device::*;
#[test]
fn recorder_replies_identify_committed_and_refused_submissions() {
    let mut device = Recorder::new(4, Capabilities::default());
    let frame = Frame {
        commands: vec![],
        bytes: vec![],
    };
    device.submit(SubmissionId(19), &frame);
    device.submit(
        SubmissionId(3),
        &Frame {
            commands: vec![Command::EndRenderPass],
            bytes: vec![],
        },
    );
    device.submit(SubmissionId(8), &frame);
    let replies = device.poll();
    assert_eq!(
        replies
            .iter()
            .map(|r| (r.submission, r.generation))
            .collect::<Vec<_>>(),
        [
            (SubmissionId(19), 4),
            (SubmissionId(3), 4),
            (SubmissionId(8), 4)
        ]
    );
    assert!(matches!(replies[0].body, ReplyBody::Committed));
    assert!(matches!(
        replies[1].body,
        ReplyBody::Refused(Refusal {
            command_index: 0u32,
            ..
        })
    ));
    assert!(matches!(replies[2].body, ReplyBody::Committed));
    assert!(device.poll().is_empty());
}

#[test]
fn a_recorded_picture_has_one_identified_answer() {
    let mut device = Recorder::new(1, Capabilities::default());
    let surface = SurfaceId(7);
    device.attach(surface);
    let texture = Handle::new(0, 1);
    let mut submissions = Submissions::default();
    let id = submissions.submit(
        &mut device,
        &Frame {
            commands: vec![
                Command::CreateTexture(
                    texture,
                    TextureDesc {
                        size: Size {
                            width: 8,
                            height: 8,
                        },
                        format: Format::Bgra8Unorm,
                        usage: TextureUsage::RENDER_ATTACHMENT,
                        samples: SampleCount::One,
                        layers: 0,
                    },
                ),
                Command::Present {
                    target: PresentTarget::Surface { surface, texture },
                },
            ],
            bytes: vec![],
        },
    );
    let replies = device.poll();
    assert_ne!(id, SubmissionId(0));
    assert_eq!(
        replies
            .iter()
            .filter(|r| r.submission == id
                && r.body == ReplyBody::Presentation(Presentation::NotReported))
            .count(),
        1
    );
    assert!(device.poll().is_empty());
}

#[test]
fn readback_keeps_only_its_payload_and_framing() {
    let reply = Reply {
        submission: SubmissionId(1),
        generation: 1,
        body: ReplyBody::BufferReadback {
            id: 5,
            bytes: vec![7; 65_537],
        },
    };
    let encoded = encode_replies(std::slice::from_ref(&reply));
    assert!(encoded.capacity() < encoded.len() + 64);
    let decoded = decode_replies(&encoded).unwrap();
    assert_eq!(decoded, [reply]);
    let ReplyBody::BufferReadback { bytes, .. } = &decoded[0].body else {
        unreachable!()
    };
    assert_eq!(bytes.capacity(), bytes.len());
}
