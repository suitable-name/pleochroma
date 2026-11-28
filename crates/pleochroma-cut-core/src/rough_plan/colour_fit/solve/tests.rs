//! Tests of the inverse solver.
//!
//! Synthetic photos are made from the forward tracer's own records (so the physics agrees with
//! the fit by construction) with a seeded Gaussian noise. The checks cover the recovered
//! amplitudes and amounts, the bicolour, the cross-validation, the calibration of the covariance,
//! determinism across thread counts, cancellation and the zoning suggestion.

use std::sync::atomic::AtomicBool;

use glam::DVec3;
use pleochroma::{
    color::body_color::{Illuminant, delta_e_2000},
    optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        materials::{AbsorptionUnit, variants::face_up_swatch_path},
        zoning::{Zone, ZoneAbsorption, ZoneShape, ZonedAbsorption},
    },
};

use super::{
    FIT_BASIS_NM, FIT_VERSION, FitConfig, FitError, FitStage, FitWarning, ModelKind, ObservedView,
    ResidualMap, SmoothBasisModel, WarningKind,
    diagnostics::moran_i,
    fit_records,
    linalg::{inverse_spd, solve_spd},
    models::ChromophoreModel,
    predict::{face_up_path_mm, zone_lab},
    select::chi_square_quantile,
};
use crate::rough_plan::{
    camera_spectral::{BacklightSpectrum, CameraResponse},
    colour_fit::{
        ColourRig,
        forward::{
            ForwardInput, ForwardOptions, ForwardRecords, PanelGeom, RigLighting, SpectralModel,
            StoneIndex, SurfaceMap, ViewTraceInput, evaluate, trace_rig,
        },
    },
    locate::{Projection, RigProfile, Rigid, ViewPose, box_mesh},
    photometry::WorkingGrid,
    shape::RoughMesh,
    zoned_plan::{CodecError, MAX_TEXT_BYTES, decode_fit, encode_fit},
};

// ---------------------------------------------------------------------------------------------
// Fixtures
// ---------------------------------------------------------------------------------------------

/// Camera positions around a 10 mm cube at the origin (up is +Z; none looks along it).
const POSITIONS: [(f64, f64, f64); 4] = [
    (0.0, -100.0, 0.0),
    (-70.0, -70.0, 30.0),
    (70.0, -70.0, -30.0),
    (0.0, -80.0, 60.0),
];

fn ortho_pose(position: DVec3) -> ViewPose {
    ViewPose::look_at(
        "test",
        position,
        DVec3::ZERO,
        DVec3::Z,
        Projection::Orthographic { px_per_mm: 10.0 },
        [200, 200],
    )
}

/// A 10 x 10 working grid over the central 8 mm square of the image.
fn window_grid() -> WorkingGrid {
    WorkingGrid::fit([60, 60, 140, 140], 10).expect("a valid region")
}

struct Scene {
    mesh: RoughMesh,
    rig: ColourRig,
    surfaces: SurfaceMap,
    index: StoneIndex,
    zones: Option<ZonedAbsorption>,
    camera: CameraResponse,
    backlight: BacklightSpectrum,
    options: ForwardOptions,
    views: Vec<ViewTraceInput<'static>>,
}

impl Scene {
    fn new(view_count: usize, zones: Option<ZonedAbsorption>, threads: usize) -> Self {
        let poses: Vec<ViewPose> = POSITIONS[..view_count]
            .iter()
            .map(|&(x, y, z)| ortho_pose(DVec3::new(x, y, z)))
            .collect();
        let panels: Vec<PanelGeom> = poses
            .iter()
            .map(|pose| PanelGeom::facing_camera(pose, 200.0, [400.0, 400.0]))
            .collect();
        let lighting = RigLighting::backlight(panels, (0..view_count).map(|_| None).collect());
        let mut profile = RigProfile::new("test rig", poses, 1.6);
        profile.surround_n = 1.0;
        Self {
            mesh: box_mesh(DVec3::splat(5.0)).expect("a cube"),
            rig: ColourRig::new(profile, lighting),
            surfaces: SurfaceMap::polished(),
            index: StoneIndex::Rig,
            zones,
            camera: CameraResponse::from_srgb(),
            backlight: BacklightSpectrum::from_led(
                pleochroma::color::led::LedKind::closest_to_cct(5000.0),
            ),
            options: ForwardOptions {
                samples: 64,
                max_sample_factor: 1,
                threads,
                ..ForwardOptions::default()
            },
            views: (0..view_count)
                .map(|v| ViewTraceInput::new(v, window_grid()))
                .collect(),
        }
    }

    fn input(&self) -> ForwardInput<'_> {
        ForwardInput {
            mesh: &self.mesh,
            alignment: Rigid::IDENTITY,
            rig: &self.rig,
            surfaces: &self.surfaces,
            index: &self.index,
            zones: self.zones.as_ref(),
            inclusions: &[],
            camera: &self.camera,
            backlight: &self.backlight,
            views: &self.views,
            options: &self.options,
            cache_dir: None,
        }
    }

    fn trace(&self) -> ForwardRecords {
        trace_rig(&self.input(), &AtomicBool::new(false), &mut |_| {}).expect("the trace runs")
    }
}

/// A zone absorption whose bands do not matter (the geometry is what the tracer reads).
fn placeholder(peak: f32) -> ZoneAbsorption {
    ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(vec![AbsorptionBand::new(
        550.0, 40.0, peak,
    )]))
}

/// The base zone plus the half space `x >= 0`.
fn bicolour_geometry() -> ZonedAbsorption {
    let mut zoned = ZonedAbsorption::new(placeholder(0.1));
    zoned.zones.push(Zone {
        shape: ZoneShape::HalfSpace {
            normal: DVec3::X,
            offset: 0.0,
        },
        absorption: placeholder(0.3),
    });
    zoned
}

/// `SplitMix64` with Box-Muller normals: the seeded noise of the synthetic photos.
struct Noise(u64);

impl Noise {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn uniform(&mut self) -> f64 {
        ((self.next() >> 11) as f64 + 0.5) / (1_u64 << 53) as f64
    }

    fn gauss(&mut self) -> f64 {
        let (u, v) = (self.uniform(), self.uniform());
        (-2.0 * u.ln()).sqrt() * (std::f64::consts::TAU * v).cos()
    }
}

/// Photos of `records` for the absorption `alpha(zone, lambda)`, the per-view `gains` and the
/// noise standard deviation `sigma` (also the stated variance).
fn synthesize(
    records: &ForwardRecords,
    alpha: &dyn Fn(usize, f64) -> f64,
    gains: &[f64],
    sigma: f64,
    seed: u64,
) -> Vec<ObservedView> {
    evaluate(records, alpha)
        .iter()
        .enumerate()
        .map(|(slot, prediction)| {
            let mut noise = Noise(seed.wrapping_mul(0x1000_0001).wrapping_add(slot as u64 + 1));
            let n = prediction.rgb.len();
            let mut values = vec![[0.0_f32; 3]; n];
            for p in 0..n {
                if !prediction.valid[p] {
                    continue;
                }
                for c in 0..3 {
                    let clean = gains[slot] * f64::from(prediction.rgb[p][c]);
                    #[expect(
                        clippy::cast_possible_truncation,
                        reason = "synthetic observation is stored as f32 like the real observed values"
                    )]
                    let observed = (clean + sigma * noise.gauss()) as f32;
                    values[p][c] = observed;
                }
            }
            #[expect(
                clippy::cast_possible_truncation,
                reason = "synthetic variance is stored as f32 like the real observed variances"
            )]
            let variance = vec![[(sigma * sigma) as f32; 3]; n];
            ObservedView {
                view: prediction.view,
                width: prediction.grid.width,
                height: prediction.grid.height,
                values,
                variance,
            }
        })
        .collect()
}

fn basis_alpha<'a>(
    model: &'a SmoothBasisModel,
    params: &'a [f64],
) -> impl Fn(usize, f64) -> f64 + 'a {
    move |zone, lambda| model.alpha(zone, lambda, params)
}

/// A configuration that keeps the tests quick. Photos are synthesised from the very records the
/// fit evaluates (`synthesize`), so `mc_variance_scale` must be 0, as
/// `tests/zoning_validation/recovery.rs` states: with the shipped 1.0 the records' Monte-Carlo
/// variance swamps the 0.002 photo sigma and the priors alone pick the spectrum.
fn quick_config() -> FitConfig {
    FitConfig {
        seeds: 4,
        stage1_iterations: 10,
        finalists: 1,
        threads: 2,
        mc_variance_scale: 0.0,
        ..FitConfig::default()
    }
}

fn run(records: &ForwardRecords, photos: &[ObservedView], config: &FitConfig) -> super::ColourFit {
    fit_records(
        records,
        photos,
        config,
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .expect("the fit runs")
}

/// Log-linear amplitudes about `a0` per mm at 540 nm, with the log-slope `slope` per 40 nm, on
/// the bands of the fit basis.
fn log_linear(a0: f64, slope: f64) -> Vec<f64> {
    FIT_BASIS_NM
        .iter()
        .map(|&(centre, _)| a0.ln() + slope * (f64::from(centre) - 540.0) / 40.0)
        .collect()
}

const BANDS: usize = SmoothBasisModel::BANDS;

/// The small fixture of most tests: the records of a cube seen from two views, a one-zone smooth
/// model, its truth (about 0.05 per mm at 540 nm with the log-slope given to
/// [`small_fixture`]) and the photos made from it (gains 1, noise 0.002, seed 5).
struct Small {
    records: ForwardRecords,
    model: SmoothBasisModel,
    truth: Vec<f64>,
    photos: Vec<ObservedView>,
}

/// The [`Small`] fixture for the truth `log_linear(0.05, slope)`.
fn small_fixture(slope: f64) -> Small {
    let records = Scene::new(2, None, 1).trace();
    let model = SmoothBasisModel::new(1);
    let truth = log_linear(0.05, slope);
    let photos = synthesize(&records, &basis_alpha(&model, &truth), &[1.0; 2], 0.002, 5);
    Small {
        records,
        model,
        truth,
        photos,
    }
}

// ---------------------------------------------------------------------------------------------
// Recovery
// ---------------------------------------------------------------------------------------------

/// The common body of the two single-zone recovery tests.
///
/// A three-channel camera under one LED identifies the colour of a stone, not a fourteen-band
/// spectrum: the magnitude prior settles the camera's null space, so the fitted spectrum can
/// differ from the truth while reproducing the photos as well. The spectrum is therefore not
/// compared with the truth. What is asserted is what the data support: the optimiser reaches at
/// least the truth's objective, the noise model is honest, the predicted face-up colour differs
/// from the truth's by no more than the reported metamer spread, and the cross-validation holds.
/// The spectrum ratios are printed for the record.
fn recovers_as_camera_metamer(a0: f64) {
    let scene = Scene::new(4, None, 2);
    let records = scene.trace();
    let model = SmoothBasisModel::new(1);
    let truth = log_linear(a0, 0.15);
    // The log-gains have zero mean, as the pinned common mode (`fix_common_gain`) requires.
    let log_gains: [f64; 4] = [0.0, -0.05, 0.05, 0.0];
    let gains: Vec<f64> = log_gains.iter().map(|g| g.exp()).collect();
    let photos = synthesize(&records, &basis_alpha(&model, &truth), &gains, 0.002, 1);
    let config = quick_config();
    let fit = run(&records, &photos, &config);
    let chosen = fit.chosen_fit();
    assert_eq!(chosen.kind, ModelKind::SmoothBasis);
    assert!(
        chosen.converged,
        "stopped after {} iterations",
        chosen.iterations
    );
    let at_truth = super::objective_at(
        &records,
        &photos,
        &config,
        &basis_alpha(&model, &truth),
        &log_gains,
    )
    .expect("the objective at the truth");
    assert!(
        chosen.cost <= at_truth.total * (1.0 + 1e-9),
        "the fit's objective {} is above the truth's {}",
        chosen.cost,
        at_truth.total
    );
    let per = chosen.chi2 / chosen.n_data as f64;
    assert!((0.9..=1.25).contains(&per), "chi2/n {per}");
    let ratios: Vec<String> = (450..=650)
        .step_by(25)
        .map(|lambda| {
            let lambda = f64::from(lambda);
            let ratio = model.alpha(0, lambda, &chosen.params) / model.alpha(0, lambda, &truth);
            format!("{lambda:.0} nm {ratio:.3}")
        })
        .collect();
    eprintln!(
        "a0 {a0} per mm: fitted / true absorption {}",
        ratios.join(", ")
    );
    let path = face_up_path_mm(7.0);
    let truth_lab = zone_lab(&model, 0, &truth, path, Illuminant::D65);
    let p = fit
        .prediction(0, 7.0, Illuminant::D65)
        .expect("a prediction");
    let distance = delta_e_2000(truth_lab, p.lab);
    assert!(
        distance <= p.metamer_spread + 0.25,
        "truth {distance} CIEDE2000 from the fit, spread {}",
        p.metamer_spread
    );
    let lovo = fit
        .lovo
        .as_ref()
        .expect("four views allow a cross-validation");
    assert!(
        lovo.median_delta_e <= 2.0,
        "leave-one-view-out median {} (max {})",
        lovo.median_delta_e,
        lovo.max_delta_e
    );
    assert_eq!(lovo.entries.len(), 4);
}

#[test]
#[ignore = "over 60 s in the workspace run (2026-11-08); run on request: scripts/run_tests_on_request.sh"]
fn recovers_a_saturated_stone_as_its_camera_metamer() {
    recovers_as_camera_metamer(0.12);
}

#[test]
#[ignore = "over 60 s in the workspace run (2026-11-08); run on request: scripts/run_tests_on_request.sh"]
fn recovers_a_pale_stone_as_its_camera_metamer() {
    recovers_as_camera_metamer(0.012);
}

#[test]
#[ignore = "over 60 s in the workspace run (2026-11-08); run on request: scripts/run_tests_on_request.sh"]
fn recovers_a_tourmaline_manganese_iron_recipe_by_colour() {
    let scene = Scene::new(4, None, 2);
    let records = scene.trace();
    let truth_model =
        ChromophoreModel::new("tourmaline", &[], 1).expect("tourmaline is in the catalog");
    let ids = truth_model.elements().to_vec();
    let index_of = |id: &str| {
        ids.iter()
            .position(|e| e == id)
            .expect("a selectable element")
    };
    // Absent elements sit at the floor; Mn and Fe (weight percent of the oxide) give peaks of a
    // few tenths per mm.
    let mut truth: Vec<f64> = (0..ids.len())
        .map(|i| truth_model.log_amount(i, 0.0))
        .collect();
    truth[index_of("Mn")] = truth_model.log_amount(index_of("Mn"), 0.05);
    truth[index_of("Fe")] = truth_model.log_amount(index_of("Fe"), 1.5);
    let alpha = |zone: usize, lambda: f64| truth_model.alpha(zone, lambda, &truth);
    let photos = synthesize(&records, &alpha, &[1.0, 1.0, 1.0, 1.0], 0.002, 2);

    let config = FitConfig {
        host_id: Some("tourmaline".to_owned()),
        preferred_model: Some(ModelKind::Chromophore),
        seeds: 8,
        finalists: 2,
        lovo: false,
        ..quick_config()
    };
    let fit = run(&records, &photos, &config);
    assert_eq!(fit.chosen_fit().kind, ModelKind::Chromophore);
    let path = face_up_path_mm(7.0);
    let truth_lab = zone_lab(&truth_model, 0, &truth, path, Illuminant::D65);
    let fitted = fit
        .prediction(0, 7.0, Illuminant::D65)
        .expect("a prediction for the base zone at 7 mm");
    let de = delta_e_2000(truth_lab, fitted.lab);
    assert!(de <= 3.0, "face-up colour error {de}");
    assert!(fitted.delta_e_radius.is_finite());
}

#[test]
#[ignore = "slow colour-fit test (over 60 s); run with --ignored"]
fn recovers_a_two_zone_bicolour_with_the_geometry_fixed() {
    let scene = Scene::new(4, Some(bicolour_geometry()), 2);
    let records = scene.trace();
    assert_eq!(records.n_zones, 2);
    let model = SmoothBasisModel::new(2);
    let mut truth = log_linear(0.03, 0.2);
    truth.extend(log_linear(0.12, -0.2));
    let photos = synthesize(&records, &basis_alpha(&model, &truth), &[1.0; 4], 0.002, 3);
    let config = FitConfig {
        lovo: false,
        ..quick_config()
    };
    let fit = run(&records, &photos, &config);
    let chosen = fit.chosen_fit();
    let at_truth = super::objective_at(
        &records,
        &photos,
        &config,
        &basis_alpha(&model, &truth),
        &[0.0; 4],
    )
    .expect("the objective at the truth");
    assert!(
        chosen.cost <= at_truth.total * (1.0 + 1e-9),
        "the fit's objective {} is above the truth's {}",
        chosen.cost,
        at_truth.total
    );
    // The rig does not identify the colour of each zone: the spread reports that metamer limit
    // (see `recovers_as_camera_metamer`), so the colour error is not asserted. What the
    // search must do is reach the farthest feasible point of its constraint set towards the
    // truth for every zone, as `the_spread_reaches_the_farthest_feasible_point_towards_a_known_
    // metamer` states for one zone. The colour errors are printed for the record.
    let mut truth_x = truth.clone();
    truth_x.extend_from_slice(&[0.0; 4]);
    let reached = farthest_feasible_towards(&records, &photos, &config, &model, chosen, &truth_x);
    let path = face_up_path_mm(7.0);
    for zone in 0..2 {
        let truth_lab = zone_lab(&model, zone, &truth, path, Illuminant::D65);
        let fitted = fit
            .prediction(zone, 7.0, Illuminant::D65)
            .expect("a prediction per zone");
        let de = delta_e_2000(truth_lab, fitted.lab);
        eprintln!(
            "zone {zone}: colour error {de:.2}, spread {:.2}",
            fitted.metamer_spread
        );
        for (name, t, labs) in &reached {
            let feasible = delta_e_2000(fitted.lab, labs[zone]);
            assert!(
                fitted.metamer_spread >= 0.8 * feasible,
                "zone {zone}: the point {t} of the way from {name} to the truth is feasible and \
                 {feasible} CIEDE2000 from the fit, but the verified spread is {}",
                fitted.metamer_spread
            );
        }
    }
    assert_eq!(chosen.zone_absorptions().len(), 2);
}

/// The posterior covariance is the one WITH the priors (`predict`): in the directions the camera
/// does not see it is the priors' width about the priors' choice, and it covers a truth there
/// only if the priors are neutral about that truth. The truth is therefore the fit of one noise
/// realisation of the stone, a spectrum the priors do not bias; the twenty fits of fresh
/// realisations must then cover it at about one sigma. That tests the covariance, not the
/// priors' choice.
#[test]
#[ignore = "slow colour-fit test (over 60 s); run with --ignored"]
fn the_covariance_covers_the_truth_at_about_one_sigma() {
    let scene = Scene::new(4, None, 2);
    let records = scene.trace();
    let model = SmoothBasisModel::new(1);
    let config = FitConfig {
        seeds: 3,
        stage1_iterations: 8,
        finalists: 1,
        lovo: false,
        threads: 2,
        // Photos from the records themselves, as in `quick_config`: no Monte-Carlo error.
        mc_variance_scale: 0.0,
        ..FitConfig::default()
    };
    let truth = {
        let stone = log_linear(0.06, 0.1);
        let photos = synthesize(&records, &basis_alpha(&model, &stone), &[1.0; 4], 0.01, 100);
        run(&records, &photos, &config).chosen_fit().params.clone()
    };
    let path = face_up_path_mm(7.0);
    let truth_lab = zone_lab(&model, 0, &truth, path, Illuminant::D65);
    let (mut hits, mut total) = (0_usize, 0_usize);
    for seed in 1..=20_u64 {
        let photos = synthesize(
            &records,
            &basis_alpha(&model, &truth),
            &[1.0; 4],
            0.01,
            100 + seed,
        );
        let fit = run(&records, &photos, &config);
        let p = fit
            .prediction(0, 7.0, Illuminant::D65)
            .expect("a prediction");
        for c in 0..3 {
            total += 1;
            if (p.lab[c] - truth_lab[c]).abs() <= p.lab_sigma[c] {
                hits += 1;
            }
        }
    }
    let coverage = hits as f64 / total as f64;
    assert!(
        // About 0.68 for a covariance of the right size; an upper bound as well, so that a
        // covariance that is far too wide (coverage near 1) fails.
        (0.55..=0.92).contains(&coverage),
        "1 sigma coverage {coverage} ({hits} of {total})"
    );
}

/// The farthest points of the data-only constraint set `C(x) <= C(x_data) + 1` (the set of
/// `extremes`, with `x_data` the optimum without the model priors, computed as the constrained
/// search computes it) on the straight segments from the fit and from the data optimum towards
/// `truth_x` (the model parameters followed by the log-gains), found by bisection: `(start,
/// fraction of the way, the face-up D65 Lab at 7 mm of every zone there)`. A start outside the
/// set is skipped.
fn farthest_feasible_towards(
    records: &ForwardRecords,
    photos: &[ObservedView],
    config: &FitConfig,
    model: &SmoothBasisModel,
    chosen: &super::ModelFit,
    truth_x: &[f64],
) -> Vec<(&'static str, f64, Vec<[f64; 3]>)> {
    use super::{
        lm::{LmSettings, run_lm},
        models::{FitModel, PriorContext},
        problem::Problem,
    };
    let np = chosen.params.len();
    let active = vec![true; chosen.log_gains.len()];
    let problem = Problem::new(records, photos, config).expect("the problem builds");
    let search = model.search_space().unwrap_or_else(|| model.duplicate());
    let mut fit_x = chosen.params.clone();
    fit_x.extend_from_slice(&chosen.log_gains);
    let mut start = model.to_search_space(&chosen.params);
    start.extend_from_slice(&chosen.log_gains);
    let ones = vec![1.0; np];
    let ctx = PriorContext {
        config,
        l1_weights: &ones,
        pin_common_gain: false,
        model_priors: false,
    };
    let optimum = run_lm(
        &problem,
        &*search,
        &start,
        &active,
        &ctx,
        &LmSettings::new(config.max_iterations, config.rel_cost_tol),
        &AtomicBool::new(false),
    )
    .expect("the data-only optimum");
    let limit = optimum.normal.chi2 + 2.0 * optimum.normal.prior.gain + 1.0;
    let mut optimum_x = model.from_search_space(&optimum.x[..np]);
    optimum_x.extend_from_slice(&optimum.x[np..]);
    let constraint = |x: &[f64]| problem.constraint_value(model, x).expect("the constraint");
    let path = face_up_path_mm(7.0);
    let mut reached = Vec::new();
    for (name, from) in [("the fit", &fit_x), ("the data optimum", &optimum_x)] {
        if constraint(from) > limit {
            continue;
        }
        let at = |t: f64| -> Vec<f64> {
            from.iter()
                .zip(truth_x)
                .map(|(a, b)| a + t * (b - a))
                .collect()
        };
        let t = if constraint(&at(1.0)) <= limit {
            1.0
        } else {
            let (mut low, mut high) = (0.0_f64, 1.0_f64);
            for _ in 0..30 {
                let middle = f64::midpoint(low, high);
                if constraint(&at(middle)) <= limit {
                    low = middle;
                } else {
                    high = middle;
                }
            }
            low
        };
        let point = at(t);
        let labs = (0..model.zone_count())
            .map(|zone| zone_lab(model, zone, &point[..np], path, Illuminant::D65))
            .collect();
        reached.push((name, t, labs));
    }
    reached
}

#[test]
#[ignore = "over 60 s in the workspace run (2026-11-08); run on request: scripts/run_tests_on_request.sh"]
fn the_spread_reaches_the_farthest_feasible_point_towards_a_known_metamer() {
    // The verified spread must contain every point of the constraint set it is supposed to
    // cover: take the segments from the fit and from the data optimum towards the
    // truth, bisect for the farthest point with `C <= C(x_data) + 1` (the set of `extremes`),
    // and require the reported spread to reach 80 % of the colour distance to it. Two views
    // leave a real null space, so the distance is not zero.
    let scene = Scene::new(2, None, 2);
    let records = scene.trace();
    let model = SmoothBasisModel::new(1);
    let truth = log_linear(0.15, 0.2);
    let photos = synthesize(&records, &basis_alpha(&model, &truth), &[1.0; 2], 0.002, 16);
    let config = FitConfig {
        lovo: false,
        ..quick_config()
    };
    let fit = run(&records, &photos, &config);
    let mut truth_x = truth;
    truth_x.extend_from_slice(&[0.0; 2]);
    let p = fit
        .prediction(0, 7.0, Illuminant::D65)
        .expect("a prediction");
    let reached = farthest_feasible_towards(
        &records,
        &photos,
        &config,
        &model,
        fit.chosen_fit(),
        &truth_x,
    );
    for (name, t, labs) in reached {
        let distance = delta_e_2000(p.lab, labs[0]);
        assert!(
            p.metamer_spread >= 0.8 * distance,
            "the point {t} of the way from {name} to the truth is feasible and {distance} \
             CIEDE2000 from the fit, but the verified spread is {}",
            p.metamer_spread
        );
    }
}

mod gains;
mod more;
mod numerics;
mod passes;
mod pipeline;
mod priors;
mod timing_cm13p;
mod timing_fit;
mod warm;
