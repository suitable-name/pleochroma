//! More tests of the forward tracer: the disk cache, record compression, the white furnace, the
//! Jacobian, the light model and small utilities.

use std::sync::atomic::AtomicBool;

use glam::DVec3;

use super::{
    CacheStatus, ForwardInput, ForwardOptions, ForwardRecords, ForwardStats, PathRecord, PixelLoss,
    RigLighting, SpectralModel, SpectralSetup, StoneIndex, SurfaceClass, SurfaceMap, ViewRecords,
    ViewTraceInput, WhiteFrame, build_spectral, cache,
    compress::{CompressScratch, compress},
    evaluate, for_each_pixel_jacobian, for_each_pixel_jacobian_in_view,
    parallel::{run_indexed, thread_count, thread_count_calls},
    rng::{PixelSequence, Rng},
    tests::{Fixture, bicolour, centre_grid, colour_rig, cube_fixture, mean_channel, ortho_pose},
    trace_rig,
};
use crate::rough_plan::{
    camera_spectral::{CameraResponse, GRID_LEN, ResponseTier},
    colour_fit::test_rng::Lcg,
    locate::{RigProfile, box_mesh},
    photometry::{
        CalibrationFrames, LinearImage, NoiseModel, PhotometryError, PixelMask, SourceKind,
        ViewCalibration, WorkingGrid, flag,
    },
};

// ---------------------------------------------------------------------------------------------
// Cache
// ---------------------------------------------------------------------------------------------

/// A temporary directory that goes away when it is dropped, also when an assertion fails.
struct TempDir(std::path::PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("zfwd-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

// ---------------------------------------------------------------------------------------------
// White furnace
// ---------------------------------------------------------------------------------------------

/// The traced records of a thin plate seen at about 37 degrees from its large face (a grid of 8 by
/// 8 pixels, 256 samples each), lit from everywhere with level 1 and not absorbing, with
/// microfacets of this `alpha`.
fn furnace_records(roughness: f32) -> ForwardRecords {
    let direction = DVec3::new(0.8, 0.5, 0.33).normalize();
    let pose = ortho_pose(-100.0 * direction);
    let mut fixture = cube_fixture(DVec3::new(-100.0, 0.0, 0.0), 1.5, 1.0);
    fixture.mesh = box_mesh(DVec3::new(0.5, 10.0, 10.0)).expect("a plate");
    fixture.rig = colour_rig(&pose, 1.5, 1.0, RigLighting::uniform_surround());
    fixture.surfaces = SurfaceMap::frosted(roughness);
    fixture.options.samples = 256;
    fixture.trace()
}

/// A smooth frosted plate in a white furnace conserves energy.
#[test]
fn a_frosted_plate_in_a_white_furnace_conserves_energy() {
    // Everything that enters comes out again, either reflected towards the camera or
    // transmitted, up to the single-scattering loss of the microfacet model.
    let records = furnace_records(0.05);
    for c in 0..3 {
        let mean = mean_channel(&records, 0.0, c);
        assert!(
            (mean - 1.0).abs() < 0.03,
            "channel {c}: the furnace gives {mean}"
        );
    }
    assert!(records.lost_depth_fraction() < 0.01);
    assert!(records.valid_pixels() >= 32);
}

/// At a rough surface (`alpha` 0.3) the model loses the energy that shadowing and masking take
/// and no further bounce returns, at both faces of the plate, and the samples whose microfacet
/// sends the ray to the wrong side are lost too: about a fifth here (0.81 measured), never a
/// gain. The bounds pin the loss the fit has to live with: between 10 and 28 percent (the
/// Monte-Carlo noise of the mean over the pixels is about 1 percent). The grid is the 8 by 8
/// pixels of the smooth plate above, so it runs as fast as that test.
#[test]
fn a_rough_plate_in_a_white_furnace_loses_the_single_scattering_share() {
    let records = furnace_records(0.3);
    for c in 0..3 {
        let mean = mean_channel(&records, 0.0, c);
        assert!(
            mean > 0.72 && mean < 0.90,
            "channel {c}: the rough furnace gives {mean}"
        );
    }
    assert!(records.valid_pixels() >= 32);
}

// ---------------------------------------------------------------------------------------------
// Jacobian
// ---------------------------------------------------------------------------------------------

/// `alpha_z(lambda) = p[2z] + p[2z + 1] u`, `u = (lambda - 550) / 150`.
struct TiltModel;

impl SpectralModel for TiltModel {
    fn n_params(&self) -> usize {
        4
    }

    fn alpha(&self, zone: usize, lambda_nm: f64, params: &[f64]) -> f64 {
        let u = (lambda_nm - 550.0) / 150.0;
        params[2 * zone + 1].mul_add(u, params[2 * zone])
    }

    fn dalpha(&self, zone: usize, lambda_nm: f64, _params: &[f64], out: &mut [f64]) {
        out.fill(0.0);
        out[2 * zone] = 1.0;
        out[2 * zone + 1] = (lambda_nm - 550.0) / 150.0;
    }
}

#[test]
fn the_jacobian_matches_finite_differences() {
    let mut fixture = cube_fixture(DVec3::new(-100.0, 0.0, 0.0), 1.5, 1.0);
    fixture.zones = Some(bicolour());
    fixture.options.samples = 32;
    fixture.index = StoneIndex::Dispersion(
        pleochroma::optics::dispersion::DispersionModel::Sellmeier1 { b1: 1.2, c1: 0.01 },
    );
    fixture.options.trace_dispersion = true;
    let records = fixture.trace();
    let params = [0.10, 0.04, 0.35, -0.05];

    let mut rows: Vec<([f64; 3], Vec<f64>)> = Vec::new();
    let never = AtomicBool::new(false);
    for_each_pixel_jacobian(&records, &params, &TiltModel, &never, &mut |pixel| {
        if rows.len() < 6 {
            rows.push((pixel.rgb, pixel.jacobian.to_vec()));
        }
    })
    .expect("evaluates");
    assert_eq!(rows.len(), 6);

    let h = 1e-5;
    for j in 0..4 {
        let at = |delta: f64| {
            let mut p = params;
            p[j] += delta;
            let mut out: Vec<[f64; 3]> = Vec::new();
            for_each_pixel_jacobian(&records, &p, &TiltModel, &never, &mut |pixel| {
                if out.len() < 6 {
                    out.push(pixel.rgb);
                }
            })
            .expect("evaluates");
            out
        };
        let (plus, minus) = (at(h), at(-h));
        for (k, (_, jac)) in rows.iter().enumerate() {
            for c in 0..3 {
                let numeric = (plus[k][c] - minus[k][c]) / (2.0 * h);
                let analytic = jac[c * 4 + j];
                assert!(
                    (numeric - analytic).abs() < 1e-4f64.mul_add(analytic.abs(), 1e-6),
                    "pixel {k} channel {c} parameter {j}: {analytic} against {numeric}"
                );
            }
        }
    }

    // The visitor's prediction agrees with `evaluate` at the first valid pixel (the first row).
    let plain = evaluate(&records, &|z, l| TiltModel.alpha(z, l, &params));
    let first_valid = plain[0]
        .valid
        .iter()
        .position(|&v| v)
        .expect("a valid pixel");
    let (rgb, _) = &rows[0];
    for c in 0..3 {
        assert!((f64::from(plain[0].rgb[first_valid][c]) - rgb[c]).abs() < 1e-5);
    }
    assert!(
        for_each_pixel_jacobian(&records, &params[..3], &TiltModel, &never, &mut |_| {}).is_err()
    );
}

/// A serial sweep over the pixels reads the cancel flag before every pixel, so a raised
/// flag ends it with `Cancelled` before any pixel is visited (not after the whole pass), and a
/// flag raised from inside the visitor stops the sweep at the next pixel.
#[test]
fn a_serial_pixel_sweep_stops_at_the_next_pixel_once_cancel_is_raised() {
    let mut fixture = cube_fixture(DVec3::new(-100.0, 0.0, 0.0), 1.5, 1.0);
    fixture.zones = Some(bicolour());
    fixture.options.samples = 8;
    let records = fixture.trace();
    let params = [0.10, 0.04, 0.35, -0.05];

    let raised = AtomicBool::new(true);
    let mut visited = 0_usize;
    let result = for_each_pixel_jacobian(&records, &params, &TiltModel, &raised, &mut |_| {
        visited += 1;
    });
    assert_eq!(result.err(), Some(super::ForwardError::Cancelled));
    assert_eq!(visited, 0, "a raised flag visits no pixel");

    let flag = AtomicBool::new(false);
    let mut visited = 0_usize;
    let result = for_each_pixel_jacobian(&records, &params, &TiltModel, &flag, &mut |_| {
        visited += 1;
        if visited == 3 {
            flag.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    });
    assert_eq!(result.err(), Some(super::ForwardError::Cancelled));
    assert_eq!(visited, 3, "the sweep ends at the pixel after the raise");

    let in_view =
        for_each_pixel_jacobian_in_view(&records, &params, &TiltModel, 0, &raised, &mut |_| {});
    assert_eq!(in_view.err(), Some(super::ForwardError::Cancelled));
}

// ---------------------------------------------------------------------------------------------
// Utilities
// ---------------------------------------------------------------------------------------------

#[test]
fn surface_map_overrides_stay_sorted_and_replace() {
    let map = SurfaceMap::frosted(0.2)
        .with_override(9, SurfaceClass::Polished)
        .with_override(3, SurfaceClass::Frosted { roughness: 0.4 })
        .with_override(9, SurfaceClass::Frosted { roughness: 0.1 });
    assert_eq!(map.overrides().len(), 2);
    assert!(map.overrides().windows(2).all(|w| w[0].0 < w[1].0));
    assert_eq!(map.class_of(9), SurfaceClass::Frosted { roughness: 0.1 });
    assert_eq!(map.class_of(3), SurfaceClass::Frosted { roughness: 0.4 });
    assert_eq!(map.class_of(5), SurfaceClass::Frosted { roughness: 0.2 });
}

#[test]
fn counter_based_numbers_depend_only_on_their_key() {
    let mut first_rng = Rng::keyed(1, 2, 3, 4, 5);
    let mut same_key = Rng::keyed(1, 2, 3, 4, 5);
    let mut other_key = Rng::keyed(1, 2, 3, 5, 5);
    let first: Vec<f64> = (0..4).map(|_| first_rng.next_f64()).collect();
    assert_eq!(
        first,
        (0..4).map(|_| same_key.next_f64()).collect::<Vec<_>>()
    );
    assert_ne!(first[0], other_key.next_f64());
    assert!(first.iter().all(|v| (0.0..1.0).contains(v)));

    // The R3 points of a pixel stay in the unit cube and spread out.
    let sequence = PixelSequence::new(0, 1, 2);
    let mut cells = [false; 16];
    for index in 0..64 {
        let [px, py, lambda] = sequence.point(index);
        assert!(
            (0.0..1.0).contains(&px) && (0.0..1.0).contains(&py) && (0.0..1.0).contains(&lambda)
        );
        // px and py are asserted to be in 0..1 just above, so the cell indices are in 0..4.
        let cell =
            pleochroma::cast::f64_to_usize(px * 4.0) * 4 + pleochroma::cast::f64_to_usize(py * 4.0);
        cells[cell] = true;
    }
    assert!(cells.iter().all(|&hit| hit), "64 points reach all 16 cells");
}

/// The results come back in order for any thread count, and the thread count rule is
/// applied once per `run_indexed` call (see the next test).
#[test]
fn indexed_runs_return_results_in_order_for_any_thread_count() {
    let cancel = AtomicBool::new(false);
    for threads in [1, 3, 16] {
        let results = run_indexed(50, threads, &cancel, &|i| i * i, &mut |_| {});
        assert!(results.iter().enumerate().all(|(i, r)| *r == Some(i * i)));
    }
    assert_eq!(thread_count(16, 3), 3);
    assert_eq!(thread_count(0, 0), 1);
    let stop = AtomicBool::new(true);
    let none = run_indexed(5, 2, &stop, &|i| i, &mut |_| {});
    assert!(none.iter().all(Option::is_none));
}

/// The thread count is worked out once per `run_indexed` call, and a rig trace makes one
/// such call; a second application of the rule on the way (such as clamping the count in
/// the caller and again inside `run_indexed`) raises the counter above one. This replaces the
/// idempotence assertion, which the old double application passed too, because the rule gives the
/// same number when applied to its own result.
#[test]
fn the_thread_count_is_applied_once_per_indexed_run() {
    let cancel = AtomicBool::new(false);
    let before = thread_count_calls();
    let _ = run_indexed(9, 4, &cancel, &|i| i, &mut |_| {});
    assert_eq!(
        thread_count_calls() - before,
        1,
        "one application per run_indexed"
    );

    let fixture = cube_fixture(DVec3::new(-100.0, 0.0, 0.0), 1.5, 1.0);
    let before = thread_count_calls();
    let traced = trace_rig(&fixture.input(), &cancel, &mut |_| {});
    assert!(traced.is_ok(), "the cube traces");
    assert_eq!(
        thread_count_calls() - before,
        1,
        "trace_rig applies the thread count once, in its one run_indexed call"
    );
}

#[test]
fn cancelling_returns_an_error_and_caches_nothing() {
    let guard = TempDir::new("cancel");
    let dir = guard.0.clone();
    let fixture = cube_fixture(DVec3::new(-100.0, 0.0, 0.0), 1.5, 1.0);
    let mut input = fixture.input();
    input.cache_dir = Some(&dir);
    let stop = AtomicBool::new(true);
    let result = trace_rig(&input, &stop, &mut |_| {});
    assert_eq!(result.err(), Some(super::ForwardError::Cancelled));
    assert!(!cache::cache_path(&dir, cache::cache_key(&input)).exists());
}

#[test]
fn bad_input_is_refused() {
    let mut fixture = cube_fixture(DVec3::new(-100.0, 0.0, 0.0), 1.5, 1.0);
    fixture.views = Vec::new();
    assert_eq!(
        trace_rig(&fixture.input(), &AtomicBool::new(false), &mut |_| {}).err(),
        Some(super::ForwardError::NoViews)
    );
    let mut fixture = cube_fixture(DVec3::new(-100.0, 0.0, 0.0), 1.5, 1.0);
    fixture.views = vec![super::ViewTraceInput::new(3, centre_grid())];
    assert!(matches!(
        trace_rig(&fixture.input(), &AtomicBool::new(false), &mut |_| {}).err(),
        Some(super::ForwardError::BadView(0))
    ));
    let mut fixture = cube_fixture(DVec3::new(-100.0, 0.0, 0.0), 1.5, 1.0);
    fixture.options.samples = 1;
    assert!(matches!(
        trace_rig(&fixture.input(), &AtomicBool::new(false), &mut |_| {}).err(),
        Some(super::ForwardError::BadOptions(_))
    ));
    // A camera that sees nothing in the range.
    let mut fixture = cube_fixture(DVec3::new(-100.0, 0.0, 0.0), 1.5, 1.0);
    let mut sensitivity = [[0.0; GRID_LEN]; 3];
    sensitivity[0][0] = 1.0;
    fixture.camera =
        CameraResponse::from_grid(sensitivity, ResponseTier::Measured).expect("finite");
    assert!(matches!(
        trace_rig(&fixture.input(), &AtomicBool::new(false), &mut |_| {}).err(),
        Some(super::ForwardError::BadSpectrum(_))
    ));
}

// ---------------------------------------------------------------------------------------------
// Monte-Carlo statistics
// ---------------------------------------------------------------------------------------------

/// A polished slab: the clear-stone mean is `(1 - R) / (1 + R)`, the mean at the pixel's reference
/// absorption (optical depth 1 at its 10 mm path) is `(1 - R)^2 e^-1` to the multiple-reflection
/// correction, and the variance of a deterministic slab is zero at both.
#[test]
fn the_monte_carlo_statistics_are_kept_at_zero_and_at_unit_optical_depth() {
    let fixture = cube_fixture(DVec3::new(-100.0, 0.0, 0.0), 1.5, 1.0);
    let records = fixture.trace();
    let view = &records.views[0];
    let reflectance = 0.04_f64;
    let clear = (1.0 - reflectance) / (1.0 + reflectance);
    let at_unit_depth = (1.0 - reflectance).powi(2) * (-1.0_f64).exp();
    // A pixel is a few hundred Fresnel-roulette samples, so judge the mean over the pixels.
    let (mut seen, mut sum_clear, mut sum_ref) = (0_usize, 0.0_f64, 0.0_f64);
    for p in 0..view.pixel_count() {
        if !view.is_valid(p) {
            continue;
        }
        let (mean_clear, mean_ref) = (f64::from(view.mc_mean_clear[p]), f64::from(view.mc_mean[p]));
        assert!(
            mean_ref <= mean_clear,
            "pixel {p}: {mean_ref} against {mean_clear}"
        );
        assert!(view.mc_variance_clear[p].is_finite() && view.mc_variance_clear[p] >= 0.0);
        assert!(view.mc_variance[p].is_finite() && view.mc_variance[p] >= 0.0);
        sum_clear += mean_clear;
        sum_ref += mean_ref;
        seen += 1;
    }
    assert!(seen >= 32);
    let (mean_clear, mean_ref) = (sum_clear / seen as f64, sum_ref / seen as f64);
    assert!(
        (mean_clear / clear - 1.0).abs() < 0.01,
        "clear {mean_clear} against {clear}"
    );
    assert!(
        (mean_ref / at_unit_depth - 1.0).abs() < 0.03,
        "reference {mean_ref} against {at_unit_depth}"
    );
}

/// On a long path the clear-stone transmittance is judged, not the one at a fixed absorption that
/// underflows (a 0.3/mm estimate over a 60 mm block is about e^-18, below any absolute error
/// target at once): every pixel that reports itself converged reaches its relative target on the
/// clear transmittance, or has a standard error below the absolute one.
#[test]
fn convergence_is_judged_on_the_clear_stone_transmittance() {
    let mut fixture = cube_fixture(DVec3::new(-100.0, 0.0, 0.0), 1.5, 1.0);
    fixture.mesh = box_mesh(DVec3::splat(30.0)).expect("a block");
    fixture.surfaces = SurfaceMap::frosted(0.2);
    fixture.options.samples = 32;
    fixture.options.max_sample_factor = 4;
    let records = fixture.trace();
    let view = &records.views[0];
    let target = fixture.options.target_rel_error;
    let mut valid = 0;
    for p in 0..view.pixel_count() {
        if !view.is_valid(p) {
            continue;
        }
        valid += 1;
        let relative = if view.mc_mean_clear[p] > 0.0 {
            f64::from(view.mc_variance_clear[p]).sqrt() / f64::from(view.mc_mean_clear[p])
        } else {
            0.0
        };
        let converged = view.status[p] & super::status::NOT_CONVERGED == 0;
        assert!(
            !converged
                || relative <= target * 1.0001
                || f64::from(view.mc_variance_clear[p]).sqrt() <= 1.0001e-4,
            "pixel {p}: converged with a relative error {relative}"
        );
    }
    assert!(valid > 0, "the block leaves usable pixels");
}

/// Without some or all of its helpers a run gives the same list, and it stops asking at the
/// first refusal.
#[test]
fn a_refused_lane_changes_no_result() {
    use pleochroma::share_out::refuse_helpers;
    use std::{
        collections::HashSet,
        sync::{Mutex, PoisonError, atomic::Ordering},
        thread::{self, ThreadId},
    };

    for (after, stop_at_nine) in [
        (None, false),
        (Some(1), false),
        (Some(0), false),
        (Some(0), true),
    ] {
        let cancel = AtomicBool::new(false);
        let threads: Mutex<HashSet<ThreadId>> = Mutex::new(HashSet::new());
        let work = |i: usize| {
            threads
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(thread::current().id());
            if stop_at_nine && i == 9 {
                cancel.store(true, Ordering::Relaxed);
            }
            i * i
        };
        let refused = after.map(refuse_helpers);
        let mut reports = Vec::new();
        let results = run_indexed(50, 4, &cancel, &work, &mut |done| reports.push(done));
        let row = (after, stop_at_nine);
        let done = if stop_at_nine { 10 } else { 50 };
        let expected: Vec<Option<usize>> = (0..50).map(|i| (i < done).then_some(i * i)).collect();
        assert_eq!(results, expected, "{row:?}");
        if let Some(refused) = &refused {
            assert_eq!(refused.refused(), 1, "{row:?}");
        }
        if row == (Some(0), false) {
            let threads = threads.lock().unwrap_or_else(PoisonError::into_inner);
            assert_eq!(*threads, HashSet::from([thread::current().id()]));
            assert_eq!(reports, (1..=50).collect::<Vec<_>>());
        }
    }
}

mod light;
mod record_cache;
mod spectral;
