//! Frames in which a command between two draws makes the second draw wrong, or a pass binds
//! again what the frame destroyed after the pass before it: each is refused at that command,
//! by name. The scene and the frames also serve the tests of what a run of draws keeps
//! (`kept_tests.rs`).
use super::*;
use Command::*;

fn at<K>(index: u32) -> Handle<K> {
    Handle::new(index, 1)
}

pub(super) fn pass(reads: bool) -> Command {
    BeginRenderPass(PassDesc {
        pass: 0,
        colors: vec![ColorAttachment {
            view: at(0),
            resolve: None,
            load: ColorLoad::Clear([Scalar(0); 4]),
            store: Store::Discard,
        }],
        depth: None,
        reads: if reads { vec![at(1)] } else { vec![] },
    })
}

pub(super) fn draw() -> Command {
    Draw(Span { start: 0, end: 3 }, Span { start: 0, end: 1 })
}

pub(super) fn indexed() -> Command {
    DrawIndexed(Span { start: 0, end: 3 }, 0, Span { start: 0, end: 1 })
}

pub(super) fn index_buffer(format: IndexFormat) -> Command {
    SetIndexBuffer(at(0), format, 0, 8)
}

/// Pipeline 0 draws a list with group 0 or 2 in slot 0; 1 wants the texture group, 1; 2 is
/// an indexed strip of 16-bit indices; 3 reads a vertex buffer; 4 reads the blend constant.
pub(super) const PIPELINES: u32 = 5;
pub(super) const GROUPS: u32 = 3;

/// A table of a colour attachment and a sampled texture, a buffer of every usage, a uniform
/// layout with groups 0 and 2 and a texture layout with group 1, and the pipelines above.
pub(super) fn scene() -> ResourceTable {
    scene_with_vertex_slots(1)
}

fn scene_with_vertex_slots(slots: usize) -> ResourceTable {
    let texture = |usage| TextureDesc {
        size: Size {
            width: 4,
            height: 4,
        },
        format: Format::Rgba8Unorm,
        usage,
        samples: SampleCount::One,
        layers: 0,
    };
    let layout = |kind| {
        vec![BindingLayout {
            binding: 0,
            kind,
            visibility: Stages::Fragment,
        }]
    };
    let uniform = |offset| {
        vec![Binding {
            binding: 0,
            resource: BindingResource::Buffer(at(0), offset, 16),
        }]
    };
    let text = |offset| ByteRange { offset, length: 2 };
    let pipeline = PipelineDesc {
        layout: at(0),
        shader: at(0),
        vertex_entry: text(0),
        fragment_entry: Some(text(2)),
        vertices: vec![],
        targets: vec![ColorTarget {
            format: Format::Rgba8Unorm,
            blend: None,
            write_mask: 15,
        }],
        depth: None,
        topology: Topology::TriangleList,
        strip_index: None,
        samples: SampleCount::One,
        cull: Cull::None,
        front: FrontFace::Ccw,
    };
    let constant = BlendComponent {
        src: BlendFactor::Constant,
        dst: BlendFactor::Zero,
        operation: BlendOp::Add,
    };
    let mut blended = pipeline.clone();
    blended.targets[0].blend = Some(BlendState {
        color: constant.clone(),
        alpha: constant,
    });
    let setup = Frame {
        commands: vec![
            CreateTexture(at(0), texture(TextureUsage::RENDER_ATTACHMENT)),
            CreateTextureView(at(0), at(0)),
            CreateTexture(at(1), texture(TextureUsage::TEXTURE_BINDING)),
            CreateTextureView(at(1), at(1)),
            CreateBuffer(
                at(0),
                BufferDesc {
                    size: 64,
                    usage: BufferUsage(127),
                },
            ),
            CreateBindGroupLayout(at(0), layout(BindingKind::Uniform)),
            CreateBindGroupLayout(at(1), layout(BindingKind::Texture)),
            CreateBindGroup(at(0), at(0), uniform(0)),
            CreateBindGroup(
                at(1),
                at(1),
                vec![Binding {
                    binding: 0,
                    resource: BindingResource::Texture(at(1)),
                }],
            ),
            CreateBindGroup(at(2), at(0), uniform(16)),
            CreatePipelineLayout(at(0), vec![at(0)]),
            CreatePipelineLayout(at(1), vec![at(1)]),
            CreateShaderModule(at(0), text(0), Capabilities(0)),
            CreateRenderPipeline(at(0), pipeline.clone()),
            CreateRenderPipeline(
                at(1),
                PipelineDesc {
                    layout: at(1),
                    ..pipeline.clone()
                },
            ),
            CreateRenderPipeline(
                at(2),
                PipelineDesc {
                    topology: Topology::TriangleStrip,
                    strip_index: Some(IndexFormat::Uint16),
                    ..pipeline.clone()
                },
            ),
            CreateRenderPipeline(
                at(3),
                PipelineDesc {
                    vertices: vec![
                        VertexLayout {
                            stride: 4,
                            step: VertexStep::Vertex,
                            attributes: vec![],
                        };
                        slots
                    ],
                    ..pipeline
                },
            ),
            CreateRenderPipeline(at(4), blended),
        ],
        bytes: b"vsfs".to_vec(),
    };
    let mut table = ResourceTable::new(1, Capabilities::INDIRECT_FIRST_INSTANCE);
    table.commit(validate(&setup, &table).unwrap());
    table
}

/// A frame of the scene that is refused: its name, its commands, and the refusal's command
/// and name.
pub(super) struct Wrong {
    pub name: &'static str,
    pub frame: Frame,
    pub index: u32,
    pub reason: &'static str,
}

/// One frame for each command that changes what a draw of the pass has passed, and for each
/// bind a pass repeats after the frame destroyed what the pass before it had bound.
pub(super) fn wrong() -> Vec<Wrong> {
    let bound = || {
        vec![
            pass(false),
            SetPipeline(at(0)),
            SetBindGroup(0, at(0)),
            draw(),
        ]
    };
    let strip = || {
        vec![
            pass(false),
            SetPipeline(at(2)),
            SetBindGroup(0, at(0)),
            index_buffer(IndexFormat::Uint16),
            indexed(),
        ]
    };
    let case = |name, start: Vec<Command>, rest: Vec<Command>, at: usize, reason| Wrong {
        name,
        index: (start.len() + at) as u32,
        frame: Frame {
            commands: start.into_iter().chain(rest).collect(),
            bytes: vec![],
        },
        reason,
    };
    vec![
        case(
            "a pass begun anew",
            bound(),
            vec![EndRenderPass, pass(false), draw(), EndRenderPass],
            2,
            "draw with no pipeline",
        ),
        case(
            "another pipeline",
            bound(),
            vec![SetPipeline(at(1)), draw(), EndRenderPass],
            1,
            "bind group layout mismatch",
        ),
        case(
            "another group",
            bound(),
            vec![SetBindGroup(0, at(1)), draw(), EndRenderPass],
            1,
            "bind group layout mismatch",
        ),
        case(
            "an index buffer of another format",
            strip(),
            vec![index_buffer(IndexFormat::Uint32), indexed(), EndRenderPass],
            1,
            "strip index missing or mismatched",
        ),
        case(
            "an indexed draw after a plain one",
            bound(),
            vec![indexed(), EndRenderPass],
            0,
            "draw with no index buffer",
        ),
        case(
            "a plain draw after an indexed one",
            strip(),
            vec![draw(), EndRenderPass],
            0,
            "strip index on nonindexed draw",
        ),
        case(
            "a destroyed group bound again in the next pass",
            bound(),
            vec![
                EndRenderPass,
                Destroy(Kind::BindGroup, at(0)),
                pass(false),
                SetBindGroup(0, at(0)),
                EndRenderPass,
            ],
            3,
            "unknown BindGroup handle 0",
        ),
        case(
            "a destroyed pipeline bound again in the next pass",
            bound(),
            vec![
                EndRenderPass,
                Destroy(Kind::RenderPipeline, at(0)),
                pass(false),
                SetPipeline(at(0)),
                EndRenderPass,
            ],
            3,
            "unknown RenderPipeline handle 0",
        ),
        case(
            "a destroyed buffer under a group of the next pass",
            bound(),
            vec![
                EndRenderPass,
                Destroy(Kind::Buffer, at(0)),
                pass(false),
                SetPipeline(at(0)),
                SetBindGroup(0, at(0)),
                draw(),
                EndRenderPass,
            ],
            5,
            "unknown Buffer handle 0",
        ),
    ]
}

/// The named frame is refused at its command, by name, and accepted up to the command before.
fn refused(name: &str) {
    let table = scene();
    let wrong = wrong().into_iter().find(|w| w.name == name).unwrap();
    let refusal = validate(&wrong.frame, &table).unwrap_err();
    assert_eq!(refusal.command_index, wrong.index, "{refusal:?}");
    assert!(refusal.reason.starts_with(wrong.reason), "{refusal:?}");
    let mut before = wrong.frame;
    before.commands.truncate(wrong.index as usize);
    before.commands.push(EndRenderPass);
    validate(&before, &table).unwrap();
}

#[test]
fn a_draw_in_a_pass_begun_anew_has_no_pipeline() {
    refused("a pass begun anew");
}

#[test]
fn a_draw_after_another_pipeline_is_checked_against_it() {
    refused("another pipeline");
}

#[test]
fn a_draw_after_another_group_is_checked_against_it() {
    refused("another group");
}

#[test]
fn an_indexed_draw_after_an_index_buffer_of_another_format_is_checked_against_it() {
    refused("an index buffer of another format");
}

#[test]
fn an_indexed_draw_after_a_plain_one_needs_its_index_buffer() {
    refused("an indexed draw after a plain one");
}

#[test]
fn a_plain_draw_after_an_indexed_one_is_refused_on_a_strip() {
    refused("a plain draw after an indexed one");
}

#[test]
fn a_destroyed_group_is_refused_where_the_next_pass_binds_it() {
    refused("a destroyed group bound again in the next pass");
}

#[test]
fn a_destroyed_pipeline_is_refused_where_the_next_pass_binds_it() {
    refused("a destroyed pipeline bound again in the next pass");
}

#[test]
fn a_destroyed_buffer_refuses_the_next_pass_s_draw() {
    refused("a destroyed buffer under a group of the next pass");
}

/// A vertex buffer, a blend constant, a viewport or a scissor between two draws refuses
/// neither, and a pipeline or a group bound again where it is bound changes nothing.
#[test]
fn a_command_that_changes_no_answer_leaves_the_next_draw_accepted() {
    let table = scene();
    let vertices = |offset| SetVertexBuffer(0, at(0), offset, 16);
    let constant = SetBlendConstant(BlendConstant {
        red: Scalar::new(0.5),
        green: Scalar::new(0.5),
        blue: Scalar::new(0.5),
        alpha: Scalar::new(1.),
    });
    let scissor = SetScissor(Rect {
        x: 0,
        y: 0,
        width: 2,
        height: 2,
    });
    let frame = Frame {
        commands: vec![
            pass(true),
            SetPipeline(at(3)),
            SetBindGroup(0, at(0)),
            vertices(0),
            draw(),
            vertices(16),
            draw(),
            scissor,
            draw(),
            SetPipeline(at(3)),
            SetBindGroup(0, at(0)),
            draw(),
            SetBindGroup(0, at(2)),
            draw(),
            SetPipeline(at(4)),
            constant.clone(),
            draw(),
            constant,
            draw(),
            SetPipeline(at(1)),
            SetBindGroup(0, at(1)),
            draw(),
            EndRenderPass,
        ],
        bytes: vec![],
    };
    validate(&frame, &table).unwrap();
}

#[test]
fn draws_require_every_slot_on_both_sides_of_the_vertex_mask() {
    for slots in [63, 64, 65] {
        let table = scene_with_vertex_slots(slots);
        let mut commands = vec![pass(false), SetPipeline(at(3)), SetBindGroup(0, at(0))];
        commands.extend((0..slots as u32).map(|slot| SetVertexBuffer(slot, at(0), 0, 4)));
        commands.extend([draw(), EndRenderPass]);
        let mut frame = Frame {
            commands,
            bytes: vec![],
        };
        validate(&frame, &table).unwrap();
        frame.commands.remove(frame.commands.len() - 3);
        let err = validate(&frame, &table).unwrap_err();
        assert_eq!(err.command_index as usize, frame.commands.len() - 2);
        assert!(err.reason.contains("missing vertex buffer"));
    }
}
