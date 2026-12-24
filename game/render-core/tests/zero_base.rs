//! W1 check for the zero-`first_instance` fallback (`LLP 1221.000` D4.2):
//! verifies that nonzero-start instance spans rewrite to `first_instance == 0`
//! with 256-byte-aligned scratch bindings while the seeded baseline (fallback
//! off) emits a nonzero `first_instance` span.
use crate::common::*;
use exact_game_render_core::*;
use exact_gpu_device::{arena, BindingResource, Capabilities, Command, Frame};
use std::collections::HashMap;

struct TwoBand {
    batch_a: Option<Batch>,
    batch_b: Option<Batch>,
}

impl Producer for TwoBand {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("zero_base_two_band");
        r.look::<Ring>();
        r.back_to_front();
        r.pose_order(|key, _| key);
        r.shader(
            r#"
@vertex fn v(@location(0) p: vec2f, @builtin(instance_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(p + vec2f(f32(exact_record(i).word0) * 0.1, 0.0), 0.5, 1.0);
}
@fragment fn f() -> @location(0) vec4f { return vec4f(0.2, 0.8, 0.4, 1.0); }
"#,
        );
        let layout = [VertexFormat::Float32x2];
        let geometry = r.geometry(&layout, quad(0.25), None);
        let pipe = r.pipeline(
            Pipeline::new(Role::Color, "v", &layout)
                .fragment("f")
                .back_to_front(),
        );
        self.batch_a = Some(Batch::new(pipe, geometry).keys(0..10));
        self.batch_b = Some(Batch::new(pipe, geometry).keys(10..20));
    }

    fn sync(&mut self, changes: &Changes<'_>, out: &mut Records<'_>) {
        for (owner, value) in changes.of::<Ring>() {
            if value.is_some() {
                out.set(owner, 0, Draw::new(1).ordered_by_pose(true).words([1, 0]));
                out.set(owner, 1, Draw::new(11).ordered_by_pose(true).words([2, 0]));
            } else {
                out.remove(owner, 0);
                out.remove(owner, 1);
            }
        }
    }

    fn draw(&self, _: Role, pass: &mut Pass<'_>) {
        pass.draw(self.batch_a.clone().unwrap());
        pass.draw(self.batch_b.clone().unwrap());
    }

    fn report(&self, _: &ViewMath, _: &mut Reported<'_>) {}
}

fn render_once(zero_base: bool, sorted: bool) -> Frame {
    let mut sim = stage(2);
    direct(&mut sim, 0, |a| a.lit = 1);
    direct(&mut sim, 1, |a| {
        a.lit = 1;
        a.jump = 1;
        a.to.z = -1.;
    });
    let mut view = view(64, 64);
    let mut r = Renderer::new(Capabilities::default(), 1, 1);
    r.set_zero_base_instance(zero_base);
    r.add(TwoBand {
        batch_a: None,
        batch_b: None,
    });
    advance(&mut r, &mut sim, &mut [&mut view], 1);
    if sorted {
        r.frame_scheduled(&sim, &view, 0.0, target(1, 1), &SCHEDULE)
    } else {
        r.frame(&sim, &view, 0.0, target(1, 1))
    }
}

// Read the order entries each draw sees through group zero, binding four.
fn records(zero_base: bool, sorted: bool) -> Vec<u32> {
    let frame = render_once(zero_base, sorted);
    let mut words = HashMap::new();
    let mut bindings = HashMap::new();
    let mut active = None;
    let mut rows = Vec::new();
    let mut nonzero = false;
    for command in &frame.commands {
        match command {
            Command::WriteBuffer {
                buffer,
                offset,
                bytes,
            } => {
                for (i, word) in arena(&frame, *bytes).unwrap().chunks_exact(4).enumerate() {
                    words.insert(
                        (buffer.index, offset + 4 * i as u64),
                        u32::from_le_bytes(word.try_into().unwrap()),
                    );
                }
            }
            Command::CreateBindGroup(group, _, entries) => {
                for e in entries {
                    if let BindingResource::Buffer(buffer, offset, len) = e.resource {
                        assert_eq!(offset % 256, 0);
                        assert!(len > 0);
                        if e.binding == 4 {
                            bindings.insert(group.index, (buffer.index, offset, len));
                        }
                    }
                }
            }
            Command::SetBindGroup(0, group) => active = Some(bindings[&group.index]),
            Command::Draw(_, span) | Command::DrawIndexed(_, _, span) => {
                assert_eq!(span.end - span.start, if sorted { 1 } else { 2 });
                nonzero |= span.start != 0;
                let (buffer, offset, len) = active.unwrap();
                assert!(u64::from(span.end) * 4 <= len);
                for i in span.start..span.end {
                    rows.push(words[&(buffer, offset + u64::from(i) * 4)]);
                }
            }
            _ => {}
        }
    }
    assert_eq!(
        nonzero, !zero_base,
        "unexpected base instance for sorted={sorted}"
    );
    // Two pose generations share the original order. Only nonzero draws need a copy.
    let extra = match (zero_base, sorted) {
        (false, _) => 0,
        (true, false) => 1,
        (true, true) => 3,
    };
    assert_eq!(bindings.len(), 2 + extra, "unused order bindings");
    assert_eq!(rows.len(), 4);
    rows
}

#[test]
fn zero_base_rewrites_nonzero_instance_spans_with_256_byte_alignment() {
    assert_eq!(records(true, false), records(false, false));
}

#[test]
fn sorted_draws_bind_each_record_in_both_bands() {
    let expected = records(false, true);
    assert_ne!(
        expected,
        records(false, false),
        "fixture must reorder the bands"
    );
    assert_eq!(records(true, true), expected);
}
