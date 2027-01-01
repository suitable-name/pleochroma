//! Deterministic export job tests over a solved design without starting a renderer.

use std::{
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};

use pleochroma::renderer::engine::RenderEngine;
use pleochroma_cut_core::templates::TEMPLATES;
use pleochroma_editor::EditorSession;

use crate::{
    app_state::AppState,
    design_state::{Installed, begin_solve, install, run_solve},
    platform::Platform,
    platform_mock::MockPlatform,
    render::{ExportColorSpace, ExportRequest, RenderView, export_job},
    settings::RenderBackend,
};

fn solved_state() -> AppState {
    let platform: Arc<dyn Platform> = Arc::new(MockPlatform::default());
    let mut state = AppState::new(platform);
    let template = &TEMPLATES[0];
    state.session = EditorSession::from_template(
        template.fresh_spec(template.default_material_selection()),
        1,
    );
    state.settings.render.engine = RenderEngine::PathTraced.index();
    state.settings.render.backend = RenderBackend::DeviceCpu;
    state.render.cores = 1;
    let job = begin_solve(&mut state).expect("a design with no answer gets a job");
    let response = run_solve(&job, &AtomicBool::new(false));
    let installed = install(&mut state, job.generation, response, Duration::from_millis(5));
    assert_eq!(installed, Installed::Applied);
    state
}

fn request(long_edge_px: u32, spp: u32) -> ExportRequest {
    ExportRequest {
        long_edge_px,
        spp,
        color_space: ExportColorSpace::Srgb,
    }
}

#[test]
fn export_truncates_fractional_viewport_dimensions_and_prefers_the_live_view() {
    let mut state = solved_state();
    let request = request(40, 16);

    state.viewport.view_size = (5.9, 3.8);
    let job = export_job(&state, &request).expect("a job for the viewport");
    assert_eq!((job.width(), job.height()), (40, 24));

    state.render.view = Some(RenderView {
        width: 3,
        height: 5,
    });
    let job = export_job(&state, &request).expect("a job for the live view");
    assert_eq!((job.width(), job.height()), (24, 40));
}

#[test]
fn export_uses_four_by_three_when_either_viewport_dimension_is_invalid() {
    let mut state = solved_state();
    let request = request(40, 16);
    for size in [(0.5, 200.0), (100.0, f32::NAN), (-2.0, 50.0)] {
        state.viewport.view_size = size;
        let job = export_job(&state, &request).expect("a job for the fallback view");
        assert_eq!((job.width(), job.height()), (40, 30), "viewport {size:?}");
    }
}

#[test]
fn export_applies_configured_dimension_and_sample_caps_and_minima() {
    let mut state = solved_state();
    state.viewport.view_size = (80.0, 40.0);
    state.settings.render.export_cap_px = 60;
    state.settings.render.export_cap_spp = 25;
    let job = export_job(&state, &request(200, 200)).expect("a job with capped size and samples");
    assert_eq!((job.width(), job.height(), job.spp()), (60, 30, 25));

    state.settings.render.export_cap_px = 0;
    state.settings.render.export_cap_spp = 0;
    let job = export_job(&state, &request(0, 0)).expect("a job at the minimum size and samples");
    assert_eq!((job.width(), job.height(), job.spp()), (16, 8, 1));
}

#[test]
fn local_path_export_estimates_seconds_from_a_positive_rate() {
    let mut state = solved_state();
    state.viewport.view_size = (4.0, 3.0);
    let mut job = export_job(&state, &request(32, 16)).expect("a local path job");
    assert_eq!(job.estimate_seconds(), None);
    for rate in [0.0, -1.0, f64::NAN] {
        job.rate_per_thread = Some(rate);
        assert_eq!(job.estimate_seconds(), None);
    }
    // A fixed measured rate for 32 × 24 × 16 pixel-samples on one worker.
    job.rate_per_thread = Some(24.0);
    assert_eq!(job.estimate_seconds(), Some(0.512));
}

#[test]
fn ray_and_remote_exports_have_no_local_path_time_estimate() {
    let mut state = solved_state();
    state.settings.render.export_cap_spp = 3;
    state.settings.render.engine = RenderEngine::RayTraced.index();
    let mut ray = export_job(&state, &request(32, 128)).expect("a local ray job");
    assert_eq!(ray.engine.ray.aa_taps, 16);
    assert_eq!(ray.spp(), 16);
    ray.rate_per_thread = Some(24.0);
    assert_eq!(ray.estimate_seconds(), None);

    state.settings.render.engine = RenderEngine::PathTraced.index();
    state.settings.render.backend = RenderBackend::Remote;
    let mut remote = export_job(&state, &request(32, 128)).expect("a remote path job");
    assert_eq!(remote.backend, RenderBackend::Remote);
    assert_eq!(
        remote.remote.as_ref().map(|config| &config.settings),
        Some(&state.settings.remote)
    );
    remote.rate_per_thread = Some(24.0);
    assert_eq!(remote.estimate_seconds(), None);
}
