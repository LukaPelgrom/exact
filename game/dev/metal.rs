//! The build-time entry for a standalone game's shader capture (LLP 1183.009 O4).
#![forbid(unsafe_code)]

use authored::{TheGame, SEED};
use exact_game_bake::{
    bake_captured, capture_from_frames, verify_bundle_with_captured, TargetKind,
};
use exact_game_core::{Settings, Sim, Size, View, ViewId};
use exact_game_web::WebGame;
use exact_gpu_bake::GameTarget;
use exact_gpu_device::{Handle, PresentTarget, SurfaceId};
use exact_gpu_manifest::{MetalMathMode, MetalTarget};

fn main() -> Result<(), String> {
    let out = std::env::args_os()
        .nth(1)
        .ok_or("missing shader destination")?;
    let target = TargetKind::MetalMacOs;
    let backend = GameTarget::Metal(MetalTarget::MacOs, MetalMathMode::DefaultFast);
    let mut sim = Sim::new::<TheGame>(Default::default(), SEED, TheGame::identity())
        .map_err(|e| format!("game setup failed: {e:?}"))?;
    let mut renderer = TheGame::renderer(target.capabilities(), 1, 1);
    renderer.record_selections()?;
    // A registered pass can stay idle until a later level.
    renderer.materialize_pipelines();
    TheGame::producers(&mut renderer);
    let id = ViewId(0);
    let size = Size {
        width: 640.,
        height: 360.,
    };
    let mut view = View::new(id, size, 1.);
    if renderer.lit(id) {
        view = view.lit();
    }
    renderer.advance(&mut sim, &mut [&mut view], 2, &Settings::default());
    let surface = PresentTarget::Surface {
        surface: SurfaceId(0),
        texture: Handle::new(0, 1),
    };
    let frame = renderer.frame(&sim, &view, 1., surface);
    let table = renderer.shader_table(exact_gpu_manifest::shader_text_key)?;
    let capture = capture_from_frames("standalone", &[frame], table)?;
    let report = bake_captured("standalone", &capture, target, &backend)?;
    verify_bundle_with_captured("standalone", &report.bundle, &capture, target, None)?;
    std::fs::write(out, &report.bundle).map_err(|e| e.to_string())
}
