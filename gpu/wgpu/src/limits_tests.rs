use super::*;
#[test]
fn a_refused_limit_names_the_resource_its_size_and_the_limit() {
    let device = pollster::block_on(WgpuDevice::new(Capabilities::default())).unwrap();
    let limits = wgpu::Limits {
        max_texture_dimension_2d: 128,
        max_buffer_size: 1024,
        ..Default::default()
    };
    let buffer = |usage, size, kind| {
        let usage = usage | BufferUsage::COPY_DST;
        let create = |size| {
            vec![Command::CreateBuffer(
                Handle::new(0, 1),
                BufferDesc { size, usage },
            )]
        };
        (
            create(1024),
            create(size),
            format!(
                "{kind} of {size} bytes exceeds the device's limit of 1024 bytes; fix: put at most 1024 bytes in one buffer, counting everything that shares it"
            ),
        )
    };
    let texture = |width, height, format| {
        Command::CreateTexture(
            Handle::new(1, 1),
            TextureDesc {
                size: Size { width, height },
                format,
                usage: TextureUsage::COPY_SRC,
                samples: SampleCount::One,
                layers: 0,
            },
        )
    };
    let read_buffer = |size| {
        vec![Command::ReadBuffer {
            buffer: Handle::new(0, 1),
            offset: 0,
            size,
            into: 0,
        }]
    };
    let read_texture = |width, height, format| {
        let texture_read = Command::ReadTexture {
            texture: Handle::new(1, 1),
            into: 0,
        };
        vec![texture(width, height, format), texture_read]
    };
    let side = "pixels exceeds the device's limit of 128 pixels per side; fix: make each side at most 128 pixels";
    let cases = [
        buffer(BufferUsage::VERTEX, 1025, "vertex buffer"),
        buffer(BufferUsage::INDEX, u64::MAX, "index buffer"),
        buffer(BufferUsage::STORAGE | BufferUsage::INDIRECT, 1028, "storage buffer"),
        buffer(BufferUsage::UNIFORM, 1040, "uniform buffer"),
        buffer(BufferUsage::INDIRECT, 1044, "indirect buffer"),
        buffer(BufferUsage::COPY_SRC, 1025, "buffer"),
        (
            read_buffer(1024),
            read_buffer(1028),
            "buffer readback of 1028 bytes exceeds the device's limit of 1024 bytes; fix: read at most 1024 bytes at a time".into(),
        ),
        // Creation checks each side. Only a readback has to fit in a buffer.
        (
            vec![texture(128, 128, Format::Rgba8Unorm)],
            vec![texture(129, 1, Format::Rgba8Unorm)],
            format!("texture of 129x1 {side}"),
        ),
        (
            vec![texture(1, 128, Format::Rgba8Unorm)],
            vec![texture(1, u32::MAX, Format::Rgba8Unorm)],
            format!("texture of 1x{} {side}", u32::MAX),
        ),
        (
            read_texture(33, 4, Format::Rgba8Unorm),
            read_texture(33, 5, Format::Rgba8Unorm),
            "readback of a 33x5 texture needs 1280 bytes (256 per row with 256-byte alignment), above the device's limit of 1024 bytes; fix: read a smaller texture".into(),
        ),
        (
            read_texture(33, 2, Format::Rgba16Float),
            read_texture(33, 3, Format::Rgba16Float),
            "readback of a 33x3 texture needs 1536 bytes (512 per row with 256-byte alignment), above the device's limit of 1024 bytes; fix: read a smaller texture".into(),
        ),
    ];
    let frame = |commands| Frame {
        commands,
        bytes: vec![],
    };
    let check = |commands| device.check_limits(&frame(commands), &limits);
    for (fits, over, reason) in cases {
        assert_eq!(check(fits), Ok(()), "{reason}");
        let command_index = over.len() as u32 - 1;
        let refusal = Refusal {
            command_index,
            reason,
        };
        assert_eq!(check(over), Err(refusal));
    }

    // Even a device with the largest representable limits must refuse an overflowing readback.
    let largest = wgpu::Limits {
        max_texture_dimension_2d: u32::MAX,
        max_buffer_size: u64::MAX,
        ..Default::default()
    };
    let huge = frame(read_texture(u32::MAX, u32::MAX, Format::Rgba8Unorm));
    let refusal = device.check_limits(&huge, &largest).unwrap_err();
    assert_eq!(refusal.command_index, 1);
}
