//! Native CUDA source-parity fixtures against the CPU objective. They are ignored by default
//! because they need a CUDA device and NVRTC.
use super::{CudaOpticalScorer, FanExtent, OpticalError};
use crate::gpu_solid::GpuSolid;
use glam::Vec3;
use pleochroma::{
    color::metrics::{FaceUpTone, FinishedStone},
    geometry::{
        GpuFacetPlane,
        cuts::StandardGemCuts,
        tool::{StoneGeometry, ToolPrimitive, ToolSweep},
    },
    optics::{
        materials::GemMaterial,
        raytracer::{FacetFinish, LightingPreset},
    },
};
use pleochroma_cut_core::optimize::{
    ObjectiveFidelity, evaluate_objective_with_observed_tone_finished_under_threaded,
};
use std::sync::atomic::AtomicBool;

fn compare(
    scorer: &CudaOpticalScorer,
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    fidelity: ObjectiveFidelity,
    preset: LightingPreset,
) {
    let cuda = scorer
        .evaluate(stone, material, fidelity, preset, &AtomicBool::new(false))
        .unwrap_or_else(|e| panic!("{e}"));
    let (cpu, observed) = evaluate_objective_with_observed_tone_finished_under_threaded(
        stone,
        material,
        fidelity,
        preset,
        Some(1),
    );
    // Counts are discrete decisions: no percentage tolerance can certify their parity.
    assert_eq!(
        cuda.components.windowing_pct.to_bits(),
        cpu.windowing_pct.to_bits(),
        "windowing: {} {preset:?}",
        material.name
    );
    assert_eq!(
        cuda.components.extinction_pct.to_bits(),
        cpu.extinction_pct.to_bits(),
        "extinction: {} {preset:?}",
        material.name
    );
    assert_eq!(
        cuda.components.tilt_brilliance_pct.to_bits(),
        cpu.tilt_brilliance_pct.to_bits(),
        "brilliance: {} {preset:?}",
        material.name
    );
    compare_tone(
        cuda.tone,
        observed.value.expect("CPU face-up tone is observed"),
    );
}

fn compare_tone(cuda: FaceUpTone, cpu: FaceUpTone) {
    // Regression budgets, not universal numerical bounds or label certification:
    // 0.01 Lab units is 1/100 of a typical just-noticeable colour difference;
    // a one-code sRGB allowance covers only final 8-bit quantization. Geometry paths
    // retain a 1e-5 relative/absolute budget. Ray-count fields above and below stay exact.
    assert!(
        (cuda.l_star - cpu.l_star).abs() <= 0.01,
        "L*: {cuda:?} vs {cpu:?}"
    );
    assert!(
        (cuda.chroma - cpu.chroma).abs() <= 0.01,
        "chroma: {cuda:?} vs {cpu:?}"
    );
    let hue = (cuda.hue_deg - cpu.hue_deg).abs();
    let hue = hue.min(360.0 - hue);
    assert!(hue <= 0.05, "circular hue: {cuda:?} vs {cpu:?}");
    for (gpu, reference) in cuda.srgb.into_iter().zip(cpu.srgb) {
        assert!(gpu.abs_diff(reference) <= 1, "sRGB: {cuda:?} vs {cpu:?}");
    }
    let path_budget = 1e-5 * cpu.mean_path_units.abs().max(1.0);
    assert!(
        (cuda.mean_path_units - cpu.mean_path_units).abs() <= path_budget,
        "path: {cuda:?} vs {cpu:?}"
    );
    assert_eq!(
        cuda.returned_fraction.to_bits(),
        cpu.returned_fraction.to_bits()
    );
}

#[test]
#[ignore = "requires native CUDA/NVRTC; discrete source parity and continuous regression budgets, not executed during implementation"]
fn native_cuda_all_materials_lights_and_supported_shapes_match_cpu_bits() {
    let scorer = CudaOpticalScorer::new(0, 128).unwrap_or_else(|e| panic!("{e}"));
    let materials = [
        GemMaterial::diamond(),
        GemMaterial::sapphire(),
        GemMaterial::by_name("Quartz").unwrap_or_else(|| panic!("Quartz fixture")),
        GemMaterial::by_name("Topaz").unwrap_or_else(|| panic!("Topaz fixture")),
        GemMaterial::by_name("Tanzanite").unwrap_or_else(|| panic!("Tanzanite fixture")),
    ];
    for planes in [
        StandardGemCuts::standard_round_brilliant(),
        StandardGemCuts::emerald_cut(),
    ] {
        for material in &materials {
            for preset in LightingPreset::ALL {
                compare(
                    &scorer,
                    FinishedStone::polished(StoneGeometry::planes_only(&planes)),
                    material,
                    ObjectiveFidelity::Fast,
                    preset,
                );
            }
        }
    }
}

#[test]
#[ignore = "requires explicitly authorized NVIDIA CUDA/NVRTC execution"]
fn scaled_fans_keep_ray_fates_and_model_unit_absorption() {
    use pleochroma::optics::absorption::{AbsorptionBand, AbsorptionTensor};

    let scorer = CudaOpticalScorer::new(0, 16).expect("native optics");
    let baseline = StandardGemCuts::standard_round_brilliant();
    let mut material = GemMaterial::diamond();
    material.absorption = AbsorptionTensor::isotropic(vec![AbsorptionBand::new(560.0, 70.0, 1.0)]);
    material.absorption_path_scale = 1.0;
    let score = |planes: &[GpuFacetPlane], material: &GemMaterial| {
        scorer
            .evaluate(
                FinishedStone::polished(StoneGeometry::planes_only(planes)),
                material,
                ObjectiveFidelity::Fast,
                LightingPreset::LightTent,
                &AtomicBool::new(false),
            )
            .expect("native optical result")
    };
    let expected = score(&baseline, &material);
    assert!(expected.tone.returned_fraction > 0.0);
    for scale in [2.0_f32.powi(-20), 2.0_f32.powi(-10), 2.0_f32.powi(10)] {
        let planes: Vec<_> = baseline
            .iter()
            .copied()
            .map(|mut p| {
                p.d *= scale;
                p
            })
            .collect();
        let same_scale = score(&planes, &material);
        let mut compensated = material.clone();
        compensated.absorption_path_scale /= scale;
        let equal_absorption = score(&planes, &compensated);
        assert_eq!(same_scale.poses, 1);
        assert_eq!(
            same_scale.tone.returned_fraction.to_bits(),
            expected.tone.returned_fraction.to_bits()
        );
        assert_eq!(
            same_scale.components.windowing_pct.to_bits(),
            expected.components.windowing_pct.to_bits()
        );
        assert_eq!(
            same_scale.components.extinction_pct.to_bits(),
            expected.components.extinction_pct.to_bits()
        );
        assert!((equal_absorption.tone.l_star - expected.tone.l_star).abs() <= 1.0e-5);
        assert!((equal_absorption.tone.chroma - expected.tone.chroma).abs() <= 1.0e-5);
        if scale < 1.0 {
            assert!(same_scale.tone.l_star > expected.tone.l_star);
        } else {
            assert!(same_scale.tone.l_star < expected.tone.l_star);
        }
    }
}

/// An axis-aligned box with the given half extents, as outward-facing planes.
fn box_planes(hx: f32, hy: f32, hz: f32) -> Vec<GpuFacetPlane> {
    vec![
        GpuFacetPlane::try_new(Vec3::X, -hx).expect("valid box plane"),
        GpuFacetPlane::try_new(Vec3::NEG_X, -hx).expect("valid box plane"),
        GpuFacetPlane::try_new(Vec3::Y, -hy).expect("valid box plane"),
        GpuFacetPlane::try_new(Vec3::NEG_Y, -hy).expect("valid box plane"),
        GpuFacetPlane::try_new(Vec3::Z, -hz).expect("valid box plane"),
        GpuFacetPlane::try_new(Vec3::NEG_Z, -hz).expect("valid box plane"),
    ]
}

#[test]
#[ignore = "requires native CUDA/NVRTC; stand-off from the bounding sphere and interior offset from the girdle half-width, against the CPU tracer"]
fn native_cuda_elongated_and_large_stones_match_cpu_bits() {
    let scorer = CudaOpticalScorer::new(0, 32).unwrap_or_else(|e| panic!("{e}"));
    // Length over width of 4 puts the stand-off on the bounding sphere (1.01 * R beyond
    // 2.5 half-widths); the scale 10 moves the interior offset away from the unscaled 1e-4.
    for scale in [1.0_f32, 10.0] {
        let planes = box_planes(4.0 * scale, scale, scale);
        for material in [GemMaterial::diamond(), GemMaterial::sapphire()] {
            compare(
                &scorer,
                FinishedStone::polished(StoneGeometry::planes_only(&planes)),
                &material,
                ObjectiveFidelity::Fast,
                LightingPreset::RingLights,
            );
        }
    }
}

#[test]
#[ignore = "requires native CUDA/NVRTC; extent measured on the GPU solid service equals the fan the scorer measures itself"]
fn native_cuda_supplied_fan_extent_equals_the_measured_one() {
    let scorer = CudaOpticalScorer::new(0, 32).unwrap_or_else(|e| panic!("{e}"));
    let solid = GpuSolid::new_cuda(0).unwrap_or_else(|e| panic!("{e}"));
    let planes = box_planes(4.0, 1.0, 1.0);
    let widened: Vec<_> = planes
        .iter()
        .copied()
        .map(GpuFacetPlane::to_halfspace_f64)
        .collect();
    let measured = solid
        .measure_extent(&widened, &std::sync::atomic::AtomicBool::new(false))
        .unwrap_or_else(|e| panic!("{e}"))
        .unwrap_or_else(|| panic!("box is bounded"));
    let extent = FanExtent {
        half_width: (measured.width * 0.5) as f32,
        bounding_radius: measured.radius as f32,
    };
    let stone = FinishedStone::polished(StoneGeometry::planes_only(&planes));
    let cancel = AtomicBool::new(false);
    let own = scorer
        .evaluate(
            stone,
            &GemMaterial::diamond(),
            ObjectiveFidelity::Fast,
            LightingPreset::RingLights,
            &cancel,
        )
        .unwrap_or_else(|e| panic!("{e}"));
    let supplied = scorer
        .evaluate_with_width(
            stone,
            &GemMaterial::diamond(),
            ObjectiveFidelity::Fast,
            LightingPreset::RingLights,
            &cancel,
            extent,
        )
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        own.components.tilt_brilliance_pct.to_bits(),
        supplied.components.tilt_brilliance_pct.to_bits()
    );
    assert_eq!(
        own.components.extinction_pct.to_bits(),
        supplied.components.extinction_pct.to_bits()
    );
    assert_eq!(
        own.components.windowing_pct.to_bits(),
        supplied.components.windowing_pct.to_bits()
    );
}

#[test]
#[ignore = "requires native CUDA/NVRTC; strict CSG/sweep/frost/principal path source-parity audit"]
fn native_cuda_tools_sweeps_frost_and_principal_absorption_match_cpu_bits() {
    let scorer = CudaOpticalScorer::new(0, 32).unwrap_or_else(|e| panic!("{e}"));
    let planes = StandardGemCuts::standard_round_brilliant();
    let materials = [
        GemMaterial::diamond().with_body_color([0.2, 0.1, 0.05]),
        GemMaterial::sapphire(),
        GemMaterial::by_name("Topaz").unwrap_or_else(|| panic!("Topaz fixture")),
    ];
    for base in [
        ToolPrimitive::ball(Vec3::new(0.2, 0.3, 0.0), 0.2),
        ToolPrimitive::cylinder(Vec3::new(0.0, 0.3, 0.0), Vec3::Z, 0.15, 0.4),
        ToolPrimitive::frustum(Vec3::new(0.1, 0.3, 0.0), Vec3::Z, 0.1, 0.2, 0.3),
        ToolPrimitive::bicone(Vec3::new(0.0, 0.3, 0.1), Vec3::Z, 0.2, 0.4),
    ] {
        for sweep in [ToolSweep::None, ToolSweep::AlongAxis, ToolSweep::AcrossAxis] {
            let tools = [base.with_sweep(sweep, 0.1, Vec3::X)];
            for frost in [false, true] {
                let finishes = vec![
                    if frost {
                        FacetFinish::Frosted
                    } else {
                        FacetFinish::Polished
                    };
                    planes.len() + 1
                ];
                for material in &materials {
                    let stone = FinishedStone::new(
                        StoneGeometry {
                            planes: &planes,
                            tools: &tools,
                        },
                        &finishes,
                    );
                    compare(
                        &scorer,
                        stone,
                        material,
                        ObjectiveFidelity::Fast,
                        LightingPreset::RingLights,
                    );
                }
            }
        }
    }
}

#[test]
#[ignore = "requires native CUDA/NVRTC; 724 pose ordering and bounded tile parity"]
fn native_cuda_full_sweep_matches_cpu_with_different_tile_sizes() {
    let planes = StandardGemCuts::emerald_cut();
    let material = GemMaterial::sapphire();
    for tile in [1, 17, 128] {
        let scorer = CudaOpticalScorer::new(0, tile).unwrap_or_else(|e| panic!("{e}"));
        compare(
            &scorer,
            FinishedStone::polished(StoneGeometry::planes_only(&planes)),
            &material,
            ObjectiveFidelity::Full,
            LightingPreset::LightTent,
        );
    }
}

#[test]
#[ignore = "requires native CUDA/NVRTC; request isolation and cancellation audit"]
fn native_cuda_concurrent_candidates_keep_order_and_cancellation() {
    let scorer =
        std::sync::Arc::new(CudaOpticalScorer::new(0, 128).unwrap_or_else(|e| panic!("{e}")));
    std::thread::scope(|scope| {
        for index in 0..32 {
            let scorer = std::sync::Arc::clone(&scorer);
            scope.spawn(move || {
                let planes = if index % 2 == 0 {
                    StandardGemCuts::emerald_cut()
                } else {
                    StandardGemCuts::standard_round_brilliant()
                };
                let material = if index % 3 == 0 {
                    GemMaterial::sapphire()
                } else {
                    GemMaterial::diamond()
                };
                compare(
                    &scorer,
                    FinishedStone::polished(StoneGeometry::planes_only(&planes)),
                    &material,
                    ObjectiveFidelity::Fast,
                    LightingPreset::RingLights,
                );
            });
        }
    });
    let cancelled = AtomicBool::new(true);
    let planes = StandardGemCuts::emerald_cut();
    let result = scorer.evaluate(
        FinishedStone::polished(StoneGeometry::planes_only(&planes)),
        &GemMaterial::diamond(),
        ObjectiveFidelity::Fast,
        LightingPreset::RingLights,
        &cancelled,
    );
    assert!(matches!(result, Err(OpticalError::Cancelled)));
}
