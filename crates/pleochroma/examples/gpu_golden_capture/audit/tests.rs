//! The audit of a capture against the manifest it will publish, with
//! faked `FrameDispatch` and `EventExecution` records fed through the production
//! `Renderers::audit`.

use pleochroma::renderer::gpu::{
    event_wavefront::EventExecution,
    frame::{FrameDispatch, FramePath, classify_material, material_class},
};

use super::{Observation, audit_frames};
use crate::{
    meta, meta_json,
    renderers::{Observed, Renderers},
    scenes::all_scenes,
};

fn renderers(pipeline: &'static str) -> Renderers {
    Renderers {
        megakernel: None,
        event: None,
        pipeline,
        submitted: Vec::new(),
    }
}

fn dispatch(scene: &crate::SceneBundle, path: FramePath, class: u32) -> FrameDispatch {
    FrameDispatch {
        path,
        estimator: scene.estimator,
        pipeline_class: class,
        tuples: 1,
    }
}

/// The manifest text a capture of the first scene would publish from what `run` recorded, or
/// the refusal.
fn manifest(run: &Renderers) -> Result<String, String> {
    let info = wgpu::AdapterInfo::new(wgpu::DeviceType::DiscreteGpu, wgpu::Backend::Vulkan);
    let scenes: Vec<_> = all_scenes().into_iter().take(1).collect();
    let observed = Observed {
        pipeline: run.pipeline,
        stage_ends: "",
        adapter: "GPU (Vulkan)",
        submitted: &run.submitted,
    };
    meta_json(&info, "2026-12-15", 1, &observed, &scenes)
}

/// A manifest equal to the observed submissions passes; a dispatch on another path, estimator
/// class or an empty observation aborts before the manifest is published.
#[test]
fn a_manifest_equal_to_the_observed_frames_passes_and_a_mismatched_dispatch_aborts() {
    let scene = all_scenes().into_iter().next().expect("a capture scene");
    let class = classify_material(&scene.material);
    let faithful = Observation::Frames(vec![
        dispatch(&scene, FramePath::Megakernel, class),
        dispatch(&scene, FramePath::Megakernel, class),
    ]);
    let run = renderers("megakernel");
    assert_eq!(run.audit(&scene, &faithful), Ok(()));

    for wrong in [
        vec![dispatch(&scene, FramePath::Sorted, class)],
        vec![dispatch(&scene, FramePath::LegacyWavefront, class)],
        vec![dispatch(&scene, FramePath::Megakernel, class ^ 0x4000_0000)],
        Vec::new(),
    ] {
        let reason = run
            .audit(&scene, &Observation::Frames(wrong))
            .expect_err("the dispatch differs");
        assert!(
            reason.starts_with(&format!("scene {}:", scene.name)),
            "{reason}"
        );
    }
}

/// A class the staged path does not run (the optics tables) is expected on the megakernel; the
/// same chunks labelled staged are a mismatch, and a plain class is expected staged.
#[test]
fn a_staged_capture_of_a_table_class_is_expected_on_the_megakernel() {
    let scene = all_scenes().into_iter().next().expect("a capture scene");
    let estimator = scene.estimator.cli_word();
    let tables = classify_material(&scene.material) | material_class::OPTICS_TABLES;
    let plain = tables & !material_class::OPTICS_TABLES;
    let chunk = |path, class| dispatch(&scene, path, class);
    assert_eq!(
        audit_frames(
            "staged",
            estimator,
            tables,
            &[chunk(FramePath::Megakernel, tables)]
        ),
        Ok(())
    );
    assert!(
        audit_frames(
            "staged",
            estimator,
            tables,
            &[chunk(FramePath::Staged(vec![8]), tables)]
        )
        .is_err()
    );
    assert_eq!(
        audit_frames(
            "staged",
            estimator,
            plain,
            &[chunk(FramePath::Staged(vec![8]), plain)]
        ),
        Ok(())
    );
    assert!(
        audit_frames(
            "staged",
            estimator,
            plain,
            &[chunk(FramePath::Megakernel, plain)]
        )
        .is_err()
    );
}

/// The event record is audited against the scene's class and kernel set, not only its tuple
/// count and estimator; the pipeline `event` refuses a frame renderer's chunks.
#[test]
fn the_event_record_must_match_the_kernel_set_and_class_of_the_scene() {
    let scene = all_scenes().into_iter().next().expect("a capture scene");
    let expected = super::expected_event_pass(&scene);
    let execution = |class: u32, kernel_mask: u32, tuples: u64| EventExecution {
        tuples,
        estimator: Some(scene.estimator),
        pipeline_class: class,
        kernel_mask,
    };
    let run = renderers("event");
    let faithful = Observation::Event(execution(
        expected.class,
        expected.kernel_mask,
        expected.tuples,
    ));
    assert_eq!(run.audit(&scene, &faithful), Ok(()));
    for wrong in [
        execution(expected.class, expected.kernel_mask ^ 1, expected.tuples),
        execution(
            expected.class ^ 0x4000_0000,
            expected.kernel_mask,
            expected.tuples,
        ),
        execution(expected.class, expected.kernel_mask, expected.tuples - 1),
    ] {
        assert!(run.audit(&scene, &Observation::Event(wrong)).is_err());
    }
    let frames = Observation::Frames(vec![dispatch(
        &scene,
        FramePath::Megakernel,
        expected.class,
    )]);
    assert!(
        run.audit(&scene, &frames).is_err(),
        "the event pipeline is no frame renderer"
    );
    assert!(renderers("megakernel").audit(&scene, &faithful).is_err());
}

/// The manifest names the path each scene was really submitted on. A capture
/// whose effective path differs from the requested one records nothing for the scene, and a
/// scene without an observed submission cannot be published. Fails when the manifest is written
/// from the requested pipeline instead of the observed submission: the refused runs then
/// publish.
#[test]
fn the_manifest_carries_the_submitted_path_and_is_refused_without_one() {
    let scene = all_scenes().into_iter().next().expect("a capture scene");
    let class = classify_material(&scene.material);

    let mut faithful = renderers("megakernel");
    let observed = Observation::Frames(vec![
        dispatch(&scene, FramePath::Megakernel, class),
        dispatch(&scene, FramePath::Megakernel, class),
    ]);
    assert_eq!(faithful.record(&scene, &observed), Ok(()));
    let text = manifest(&faithful).expect("an observed capture is publishable");
    assert!(text.contains("\"submitted\": [\"megakernel\"]"), "{text}");
    assert!(
        text.contains("\"observed_adapter\": \"GPU (Vulkan)\""),
        "{text}"
    );
    meta::parse_meta(&text).expect("the manifest decodes");

    let expected = super::expected_event_pass(&scene);
    let mut event = renderers("event");
    let pass = Observation::Event(EventExecution {
        tuples: expected.tuples,
        estimator: Some(scene.estimator),
        pipeline_class: expected.class,
        kernel_mask: expected.kernel_mask,
    });
    assert_eq!(event.record(&scene, &pass), Ok(()));
    let text = manifest(&event).expect("an observed capture is publishable");
    assert!(text.contains("\"submitted\": [\"event\"]"), "{text}");

    // Requested the megakernel, the sorted wavefront ran.
    let mut conflicting = renderers("megakernel");
    let fallback = Observation::Frames(vec![dispatch(&scene, FramePath::Sorted, class)]);
    assert!(conflicting.record(&scene, &fallback).is_err());
    let reason = manifest(&conflicting).expect_err("nothing was recorded");
    assert!(reason.contains("no submission was observed"), "{reason}");

    let reason = manifest(&renderers("megakernel")).expect_err("nothing was rendered");
    assert!(reason.contains(scene.name), "{reason}");
}
