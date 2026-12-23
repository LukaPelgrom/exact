use exact_gpu_device::*;
pub use exact_gpu_web_fixture::scene;
use exact_gpu_wgpu::WgpuDevice;

pub fn draw(device: &mut WgpuDevice, frame: &Frame) -> Vec<u8> {
    if let Err(error) = device.attach(
        SurfaceId(0),
        Handle::new(0, device.generation()),
        Size {
            width: 256,
            height: 256,
        },
    ) {
        assert!(error.contains("already attached"), "{error}");
    }
    device.submit(SubmissionId(1), frame);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        for reply in device.poll() {
            match reply.body {
                ReplyBody::Readback {
                    bytes,
                    width,
                    height,
                    format,
                    ..
                } => {
                    assert_eq!((width, height, format), (256, 256, Format::Rgba8Unorm));
                    return bytes;
                }
                ReplyBody::Refused(r) => panic!("{r:?}"),
                _ => {}
            }
        }
        assert!(std::time::Instant::now() < deadline, "readback deadline");
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}
pub fn check_pixels(bytes: &[u8]) -> Result<(), String> {
    if bytes.len() != 256 * 256 * 4 {
        return Err("image size".into());
    }
    let mut counts = [0usize; 3];
    for pixel in bytes.as_chunks::<4>().0 {
        match pixel {
            [0, 0, 0, 255] => counts[0] += 1,
            [255, 0, 0, 255] => counts[1] += 1,
            [0, 255, 0, 255] => counts[2] += 1,
            _ => return Err(format!("unexpected pixel {pixel:?}")),
        }
    }
    if counts != [52736, 9600, 3200] {
        return Err(format!("counts {counts:?}; tolerance zero"));
    }
    for row in 0..5 {
        for col in 0..10 {
            let offset = ((24 + row * 48) * 256 + 16 + col * 24) * 4;
            if bytes[offset..offset + 4] != [0, 255, 0, 255] {
                return Err("near layer loses overlap".into());
            }
        }
    }
    Ok(())
}
