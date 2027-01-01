//! The generator's own checks and the quick one-zone recovery checks.

use super::*;

// ---------------------------------------------------------------------------------------------
// The generator's own checks
// ---------------------------------------------------------------------------------------------

/// The JPEG generator must hand back a flat field within the 8-bit quantisation (one
/// and a half codes, propagated through the sRGB curve), or the common gain of the JPEG tier is a
/// generator defect and not a property of the photometry.
#[cfg(feature = "photo-decode")]
#[test]
fn a_flat_field_survives_the_jpeg_round_trip_within_quantisation() {
    let (w, h) = (16, 16);
    for level in [0.05_f32, 0.2, 0.35, 0.5, 0.7] {
        let back = jpeg_round_trip(w, h, &vec![[level; 3]; w * h], 90);
        let encoded = pleochroma_cut_core::rough_plan::photometry::linear_to_srgb(level);
        let tolerance = 2.4 * (1.5 / 255.0) / (f64::from(encoded) + 0.055);
        let worst = back
            .pixels
            .iter()
            .flat_map(|p| p.iter())
            .map(|v| (f64::from(*v) - f64::from(level)).abs() / f64::from(level))
            .fold(0.0_f64, f64::max);
        assert!(
            worst <= tolerance,
            "flat {level}: worst relative error {worst:.4} exceeds {tolerance:.4}"
        );
    }
}

/// The metamer allowance saturates at TWICE the figure, the
/// expected amounts written as literals, and a spread that is not a number allows nothing. Fails
/// for a cap factor other than 2 (3 grants 4.01 where 4 is expected) and without a cap.
#[test]
fn the_metamer_allowance_is_capped_at_a_multiple_of_the_figure() {
    let judgement = Judgement {
        k: 10.0,
        n: 1000.0,
        threshold: 10.0,
        truth_excess: 16.0,
        systematic: 0.0,
        allowance: 0.0,
        absorbed: 0.0,
        per_truth: 1.0,
        floor: 1.2,
        photo_noise: 0.01,
    };
    // The metamer limit of these figures is 1.25 x spread x sqrt(16) = 5 x spread.
    let close = |actual: f64, expected: f64| {
        assert!(
            (actual - expected).abs() < 1e-12,
            "{actual} is not {expected}"
        );
    };
    // Below twice the figure of 2 the allowance is the metamer limit itself.
    close(judgement.metamer_allowance(0.1, 2.0), 0.5);
    close(judgement.metamer_allowance(0.798, 2.0), 3.99);
    // Saturated at twice the figure: just past 4, and far past it.
    close(judgement.metamer_allowance(0.802, 2.0), 4.0);
    close(judgement.metamer_allowance(100.0, 2.0), 4.0);
    // Another figure, another cap.
    close(judgement.metamer_allowance(100.0, 3.0), 6.0);
    close(judgement.metamer_allowance(f64::NAN, 2.0), 0.0);
    close(judgement.metamer_allowance(f64::INFINITY, 2.0), 0.0);
}

/// A pixel the JPEG pipeline rejects carries value 0
/// and an infinite variance, so the fit excludes it; the generator never feeds the noise-free
/// truth in its place with a small finite variance.
///
/// The prediction is a gray 8 x 8 working grid at transmittance 0.5 with a 2 x 2 block of 3.0
/// (times the white level 0.7, far above the saturation level): its pixels are clipped in the
/// photo, so the pipeline rejects them, and only they. On the old generator (the truth in place
/// of a rejected pixel, with a finite variance) the block pixels would carry a finite variance.
#[cfg(feature = "photo-decode")]
#[test]
fn a_pixel_the_jpeg_pipeline_rejects_is_marked_unused_not_filled_with_the_truth() {
    use pleochroma_cut_core::rough_plan::{
        colour_fit::forward::ViewPrediction, photometry::WorkingGrid,
    };
    const SIDE: usize = 8;
    let saturated = |x: usize, y: usize| (3..5).contains(&x) && (3..5).contains(&y);
    let mut rgb = Vec::new();
    for y in 0..SIDE {
        for x in 0..SIDE {
            rgb.push([if saturated(x, y) { 3.0_f32 } else { 0.5 }; 3]);
        }
    }
    let prediction = ViewPrediction {
        view: 0,
        grid: WorkingGrid {
            width: SIDE,
            height: SIDE,
            origin: [0.0, 0.0],
            scale: 8.0,
        },
        rgb,
        valid: vec![true; SIDE * SIDE],
    };
    let views = photos_jpeg_of(&[prediction], &NoiseSpec::RAW, 11, 90);
    assert_eq!(views.len(), 1, "the generator made the photo");
    let view = &views[0];
    let (mut used, mut rejected) = (0_usize, 0_usize);
    for (index, (value, variance)) in view.values.iter().zip(&view.variance).enumerate() {
        let (x, y) = (index % SIDE, index / SIDE);
        for c in 0..3 {
            if variance[c].is_finite() {
                assert!(variance[c] >= 1e-9, "a used pixel states a variance");
                assert!(
                    !saturated(x, y),
                    "the clipped pixel ({x}, {y}) channel {c} was used"
                );
                used += 1;
            } else {
                assert!(
                    saturated(x, y),
                    "the pixel ({x}, {y}) channel {c} was rejected without being clipped"
                );
                assert_eq!(value[c], 0.0, "a rejected pixel carries no value");
                assert_eq!(variance[c], f32::INFINITY);
                rejected += 1;
            }
        }
    }
    assert_eq!(rejected, 4 * 3, "the four clipped pixels, three channels");
    assert_eq!(used, (SIDE * SIDE - 4) * 3, "every other pixel is used");
}

/// The truths of the matrix are physical: a perfect fit of the model class stays well
/// inside the criterion. A case whose projection onto the fit basis is already near the limit
/// would test the model class and not the solver, so the generator is checked here, once, and the
/// figures are printed.
#[test]
fn the_physical_truths_are_representable_on_the_fit_basis() {
    for case in ColourCase::ALL {
        let truth = crate::synth::Truth::new(case, 0.3);
        let errors = projection_errors(&truth);
        let worst = errors.iter().map(|e| e.delta_e).fold(0.0, f64::max);
        eprintln!(
            "{}: projection dE2000 onto the {} fit bands, worst {worst:.3}",
            case.label(),
            FIT_BASIS_NM.len()
        );
        assert!(
            worst <= 0.5 * Tier::Raw.face_up_limit(),
            "{}: the truth projects onto the fit basis with dE2000 {worst:.3}, more than half the RAW criterion: the case tests the model class, not the solver",
            case.label()
        );
    }
}

/// The priors cost the matrix truths almost nothing: the smoothness and magnitude priors at the
/// least-squares projection of each truth, summed over the zones, stay within twice the band
/// count per zone. The unit test `the_priors_cost_the_validation_truths_almost_nothing` covers
/// the narrow pair.
#[test]
fn the_priors_cost_the_matrix_truths_almost_nothing() {
    for case in ColourCase::ALL
        .into_iter()
        .chain([ColourCase::NarrowLineBicolour])
    {
        let setup = Setup::new(&SetupSpec {
            rough: RoughKind::Cube,
            colour: case,
            grid_px: Tier::Raw.grid_px(),
            samples: 64,
            ..SetupSpec::default()
        });
        let records = setup.trace();
        let photos = photos_forward(&records, &setup.truth, &NoiseSpec::RAW, 11);
        let config = FitConfig {
            mc_variance_scale: 0.0,
            ..quick_fit_config(2)
        };
        let at_truth = objective_at(
            &records,
            &photos,
            &config,
            &|zone, lambda| setup.truth.alpha(zone, lambda),
            &truth_log_gains(records.views.len()),
        )
        .unwrap_or_else(|e| panic!("{}: the objective at the truth failed: {e}", case.label()));
        let bound = 2.0 * (FIT_BASIS_NM.len() * setup.truth.zone_count()) as f64;
        eprintln!(
            "{}: prior cost at the truth {:.2} (bound {bound}) [{}]",
            case.label(),
            at_truth.prior_cost,
            terms_line(&at_truth.prior_terms)
        );
        assert!(
            at_truth.prior_cost <= bound,
            "{}: the priors charge the truth {:.2}, more than twice the band count per zone ({bound}): [{}]",
            case.label(),
            at_truth.prior_cost,
            terms_line(&at_truth.prior_terms)
        );
    }
}

/// The face-up errors of the one-zone cubes, per case: `(delta E2000, what it belongs to)` of
/// every prediction.
///
/// The fit is small by construction: four views of 10 x 10 pixels at 64 samples, one fit per case
/// from `fit_records_without_spread` (no metamer search) and no leave-one-view-out refits, which
/// are what make the full recovery runs long.
fn uniform_cube_errors() -> Vec<(&'static str, Vec<(f64, String)>)> {
    [ColourCase::UniformPale, ColourCase::UniformSaturated]
        .into_iter()
        .map(|case| (case.label(), cube_errors(&uniform_cube_setup(case, None))))
        .collect()
}

/// The quick one-zone cube of `case`, with `truth` instead of the case's own when given.
fn uniform_cube_setup(case: ColourCase, truth: Option<crate::synth::Truth>) -> Setup {
    let spec = SetupSpec {
        rough: RoughKind::Cube,
        colour: case,
        grid_px: Tier::Raw.grid_px(),
        samples: 64,
        ..SetupSpec::default()
    };
    truth.map_or_else(
        || Setup::new(&spec),
        |truth| Setup::with_truth(&spec, truth),
    )
}

/// The face-up errors of the fit of `setup`, see [`uniform_cube_errors`].
fn cube_errors(setup: &Setup) -> Vec<(f64, String)> {
    let records = setup.trace();
    {
        let photos = photos_forward(&records, &setup.truth, &NoiseSpec::RAW, 11);
        let config = FitConfig {
            lovo: false,
            mc_variance_scale: 0.0,
            ..quick_fit_config(2)
        };
        let fit = fit_records_without_spread(
            &records,
            &photos,
            &config,
            &AtomicBool::new(false),
            &mut |_| {},
        )
        .unwrap_or_else(|e| panic!("the fit failed: {e}"));
        face_up_errors(&fit, &setup.truth)
            .into_iter()
            .map(|e| {
                let what = format!(
                    "zone {} at {} mm under {}",
                    e.zone,
                    e.size_mm,
                    illuminant_label(e.illuminant)
                );
                (e.delta_e, what)
            })
            .collect()
    }
}

/// The share of its peak below which a backlight counts as dark for the premise of
/// [`a_uniform_cube_recovers_its_face_up_color_within_the_figure`].
const DARK_BACKLIGHT_FRACTION: f64 = 0.1;
/// The optical depth (alpha times the longest face-up path) a band the backlight does not light
/// may reach before the photos could tell it from nothing: 2 percent of the light.
const UNSEEN_BAND_DEPTH: f64 = 0.02;

/// Every prediction of a uniform stone (no zone boundary, nothing for a metamer to hide
/// behind) lies within the RAW tier's figure on its own, not within an allowance. A miss means a
/// one-zone fit leaves a color error above the figure; the lead decides from the printed numbers
/// whether the test or the code is wrong, and a widening of the figure is the owner's.
///
/// The truths are the pale and the saturated uniform stone with their visible
/// green band only (545 nm). The cases of the matrix also carry a 390 nm band, which the quick
/// set cannot see: the rig's LED-B4 backlight has almost no power below 420 nm and the traced
/// range starts at 400 nm, so the fit has nothing to find it with and the magnitude prior
/// pulls it to zero (dE2000 1.97 at 12 mm). That unidentifiable band is the case of
/// [`a_uniform_cube_stays_within_the_metamer_cap`], which keeps the matrix truths; here the
/// figure holds for what the photos can constrain. The premise is asserted from the setup's own
/// backlight table. Whether to add a violet or blue light is the owner's choice.
#[test]
fn a_uniform_cube_recovers_its_face_up_color_within_the_figure() {
    use crate::synth::{Truth, band_zone, face_up_path_mm};
    use pleochroma_cut_core::rough_plan::camera_spectral::{GRID_FIRST_NM, GRID_LEN, GRID_STEP_NM};
    let figure = Tier::Raw.face_up_limit();
    let longest = face_up_path_mm(12.0);
    for (label, case, peak) in [
        ("uniform pale, visible band", ColourCase::UniformPale, 0.02),
        (
            "uniform saturated, visible band",
            ColourCase::UniformSaturated,
            0.2,
        ),
    ] {
        let truth = Truth {
            case: None,
            geometry: None,
            uniform: Some(band_zone(&[(545.0, 2600.0, peak)])),
        };
        let setup = uniform_cube_setup(case, Some(truth));
        for index in 0..GRID_LEN {
            if setup.backlight.spd()[index] >= DARK_BACKLIGHT_FRACTION {
                continue;
            }
            let lambda = GRID_STEP_NM.mul_add(index as f64, GRID_FIRST_NM);
            let depth = setup.truth.alpha(0, lambda) * longest;
            assert!(
                depth < UNSEEN_BAND_DEPTH,
                "{label}: {lambda} nm is dark in the backlight ({:.3} of its peak) but the truth absorbs {depth:.3} there",
                setup.backlight.spd()[index]
            );
        }
        let errors = cube_errors(&setup);
        assert!(!errors.is_empty(), "{label}: the fit made predictions");
        for (delta_e, what) in errors {
            assert!(
                delta_e <= figure,
                "{label}: {what}: face-up dE2000 {delta_e:.3} exceeds the figure {figure}"
            );
        }
    }
}

/// The metamer cap is a separate criterion from the figure: even the most the metamer
/// allowance can grant (twice the RAW figure of 1.5, written here as 3) is never exceeded by a
/// one-zone fit, which has no spread to earn an allowance.
///
/// This test keeps the matrix truths with their 390 nm band, which the quick set
/// cannot identify (the saturated cube reads dE2000 1.97 at 12 mm there), so the figure test above
/// holds only the visible band and this cap guards the unidentifiable one.
#[test]
fn a_uniform_cube_stays_within_the_metamer_cap() {
    let cap = 3.0;
    for (label, errors) in uniform_cube_errors() {
        assert!(!errors.is_empty(), "{label}: the fit made predictions");
        for (delta_e, what) in errors {
            assert!(
                delta_e <= cap,
                "{label}: {what}: face-up dE2000 {delta_e:.3} exceeds the cap {cap} = 2 x the RAW figure 1.5"
            );
        }
    }
}
