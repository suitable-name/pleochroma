//! A job turned back into a scene: what one call puts back, and the finishes of the facets.

use super::*;
use crate::bridge::render_thread::PictureSwitches;
use pleochroma::renderer::optical_overlay::OpticalPresentation;
use std::sync::Arc;

/// The color zones and the diagnostics of the job file come back with the job, not with the
/// bare scene.
#[test]
fn a_job_becomes_its_whole_scene_in_one_call() {
    let zoning = pleochroma::optics::materials::ametrine_zoning();
    let mut original = capture(RenderContext::default());
    original.material = original.material.with_zoning(zoning.clone());
    let remote = RemoteSelection::local_only();
    let output = std::env::temp_dir().join("whole-scene-job.png");
    let mut job = convert::build_still_job(
        &still_inputs(&original, tiny_params(), &remote, &output),
        1_791_302_580,
    )
    .expect("the job builds");

    job.optical_diagnostics = Some(convert::job_diagnostics(OpticalPresentation::default()));
    let whole = convert::snapshot_from_job(&job, None);
    assert_eq!(
        whole.optical_diagnostics,
        Some(OpticalPresentation::default())
    );
    assert_eq!(whole.material.zoning.as_ref(), Some(&zoning));

    job.optical_diagnostics = None;
    assert_eq!(
        convert::snapshot_from_job(&job, None).optical_diagnostics,
        None
    );
    let bare = convert::snapshot_from_scene(&job.scene, None);
    assert_eq!(bare.optical_diagnostics, None);
    assert!(bare.material.zoning.is_none());
}

#[test]
fn a_jobs_finishes_are_those_of_the_captured_scene() {
    let context = |frosted: Vec<u32>, girdle_frosted: bool| RenderContext {
        active_frosted: Arc::new(frosted),
        switches: PictureSwitches {
            girdle_frosted,
            ..Default::default()
        },
        ..RenderContext::default()
    };
    for (name, frosted, girdle_frosted, finished) in [
        ("frosted facets", vec![0, 1], false, true),
        ("girdle only", Vec::new(), true, true),
        ("both", vec![0, 1], true, true),
        ("none", Vec::new(), false, false),
    ] {
        let scene = capture(context(frosted, girdle_frosted));
        let back =
            convert::snapshot_from_scene(&convert::scene_from_snapshot(&scene, 16, 16), None);
        assert_eq!(back.facet_finishes, scene.facet_finishes, "{name}");
        assert_eq!(!scene.facet_finishes.is_empty(), finished, "{name}");
    }
}
