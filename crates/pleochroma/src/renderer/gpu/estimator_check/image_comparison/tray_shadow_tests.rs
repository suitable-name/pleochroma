//! Tray shadow and mirror image comparisons: the CPU frame must change with the tray, and the
//! GPU frame must match it.

use super::*;
use crate::{
    optics::raytracer::{
        EnvironmentSource,
        environment::{TrayMirror, tray_shadow::TrayShadowMap},
    },
    renderer::gpu::environment_check::build_tray_shadow_check_map,
};

/// Renders the CPU frame of the comparison scene (a few samples per pixel) with the tray
/// feature `attach` adds to the rig (its flag says whether to attach it) and without it, and
/// reports whether any pixel differs.
fn tray_changes_the_cpu_frame<'t>(
    attach: impl Fn(EnvironmentSource<'static>, bool) -> EnvironmentSource<'t>,
) -> bool {
    let camera = test_camera();
    let (width, height) = (48u32, 48u32);
    let planes = round_brilliant_planes();
    let material = GemMaterial::diamond();
    let scene = CpuScene {
        camera: &camera,
        width,
        height,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 10,
    };
    let render = |on: bool| {
        let rig = LightingPreset::LightTent
            .studio(1.0, 0.4, 0.35)
            .with_backdrop(0.23)
            .with_surface_glare(1.0);
        let environment = attach(rig, on);
        cpu_samples(width, height, 8, 0, |pixel, sample| {
            cpu_sample_xyz(&scene, pixel, sample, environment)
        })
    };
    let attached = render(true);
    let plain = render(false);
    attached
        .iter()
        .zip(&plain)
        .any(|(a, b)| a.to_array() != b.to_array())
}

/// Whether the shadow `map` changes any pixel of the CPU frame.
fn shadow_changes_the_cpu_frame(map: &TrayShadowMap) -> bool {
    tray_changes_the_cpu_frame(|rig, on| rig.with_tray_shadow(on.then_some(map)))
}

/// Whether the `mirror` changes any pixel of the CPU frame.
fn mirror_changes_the_cpu_frame(mirror: TrayMirror) -> bool {
    tray_changes_the_cpu_frame(|rig, on| rig.with_tray_mirror(on.then_some(mirror)))
}

#[test]
#[ignore = "statistical GPU frame comparison; run with --ignored"]
fn a_shadowed_tray_matches_the_cpu_frame() {
    let Some(ctx) =
        crate::renderer::gpu::merge_tests::context_or_skip("a_shadowed_tray_matches_the_cpu_frame")
    else {
        return;
    };
    // The plane sits at the stone's culet, so the shadow is physical and reaches the frame.
    let map = build_tray_shadow_check_map();
    assert!(
        shadow_changes_the_cpu_frame(&map),
        "the shadow must change at least one CPU pixel, or the twin proves nothing"
    );
    let result =
        run_image_comparison_tray_shadow(&ctx, &map).expect("the shadowed-tray comparison ran");
    assert!(result.passed(), "{result:?}");
}

/// The mirror plane of the comparison scene: the shadow check map's plane, at the culet.
fn check_plane_y() -> f32 {
    build_tray_shadow_check_map().plane_y()
}

#[test]
#[ignore = "statistical GPU frame comparison; run with --ignored"]
fn a_glossy_tray_matches_the_cpu_frame() {
    let Some(ctx) =
        crate::renderer::gpu::merge_tests::context_or_skip("a_glossy_tray_matches_the_cpu_frame")
    else {
        return;
    };
    for r0 in [0.04_f32, 0.5] {
        let mirror = TrayMirror::new(check_plane_y(), r0).expect("valid mirror");
        assert!(
            mirror_changes_the_cpu_frame(mirror),
            "R0 {r0}: the mirror must change at least one CPU pixel, or the twin proves nothing"
        );
        let result = run_image_comparison_tray_mirror(&ctx, mirror, None)
            .expect("the glossy-tray comparison ran");
        assert!(result.passed(), "R0 {r0}: {result:?}");
    }
}

#[test]
#[ignore = "statistical GPU frame comparison; run with --ignored"]
fn a_glossy_shadowed_tray_matches_the_cpu_frame() {
    let Some(ctx) = crate::renderer::gpu::merge_tests::context_or_skip(
        "a_glossy_shadowed_tray_matches_the_cpu_frame",
    ) else {
        return;
    };
    let map = build_tray_shadow_check_map();
    let mirror = TrayMirror::new(map.plane_y(), 0.04).expect("valid mirror");
    let result = run_image_comparison_tray_mirror(&ctx, mirror, Some(&map))
        .expect("the glossy shadowed-tray comparison ran");
    assert!(result.passed(), "{result:?}");
}
