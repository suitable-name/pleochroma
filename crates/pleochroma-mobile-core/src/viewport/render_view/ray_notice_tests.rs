//! The phone shows what the Ray-Traced engine leaves out.

use std::{
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};

use pleochroma::{
    optics::{materials::GemMaterial, raytracer::surface::SurfaceScene},
    renderer::whitted::{approximation_notice, approximations},
};
use pleochroma_cut_core::templates::TEMPLATES;
use pleochroma_editor::EditorSession;

use super::{details_lines, ray_notice};
use crate::{
    app_state::AppState,
    design_state::{Installed, begin_solve, install, run_solve},
    diagnostics::exit::CacheDecision,
    platform_mock::MockPlatform,
    render::{RenderView, start},
    settings::RenderBackend,
};

/// A solved round brilliant of `material` on `engine` (0 Path-Traced, 1 Ray-Traced), rendered on
/// the CPU at a tiny raster.
fn solved(material: &str, engine: u8) -> AppState {
    let mut state = AppState::new(Arc::new(MockPlatform::default()));
    let template = &TEMPLATES[0];
    state.session = EditorSession::from_template(
        template.fresh_spec(template.default_material_selection()),
        1,
    );
    state.props.link_material = false;
    state.settings.material_name = material.to_owned();
    state.settings.render.engine = engine;
    state.settings.render.live_spp_compact = 8;
    state.settings.render.denoise = false;
    state.settings.render.backend = RenderBackend::DeviceCpu;
    let job = begin_solve(&mut state).expect("a design with no answer gets a job");
    let response = run_solve(&job, &AtomicBool::new(false));
    let installed = install(
        &mut state,
        job.generation,
        response,
        Duration::from_millis(5),
    );
    assert_eq!(installed, Installed::Applied);
    state
}

const SMALL: RenderView = RenderView {
    width: 32,
    height: 24,
};

/// The Ray-Traced notice reaches this front end.
#[test]
fn every_front_end_reports_what_ray_traced_leaves_out() {
    // Double refraction is left out of a sapphire; the sentence is computed, not typed.
    let expected = approximation_notice(&approximations(
        &GemMaterial::sapphire(),
        &SurfaceScene::IDEAL,
    ))
    .expect("a sapphire loses double refraction");
    assert!(expected.starts_with("Ray-Traced leaves out"), "{expected}");
    assert!(expected.contains("double refraction"), "{expected}");

    let mut ray = solved("Sapphire", 1);
    start(&mut ray, SMALL).expect("starts");
    assert_eq!(ray_notice(&ray).as_deref(), Some(&*expected));
    let lines = details_lines(
        CacheDecision::On,
        Some(true),
        None,
        None,
        ray_notice(&ray).as_deref(),
    );
    assert!(lines.contains(&expected), "{lines:?}");
    ray.render.stop();

    let mut path = solved("Sapphire", 0);
    start(&mut path, SMALL).expect("starts");
    assert_eq!(ray_notice(&path), None);
    let lines = details_lines(CacheDecision::On, Some(true), None, None, None);
    assert!(lines.iter().all(|line| !line.contains("leaves out")));
    path.render.stop();

    let mut clear = solved("Spinel", 1);
    start(&mut clear, SMALL).expect("starts");
    assert_eq!(
        ray_notice(&clear),
        None,
        "a clear cubic stone loses nothing"
    );
    clear.render.stop();
}
