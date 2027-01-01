use super::*;
use crate::env::features::absorption_summary;
use pleochroma::geometry::stone_metrics::{SolidStatus, StoneProportions, build_solid_mesh_geom};
use pleochroma_cut_core::{ObjectivePreset, volumetric_yield};

fn fixture_settings() -> CoreSettings {
    CoreSettings {
        max_steps: 60,
        max_step_deg: 0.5,
        weights: ObjectiveWeights::default(),
        fidelity: ObjectiveFidelity::Fast,
        terminal_score: DEFAULT_TERMINAL_SCORE,
        min_girdle_ratio: DEFAULT_MIN_GIRDLE_RATIO,
        vary_anchored: true,
        task_kind: 0.0,
        lighting: LightingPreset::IsoHemisphere,
        shape_target: None,
        probe_scale_deg: 0.25,
        only_tiers: None,
        angle_bounds: std::collections::BTreeMap::new(),
    }
}

#[test]
fn step_and_probe_must_survive_both_float_conversion_and_normalization() {
    for degrees in [f64::MAX, f64::MIN_POSITIVE, f64::from(f32::from_bits(45))] {
        let mut settings = fixture_settings();
        settings.max_step_deg = degrees;
        assert!(settings.validate().is_err());
        let mut settings = fixture_settings();
        settings.probe_scale_deg = degrees;
        assert!(settings.validate().is_err());
    }
    let mut settings = fixture_settings();
    settings.probe_scale_deg = f64::from(f32::from_bits(46)); // normalizes to the least positive f32
    settings.max_step_deg = f64::from(f32::MAX);
    assert!(settings.validate().is_ok());
}

#[test]
fn objective_weights_must_match_the_nonnegative_observation_coefficients() {
    for index in 0..5 {
        let mut settings = fixture_settings();
        let weight = match index {
            0 => &mut settings.weights.windowing,
            1 => &mut settings.weights.extinction,
            2 => &mut settings.weights.tilt_brilliance,
            3 => &mut settings.weights.yield_weight,
            _ => &mut settings.weights.tone_weight,
        };
        *weight = -0.1;
        assert!(matches!(
            settings.validate(),
            Err(EnvError::InvalidConfig(_))
        ));
    }
    assert!(fixture_settings().validate().is_ok());
}

#[test]
fn reused_geometry_matches_the_independent_mesh_and_measure_paths() {
    for carved in [false, true] {
        let mut design = Design::concave_fixture();
        if !carved {
            design.concave_tiers.clear();
        }
        let material = design_source_material(&design);
        let settings = fixture_settings();
        let preform = preform_volume(&design);
        let actual = evaluate_design(
            &design,
            &material.gem,
            &settings.weights,
            settings.fidelity,
            preform,
            settings.lighting,
            settings.shape_target,
        )
        .expect("fixture scores");
        let solved = design.solve().expect("fixture solves");
        let planes = design.planes_from_solved(&solved);
        let tools = design.tools_for_scoring(&planes);
        assert_eq!(!tools.is_empty(), carved);
        let SolidStatus::Closed(mesh) = build_solid_mesh_geom(&planes, &tools) else {
            panic!("fixture closes");
        };
        let metrics = Design::carved_metrics(measure_solid(&planes), &planes, &tools)
            .expect("fixture measures");
        let proportions = StoneProportions::from_solid(&metrics, &mesh, &planes);
        assert_eq!(actual.width_axis, Some(metrics.width_axis));
        assert_eq!(actual.table_percent, proportions.table_percent);
        let expected_yield = volumetric_yield(metrics.volume, preform.expect("preform volume"))
            .map(|fraction| (fraction * 100.0) as f32);
        assert_eq!(actual.yield_pct, expected_yield);
    }
}

#[test]
fn source_material_reads_the_design_refractive_index() {
    let material = design_source_material(&Design::concave_fixture());
    assert!((material.n_d - 1.54).abs() < 1e-9, "{}", material.n_d);
    assert!((material.critical_angle_deg - critical_angle_deg(1.54)).abs() < 1e-9);
}

#[test]
fn absorption_feature_is_invariant_to_splitting_an_identical_band() {
    let mut gem = design_source_material(&Design::concave_fixture()).gem;
    let band = pleochroma::optics::absorption::AbsorptionBand::new(550.0, 20.0, 0.8);
    gem.absorption.o_ray = vec![band];
    gem.absorption.e_ray.clear();
    let one = absorption_summary(&gem, 550.0);
    gem.absorption.o_ray = vec![
        pleochroma::optics::absorption::AbsorptionBand::new(550.0, 20.0, 0.4),
        pleochroma::optics::absorption::AbsorptionBand::new(550.0, 20.0, 0.4),
    ];
    let split = absorption_summary(&gem, 550.0);
    assert!((one - split).abs() < 1e-6, "{one} != {split}");
}

#[test]
fn source_material_of_a_design_without_a_material_takes_the_i_line_index() {
    // Every `.asc` import carries `MaterialSelection::none()`: the index comes from the
    // design metadata, as a flat (dispersion-free) material.
    let mut design = Design::concave_fixture();
    design.material = MaterialSelection::none();
    let material = design_source_material(&design);
    assert!((material.n_d - 1.54).abs() < 1e-9, "{}", material.n_d);
    assert!((material.critical_angle_deg - critical_angle_deg(1.54)).abs() < 1e-9);
    let at_d = f64::from(material.gem.dispersion.evaluate(589.3));
    assert!((at_d - 1.54).abs() < 1e-4, "{at_d}");
    let spread = material.gem.dispersion.evaluate(486.1) - material.gem.dispersion.evaluate(656.3);
    assert!(
        spread.abs() < 1e-6,
        "flat index has no dispersion: {spread}"
    );
}

#[test]
fn the_fixture_returns_light_so_the_core_accepts_it() {
    let design = Design::concave_fixture();
    let material = design_source_material(&design);
    let core = EnvCore::new(
        design,
        material.gem,
        fixture_settings(),
        RewardConfig::default(),
    )
    .expect("the fixture returns light face-up");
    assert!(core.base_components().tilt_brilliance_pct > 0.0);
    assert_eq!(core.weights(), &ObjectiveWeights::default());
}

#[test]
fn girdle_gate_rules() {
    assert!(girdle_ok(None, None, 0.5));
    assert!(!girdle_ok(Some(1.0), None, 0.5));
    assert!(girdle_ok(Some(1.0), Some(0.6), 0.5));
    assert!(!girdle_ok(Some(1.0), Some(0.4), 0.5));
    assert!(!girdle_ok(Some(1.0), Some(0.0), 0.0));
}

#[test]
fn tone_objectives_are_scored_at_construction() {
    let design = Design::concave_fixture();
    let material = design_source_material(&design);
    for preset in [ObjectivePreset::LightenDark, ObjectivePreset::IntensifyPale] {
        let settings = CoreSettings {
            weights: preset.weights(),
            ..fixture_settings()
        };
        let accepted = EnvCore::new(
            design.clone(),
            material.gem.clone(),
            settings,
            RewardConfig::default(),
        );
        assert!(accepted.is_ok(), "{preset:?}");
    }
    // Every other preset builds.
    let settings = CoreSettings {
        weights: ObjectivePreset::KeepWeight.weights(),
        ..fixture_settings()
    };
    assert!(
        EnvCore::new(design, material.gem, settings, RewardConfig::default()).is_ok(),
        "a yield weight is supported"
    );
}

#[test]
fn the_score_carries_the_yield_only_when_it_is_weighted_and_measurable() {
    let design = Design::concave_fixture();
    let gem = design_source_material(&design).gem;
    let volume = preform_volume(&design);
    assert!(volume.is_some(), "the fixture's block preform measures");
    let evaluate = |weights: &ObjectiveWeights, volume| {
        evaluate_design(
            &design,
            &gem,
            weights,
            ObjectiveFidelity::Fast,
            volume,
            LightingPreset::IsoHemisphere,
            None,
        )
        .expect("the fixture scores")
    };

    // Weight zero: the optical score, bit for bit, whatever the yield is.
    let optical_weights = ObjectiveWeights::default();
    let optical = evaluate(&optical_weights, volume);
    assert_eq!(optical.score, optical_weights.score(&optical.components));
    assert!(optical.yield_pct.is_some());

    // A positive weight and a measurable yield: the yield loss joins the score.
    let weights = ObjectivePreset::KeepWeight.weights();
    let weighted = evaluate(&weights, volume);
    let yield_pct = weighted.yield_pct.expect("measurable");
    assert!(yield_pct > 0.0 && yield_pct.is_finite());
    assert_eq!(
        weighted.score,
        weights.score_with_yield(&weighted.components, 100.0 - yield_pct)
    );
    assert_ne!(weighted.score, weights.score(&weighted.components));
    // The optical measurements do not depend on the weights.
    assert_eq!(weighted.components, optical.components);

    // No preform volume: the yield cannot be measured and the optics score alone.
    let blind = evaluate(&weights, None);
    assert_eq!(blind.yield_pct, None);
    assert_eq!(blind.score, weights.score(&blind.components));
}

#[test]
fn objective_score_falls_back_to_the_optics() {
    let components = ObjectiveComponents {
        windowing_pct: 20.0,
        extinction_pct: 30.0,
        tilt_brilliance_pct: 70.0,
    };
    let weights = ObjectivePreset::KeepWeight.weights();
    assert_eq!(
        objective_score(&weights, &components, None),
        weights.score(&components)
    );
    assert_eq!(
        objective_score(&weights, &components, Some(40.0)),
        weights.score_with_yield(&components, 60.0)
    );
    let plain = ObjectiveWeights::default();
    assert_eq!(
        objective_score(&plain, &components, Some(40.0)),
        plain.score(&components)
    );
}

/// P1-15: `to_gpu_planes` refuses the whole plane arrangement with a typed error when one
/// plane is degenerate, instead of dropping it or handing the scorer a NaN normal.
#[test]
fn to_gpu_planes_propagates_refused_planes_all_or_none() {
    let good = (glam::DVec3::Y, 0.5);
    assert_eq!(to_gpu_planes(&[good]).map(|planes| planes.len()), Ok(1));
    assert_eq!(
        to_gpu_planes(&[good, (glam::DVec3::ZERO, 1.0)]),
        Err(FacetPlaneError::ZeroNormal)
    );
    assert_eq!(
        to_gpu_planes(&[good, (glam::DVec3::Y, f64::MAX)]),
        Err(FacetPlaneError::NonFinite)
    );
}

/// P2-17: one live CUDA service refuses an unsupported Fast request without losing valid work,
/// and the environment routes unsupported geometry and unsupported optics to the counted CPU
/// reference instead of latching a service failure.
#[cfg(feature = "cuda")]
mod p2_17 {
    use super::*;
    use crate::{
        env::EnvExecution,
        gpu_optics::{CudaOpticalScorer, OpticalError, ScoredOptics},
    };
    use pleochroma::{
        color::metrics::FinishedStone,
        geometry::{cuts::StandardGemCuts, tool::StoneGeometry},
        optics::absorption::{AbsorptionBand, AbsorptionTensor},
    };
    use std::sync::atomic::AtomicBool;

    fn assert_same_optics(actual: &ScoredOptics, expected: &ScoredOptics) {
        assert_eq!(actual.poses, expected.poses);
        assert_eq!(actual.measurement, expected.measurement);
        let values = |score: &ScoredOptics| {
            [
                score.components.tilt_brilliance_pct,
                score.components.extinction_pct,
                score.components.windowing_pct,
                score.tone.l_star,
                score.tone.chroma,
                score.tone.hue_deg,
                score.tone.returned_fraction,
                score.tone.mean_path_units,
            ]
            .map(f32::to_bits)
        };
        assert_eq!(values(actual), values(expected));
    }

    /// P2-17: valid Fast candidates coalescing on one live scorer keep their results while one
    /// unsupported 4091-plane request returns `Unsupported` without latching a first error.
    #[test]
    #[ignore = "requires explicitly authorized NVIDIA CUDA/NVRTC execution"]
    fn unsupported_geometry_does_not_poison_a_live_optical_service() {
        let scorer = CudaOpticalScorer::new(0, 128).expect("CUDA optical scorer");
        let material = GemMaterial::diamond();
        let valid = [
            StandardGemCuts::standard_round_brilliant(),
            StandardGemCuts::emerald_cut(),
        ];
        let unsupported: Vec<GpuFacetPlane> = (0..4091)
            .map(|i| {
                let phi = std::f32::consts::TAU * i as f32 / 4091.0;
                GpuFacetPlane::try_new(glam::Vec3::new(0.6 * phi.cos(), 0.8, 0.6 * phi.sin()), -1.0)
                    .expect("valid ring normal")
            })
            .collect();
        let evaluate = |planes: &[GpuFacetPlane]| {
            scorer.evaluate(
                FinishedStone::polished(StoneGeometry::planes_only(planes)),
                &material,
                ObjectiveFidelity::Fast,
                LightingPreset::RingLights,
                &AtomicBool::new(false),
            )
        };
        let references: Vec<_> = valid
            .iter()
            .map(|planes| evaluate(planes.as_slice()).expect("valid Fast reference"))
            .collect();
        let (valid_results, unsupported_results) = std::thread::scope(|scope| {
            let valid_handles: Vec<_> = (0..4)
                .map(|_| {
                    let evaluate = &evaluate;
                    let valid = &valid;
                    scope.spawn(move || {
                        let mut results = Vec::new();
                        for _ in 0..4 {
                            for planes in valid {
                                results.push(evaluate(planes.as_slice()));
                            }
                        }
                        results
                    })
                })
                .collect();
            let unsupported_handle = {
                let evaluate = &evaluate;
                let unsupported = &unsupported;
                scope.spawn(move || {
                    (0..4)
                        .map(|_| evaluate(unsupported.as_slice()))
                        .collect::<Vec<_>>()
                })
            };
            let valid_results: Vec<_> = valid_handles
                .into_iter()
                .map(|handle| handle.join().expect("valid worker thread"))
                .collect();
            let unsupported_results = unsupported_handle
                .join()
                .expect("unsupported worker thread");
            (valid_results, unsupported_results)
        });
        for thread in valid_results {
            assert_eq!(thread.len(), valid.len() * 4);
            for (repeat, result) in thread.into_iter().enumerate() {
                assert_same_optics(
                    &result.expect("valid Fast result"),
                    &references[repeat % valid.len()],
                );
            }
        }
        assert_eq!(unsupported_results.len(), 4);
        for result in unsupported_results {
            match result {
                Err(OpticalError::Unsupported(reason)) => {
                    assert!(
                        reason.contains("4091") && reason.contains("4090"),
                        "{reason}"
                    );
                }
                Err(error) => panic!("expected Unsupported, got {error}"),
                Ok(_) => panic!("a 4091-plane request must not be scored"),
            }
        }
        let diagnostics = scorer.diagnostics();
        assert!(
            diagnostics.first_error.is_none(),
            "{:?}",
            diagnostics.first_error
        );
    }

    /// P2-17: on one live `EnvExecution`, an unsupported candidate geometry is counted as a
    /// CPU fallback before any native solid call, and valid candidates before and after keep
    /// bitwise equal native results without latching a service failure.
    #[test]
    #[ignore = "requires explicitly authorized NVIDIA CUDA/NVRTC execution"]
    fn env_execution_counts_unsupported_geometry_as_cpu_fallback() {
        use pleochroma::geometry::meet_solver::MeetConstraint;
        let execution = EnvExecution::new_cuda(0).expect("CUDA environment execution");
        let settings = fixture_settings();
        let mut valid = Design::concave_fixture();
        valid.concave_tiers.clear();
        valid.concave_tier_ids.clear();
        let gem = design_source_material(&valid).gem;
        let volume = preform_volume(&valid);
        let before = crate::env::evaluation::evaluate_configured(
            &valid,
            &gem,
            &settings,
            volume,
            Some(&execution),
        )
        .expect("valid candidate on the native route");
        let snapshot = execution.snapshot();
        assert_eq!(snapshot.cuda_optical_requests, 1);
        assert_eq!(snapshot.cpu_optical_fallbacks, 0);
        assert!(snapshot.failure.is_none(), "{:?}", snapshot.failure);

        // 4091 distinct facet planes exceed the native solid limit before any native call.
        let mut oversized = Design::concave_fixture();
        oversized.concave_tiers.clear();
        oversized.concave_tier_ids.clear();
        oversized.meta.gear_teeth = 4096;
        for tier in &mut oversized.tiers {
            for index in &mut tier.indices {
                *index *= 256.0;
            }
        }
        let base_planes = oversized
            .planes_from_solved(&oversized.solve().expect("base solve"))
            .len();
        let mut broad = oversized.tiers[0].clone();
        broad.name = "Broad".to_owned();
        broad.angle_deg = 60.0;
        broad.indices = (0..(4091 - base_planes)).map(|i| i as f64).collect();
        broad.constraint = MeetConstraint::ScaleReference(100.0);
        broad.detached.clear();
        broad.imported_meet = None;
        broad.original_notes = None;
        oversized.tiers.push(broad);
        oversized.ensure_tier_ids();
        let solved = oversized
            .solve()
            .expect("oversized design keeps its given masts");
        assert_eq!(oversized.planes_from_solved(&solved).len(), 4091);
        let oversized_gem = design_source_material(&oversized).gem;
        let refused = crate::env::evaluation::evaluate_configured(
            &oversized,
            &oversized_gem,
            &settings,
            preform_volume(&oversized),
            Some(&execution),
        );
        assert!(matches!(refused, Err(EvalFailure::NotClosed)));
        let snapshot = execution.snapshot();
        assert_eq!(snapshot.cpu_optical_fallbacks, 1);
        let reason = snapshot
            .last_fallback
            .as_deref()
            .expect("geometry fallback reason");
        assert!(
            reason.contains("4091") && reason.contains("4090"),
            "{reason}"
        );
        assert!(snapshot.failure.is_none(), "{:?}", snapshot.failure);

        let after = crate::env::evaluation::evaluate_configured(
            &valid,
            &gem,
            &settings,
            volume,
            Some(&execution),
        )
        .expect("valid candidate after refusals");
        assert_eq!(after.score.to_bits(), before.score.to_bits());
        assert_eq!(after.components, before.components);
        assert_eq!(
            after.tone.returned_fraction.to_bits(),
            before.tone.returned_fraction.to_bits()
        );
        let snapshot = execution.snapshot();
        assert_eq!(snapshot.cpu_optical_fallbacks, 1);
        assert_eq!(snapshot.cuda_optical_requests, 2);
        assert!(snapshot.failure.is_none(), "{:?}", snapshot.failure);
        assert!(execution.check().is_ok(), "{:?}", execution.check().err());
    }

    /// P2-17: an optical request the native path cannot serve (absorption band limit) is
    /// refused at `prepare_optics`, counted as a CPU fallback, and served by the reference
    /// without latching a service failure.
    #[test]
    #[ignore = "requires explicitly authorized NVIDIA CUDA/NVRTC execution"]
    fn env_execution_counts_unsupported_absorption_material_as_cpu_fallback() {
        let execution = EnvExecution::new_cuda(0).expect("CUDA environment execution");
        let settings = fixture_settings();
        let mut valid = Design::concave_fixture();
        valid.concave_tiers.clear();
        valid.concave_tier_ids.clear();
        let volume = preform_volume(&valid);
        let mut banded = design_source_material(&valid).gem;
        banded.absorption =
            AbsorptionTensor::isotropic(vec![AbsorptionBand::new(540.0, 30.0, 0.7)]);
        banded.absorption.o_ray = vec![AbsorptionBand::new(540.0, 30.0, 0.7); 4097];
        let evaluated = crate::env::evaluation::evaluate_configured(
            &valid,
            &banded,
            &settings,
            volume,
            Some(&execution),
        )
        .expect("counted CPU reference serves the band-limited material");
        assert!(evaluated.score.is_finite());
        let snapshot = execution.snapshot();
        assert_eq!(snapshot.cpu_optical_fallbacks, 1);
        assert_eq!(snapshot.cuda_optical_requests, 0);
        let reason = snapshot
            .last_fallback
            .as_deref()
            .expect("optical fallback reason");
        assert!(
            reason.contains("o_ray") && reason.contains("4096"),
            "{reason}"
        );
        assert!(snapshot.failure.is_none(), "{:?}", snapshot.failure);
        assert!(execution.check().is_ok(), "{:?}", execution.check().err());
    }
}
