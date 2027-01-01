//! Tests of the coarse chunk-timing key ([`super::coarse_workload_key`]).

use super::{CoarseEnvironment, CoarseKeyInputs, coarse_workload_key};
use crate::{
    optics::{
        materials::GemMaterial,
        raytracer::{Estimator, LightingPreset},
    },
    renderer::{buffers::GpuGemMaterial, gpu::frame::GpuPipelineKind},
};

fn inputs<'a>(
    material: &'a GpuGemMaterial,
    finishes: &'a [u32],
    environment: CoarseEnvironment,
) -> CoarseKeyInputs<'a> {
    CoarseKeyInputs {
        width: 160,
        height: 160,
        max_bounces: 8,
        pipeline_class: 1,
        pipeline: GpuPipelineKind::Megakernel,
        estimator: Estimator::Branching,
        material,
        finishes,
        tool_count: 0,
        plane_count: 57,
        environment,
    }
}

fn studio() -> CoarseEnvironment {
    CoarseEnvironment::of(LightingPreset::Daylight.studio(1.0, 0.4, 0.35))
}

#[test]
fn coarse_key_changes_with_every_kept_cost_bit() {
    let base = GpuGemMaterial::encode(&GemMaterial::diamond());
    let base_key = coarse_workload_key(&inputs(&base, &[0], studio()));
    let mut inclusions = base;
    inclusions.inclusions.header[0] = 1;
    let mut scattering = base;
    scattering.scattering_sigma_s = 0.5;
    let mut zoned = base;
    zoned.zones.header.zone_count = 2;
    let mut absorbing = base;
    absorbing.o_ray_band_count = 1;
    for (name, material) in [
        ("inclusions", inclusions),
        ("scattering", scattering),
        ("zoning", zoned),
        ("absorption", absorbing),
    ] {
        assert_ne!(
            base_key,
            coarse_workload_key(&inputs(&material, &[0], studio())),
            "{name} is a cost class"
        );
    }
    let hdr = CoarseEnvironment {
        hdr: true,
        ..studio()
    };
    let shadow = CoarseEnvironment {
        tray_shadow: true,
        ..studio()
    };
    let mirror = CoarseEnvironment {
        tray_mirror: true,
        ..studio()
    };
    for (name, environment) in [
        ("hdr", hdr),
        ("tray shadow", shadow),
        ("tray mirror", mirror),
    ] {
        assert_ne!(
            base_key,
            coarse_workload_key(&inputs(&base, &[0], environment)),
            "{name} is a cost class"
        );
    }
    let mut collected = inputs(&base, &[0], studio());
    collected.estimator = Estimator::ExitCollection;
    assert_ne!(base_key, coarse_workload_key(&collected));
    let mut wavefront = inputs(&base, &[0], studio());
    wavefront.pipeline = GpuPipelineKind::Wavefront;
    assert_ne!(base_key, coarse_workload_key(&wavefront));
    let mut bounces = inputs(&base, &[0], studio());
    bounces.max_bounces = 64;
    assert_ne!(base_key, coarse_workload_key(&bounces));
    let mut sized = inputs(&base, &[0], studio());
    sized.width = 320;
    assert_ne!(base_key, coarse_workload_key(&sized));
}

#[test]
fn coarse_key_ignores_planes_colors_and_exact_constants() {
    let base = GpuGemMaterial::encode(&GemMaterial::diamond());
    let base_key = coarse_workload_key(&inputs(&base, &[0], studio()));
    // Another cut with a similar facet count.
    let mut other_cut = inputs(&base, &[0], studio());
    other_cut.plane_count = 60;
    assert_eq!(base_key, coarse_workload_key(&other_cut));
    // Another lighting color and angle of the same rig.
    let other_light = CoarseEnvironment::of(LightingPreset::Daylight.studio(1.7, 0.9, 0.1));
    assert_eq!(
        base_key,
        coarse_workload_key(&inputs(&base, &[0], other_light))
    );
    // Another strength of the same scattering and absorption classes.
    let mut weak = base;
    weak.scattering_sigma_s = 0.2;
    weak.o_ray_band_count = 1;
    let mut strong = base;
    strong.scattering_sigma_s = 0.9;
    strong.scattering_g = 0.4;
    strong.o_ray_band_count = 3;
    strong.absorption_path_scale = 2.0;
    assert_eq!(
        coarse_workload_key(&inputs(&weak, &[0], studio())),
        coarse_workload_key(&inputs(&strong, &[0], studio()))
    );
    // A different finish word is the same class as long as some finish exists.
    assert_eq!(
        coarse_workload_key(&inputs(&base, &[1], studio())),
        coarse_workload_key(&inputs(&base, &[3], studio()))
    );
}
