//! Compare indirect arguments with the same draw supplied inline on each executor.
use super::*;
use exact_gpu_device::Command::*;

fn draw(work: &Frame, native_draw: bool, shaders: &[(&str, BakedVulkanShader)]) -> Vec<u8> {
    let caps = Capabilities::INDIRECT_FIRST_INSTANCE;
    let frame = rewrite(work, shaders);
    let key = frame
        .commands
        .iter()
        .find_map(|c| match c {
            CreateBakedShaderModule(_, k, _) => Some(*k),
            _ => None,
        })
        .unwrap();
    let (text, shader) = shaders
        .iter()
        .find(|(_, s)| s.reflection.key == key)
        .unwrap();
    let replies = if native_draw {
        let mut d = native(caps);
        d.register(vec![shader.clone()]).unwrap();
        replay(&mut d, SubmissionId(1), &frame)
    } else {
        let mut d = oracle(caps);
        d.register_shaders(vec![source(text, shader)]).unwrap();
        replay(&mut d, SubmissionId(1), &frame)
    };
    replies
        .into_iter()
        .find_map(|r| match r.body {
            ReplyBody::Readback { bytes, .. } => Some(bytes),
            _ => None,
        })
        .unwrap()
}

/// Whether a generated frame draws with indirect arguments.
pub(super) fn draws_indirect(name: &str) -> bool {
    name.starts_with("vertex ") && name.contains("indirect")
}

/// A generated vertex frame's indirect draw with its arguments inline: three vertices, one
/// instance, each from zero.
pub(super) fn inline(indirect: &Frame) -> Frame {
    let mut direct = indirect.clone();
    let args = direct
        .commands
        .iter_mut()
        .find(|c| matches!(c, DrawIndirect(..) | DrawIndexedIndirect(..)))
        .unwrap();
    let v = Span { start: 0, end: 3 };
    let i = Span { start: 0, end: 1 };
    *args = if matches!(args, DrawIndexedIndirect(..)) {
        DrawIndexed(v, 0, i)
    } else {
        Draw(v, i)
    };
    direct
}

#[test]
#[ignore = "requires sized robust index fetch and indirect first instance"]
fn indirect_arguments_match_the_equivalent_direct_draw() {
    // A device that cannot draw the fixtures compares nothing, which is not a pass.
    let d = VulkanDevice::new(Capabilities::INDIRECT_FIRST_INSTANCE)
        .unwrap_or_else(|reason| panic!("NOT RUN: indirect draws unavailable: {reason}"));
    let p = d.profile();
    assert!(
        p.robustness2 && p.maintenance5,
        "NOT RUN: sized robust index fetch unavailable (robustness2 and maintenance5): {p:?}"
    );
    same_adapter(&d, &oracle(Capabilities::INDIRECT_FIRST_INSTANCE));
    let shaders = baked();
    let mut failures = vec![];
    let mut compare = |name: &str, indirect: &Frame, direct: &Frame| {
        let mut baseline = None;
        for (label, native) in [("Vulkan", true), ("wgpu", false)] {
            let expected = draw(direct, native, &shaders);
            if let Some(ref other) = baseline {
                assert_eq!(&expected, other, "direct {name}");
            } else {
                baseline = Some(expected.clone());
            }
            let actual = draw(indirect, native, &shaders);
            assert_eq!(actual.len(), expected.len());
            let count = std::iter::zip(actual.as_chunks::<4>().0, expected.as_chunks::<4>().0)
                .filter(|(a, b)| a != b)
                .count();
            let delta = std::array::from_fn::<_, 4, _>(|i| {
                actual
                    .iter()
                    .zip(&expected)
                    .skip(i)
                    .step_by(4)
                    .map(|(a, b)| a.abs_diff(*b))
                    .max()
                    .unwrap()
            });
            eprintln!(
                "{label} {name}: {count}/{} pixels differ, max RGBA {delta:?}",
                actual.len() / 4
            );
            if count > 0 {
                failures.push(format!("{label} {name}"));
            }
        }
    };
    let strip = fixtures::cases()
        .into_iter()
        .find(|c| c.name == "indexed indirect strip")
        .unwrap();
    let mut direct = strip.frames[0].clone();
    *direct
        .commands
        .iter_mut()
        .find(|c| matches!(c, DrawIndexedIndirect(..)))
        .unwrap() = strip.direct.unwrap();
    compare(strip.name, &strip.frames[0], &direct);
    let mut indirect = strip.frames[0].clone();
    for frame in [&mut indirect, &mut direct] {
        for cmd in &mut frame.commands {
            if let CreateTexture(_, desc) = cmd {
                desc.size = Size {
                    width: 1,
                    height: 1,
                };
            }
        }
    }
    compare("one-pixel indexed indirect strip", &indirect, &direct);
    // A control: the corpus's instanced quads, whose instance-step slot bounds the instance
    // count, drawn with the instance arguments of the cases below (one instance from zero).
    let quads = fixtures::cases()
        .into_iter()
        .find(|c| c.name == "indirect first instance")
        .unwrap();
    let mut indirect = quads.frames[0].clone();
    let words = |args: [u32; 4]| {
        args.into_iter()
            .flat_map(u32::to_le_bytes)
            .collect::<Vec<u8>>()
    };
    let at = indirect
        .bytes
        .windows(16)
        .rposition(|w| w == words([6, 50, 0, 50]))
        .unwrap();
    indirect.bytes[at..at + 16].copy_from_slice(&words([6, 1, 0, 0]));
    let mut direct = indirect.clone();
    *direct
        .commands
        .iter_mut()
        .find(|c| matches!(c, DrawIndirect(..)))
        .unwrap() = Draw(Span { start: 0, end: 6 }, Span { start: 0, end: 1 });
    compare(
        "instanced quads, one instance from zero",
        &indirect,
        &direct,
    );
    for g in device_frames::frames()
        .into_iter()
        .filter(|g| draws_indirect(&g.name))
    {
        compare(&g.name, &g.frame, &inline(&g.frame));
    }
    assert!(failures.is_empty(), "{failures:?}");
}
