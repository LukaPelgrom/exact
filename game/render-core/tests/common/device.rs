//! A device on this machine's adapter, with no window: frames are executed
//! through the device layer on wgpu and the pixels read back.

use super::*;
use exact_gpu_device::{Device, Size as Extent};
use exact_gpu_wgpu::WgpuDevice;
use std::collections::BTreeMap;

/// A device, or `None` with the test reported as not run.
pub fn open(test: &str) -> Option<WgpuDevice> {
    match pollster::block_on(WgpuDevice::new(Capabilities::default())) {
        Ok(device) => {
            eprintln!("ADAPTER: {:?}", device.adapter());
            Some(device)
        }
        Err(error) => {
            eprintln!("NOT RUN: {test}: this machine has no usable adapter: {error}");
            None
        }
    }
}

/// Submits a frame and waits for what it reads back, if it reads anything.
pub fn submit(device: &mut WgpuDevice, frame: &Frame) -> Result<Option<Vec<u8>>, String> {
    let reads = |command: &Command| matches!(command, Command::ReadTexture { .. });
    let reads = frame.commands.iter().any(reads);
    device.submit(SubmissionId(1), frame);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    let mut committed = false;
    loop {
        for reply in device.poll() {
            match reply.body {
                ReplyBody::Readback { bytes, .. } => return Ok(Some(bytes)),
                ReplyBody::Refused(refusal) => {
                    return Err(format!(
                        "the device refuses command {}: {}",
                        refusal.command_index, refusal.reason
                    ))
                }
                ReplyBody::Fault { reason, .. } => {
                    return Err(format!("the device faults: {reason}"))
                }
                ReplyBody::Committed => committed = true,
                _ => {}
            }
        }
        if committed && !reads && !device.pending() {
            return Ok(None);
        }
        if std::time::Instant::now() > deadline {
            return Err("the device did not answer in sixty seconds".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

/// Attaches surface `n` and makes its target, as a host does.
pub fn attach(device: &mut WgpuDevice, n: u32, [width, height]: [u32; 2]) -> Check {
    let generation = device.generation();
    let size = Extent { width, height };
    if let Err(error) = device.attach(
        SurfaceId(n),
        exact_gpu_device::Handle::new(n, generation),
        size,
    ) {
        ensure!(error.contains("already attached"), "{error}");
    }
    submit(device, &make_target(n, generation, [width, height])).map(drop)
}

/// A frame that also reads its target back, before it presents.
pub fn reading(mut frame: Frame, n: u32, generation: u32) -> Frame {
    let present = frame.commands.len() - 1;
    let texture = exact_gpu_device::Handle::new(n, generation);
    let read = Command::ReadTexture { texture, into: 1 };
    frame.commands.insert(present, read);
    frame
}

/// Draws a frame to target `n` and returns its pixels.
pub fn draw(device: &mut WgpuDevice, frame: Frame, n: u32) -> Result<Vec<[u8; 4]>, String> {
    let frame = reading(frame, n, device.generation());
    let bytes = submit(device, &frame)?.ok_or("the frame read nothing back")?;
    Ok(pixels(&bytes))
}

pub fn pixels(bytes: &[u8]) -> Vec<[u8; 4]> {
    let pixels = bytes.as_chunks::<4>().0.iter();
    pixels.map(|p| [p[0], p[1], p[2], p[3]]).collect()
}

pub const BLACK: [u8; 4] = [0, 0, 0, 255];

/// How many pixels have each colour.
pub fn count(pixels: &[[u8; 4]]) -> BTreeMap<[u8; 4], i64> {
    let mut counts = BTreeMap::new();
    for pixel in pixels {
        *counts.entry(*pixel).or_insert(0) += 1;
    }
    counts
}

/// What a report says the picture is: each record's rectangle filled with its
/// colour, over black. A record covers what is farther than it; among records of
/// one depth, a higher layer covers a lower and the view's overlay covers the
/// world, whatever order the report lists them in. A pixel is in a rectangle when
/// its centre is.
pub fn paint(report: &LookReport) -> Vec<[u8; 4]> {
    let [width, height] = report.pixels;
    let mut grid = vec![BLACK; (width * height) as usize];
    let mut depths = vec![0.0f32; grid.len()];
    let mut seen: Vec<&Seen> = report.seen.iter().collect();
    seen.sort_by_key(|seen| (seen.overlay, seen.placed.layer));
    for seen in seen {
        let [left, top, right, bottom] = seen.placed.rect;
        let span = |from: f32, to: f32, limit: u32| {
            let first = (from - 0.5).ceil().max(0.0) as u32;
            let end = ((to - 0.5).ceil().max(0.0) as u32).min(limit);
            first..end
        };
        for y in span(top, bottom, height) {
            for x in span(left, right, width) {
                let at = (y * width + x) as usize;
                if seen.placed.depth >= depths[at] {
                    (grid[at], depths[at]) = (seen.placed.tint, seen.placed.depth);
                }
            }
        }
    }
    grid
}

/// Compares a picture with its report. The tolerance, stated before the run: each
/// colour's count of pixels is within 2 % of the area the report gives it, plus 8
/// pixels; and no pixel has a colour the report does not give.
pub fn agrees(read: &[[u8; 4]], report: &LookReport) -> Check {
    let painted = paint(report);
    ensure!(
        read.len() == painted.len(),
        "the picture is not the view's size"
    );
    // Where two records of different layers overlap, the higher one's colour is
    // at the centre of the overlap, unless a third covers it.
    let [width, height] = report.pixels;
    let mut overlaps = 0;
    for (i, a) in report.seen.iter().enumerate() {
        for b in &report.seen[i + 1..] {
            let (ra, rb) = (a.placed.rect, b.placed.rect);
            let (left, top) = (ra[0].max(rb[0]), ra[1].max(rb[1]));
            let (right, bottom) = (ra[2].min(rb[2]), ra[3].min(rb[3]));
            let (x, y) = ((left + right) * 0.5, (top + bottom) * 0.5);
            let inside = x >= 0.0 && y >= 0.0 && x < width as f32 && y < height as f32;
            let overlap = right - left >= 2.0 && bottom - top >= 2.0;
            if a.placed.layer == b.placed.layer || !overlap || !inside {
                continue;
            }
            let at = y as u32 * width + x as u32;
            let higher = if a.placed.layer > b.placed.layer {
                a
            } else {
                b
            };
            if painted[at as usize] != higher.placed.tint {
                continue;
            }
            overlaps += 1;
            ensure!(
                read[at as usize] == higher.placed.tint,
                "where layers {} and {} overlap, the pixel at the centre is {:?}, not the \
                 higher layer's {:?}",
                a.placed.layer,
                b.placed.layer,
                read[at as usize],
                higher.placed.tint
            );
        }
    }
    ensure!(overlaps > 0, "no two records of different layers overlap");
    let (read_counts, painted_counts) = (count(read), count(&painted));
    for (colour, got) in &read_counts {
        let want = painted_counts.get(colour).copied().unwrap_or(0);
        ensure!(
            (got - want).abs() <= want / 50 + 8,
            "{got} pixels are {colour:?}, and the report gives that colour {want}"
        );
    }
    for (colour, want) in &painted_counts {
        ensure!(
            read_counts.contains_key(colour) || *want <= 8,
            "no pixel is {colour:?}, and the report gives that colour {want}"
        );
    }
    Ok(())
}

/// The fixture after 60 ticks, on a view 256 pixels square: the simulation, the
/// view, and a renderer that has read them.
pub fn fixture(mut renderer: Renderer) -> (Sim, View, Renderer) {
    let mut sim = exact_game_drift::drawn(exact_game_drift::Args {
        bodies: 256,
        movers: 4,
        drifters: 2,
        ..Default::default()
    });
    let mut view = view(256, 256);
    renderer.advance(&mut sim, &mut [&mut view], 60, &Settings::default());
    (sim, view, renderer)
}

/// Every pixel is the colour the report gives it.
pub fn agrees_everywhere(read: &[[u8; 4]], report: &LookReport) {
    let painted = paint(report);
    let unlike = read.iter().zip(&painted).filter(|(a, b)| a != b).count();
    assert_eq!(unlike, 0, "pixels that are not what the report gives");
}
