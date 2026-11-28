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

/// The metamer cap, without any spread allowance, for the one-zone cube.
///
/// It is small by construction: four views of 10 x 10 pixels at 64 samples, one fit per case
/// from `fit_records_without_spread` (no metamer search) and no leave-one-view-out refits, which
/// are what make the full recovery runs long. A uniform stone has no zone boundary to confuse,
/// but this cheap fit has no spread to earn the allowance of the full runs, so every prediction
/// is judged against the most that allowance can grant: [`METAMER_CAP_FACTOR`] times the
/// tier's figure. A miss means a one-zone fit leaves a color error that even the capped
/// metamer allowance does not excuse.
#[test]
fn a_uniform_cube_recovers_its_face_up_colour_within_the_metamer_cap() {
    for case in [ColourCase::UniformPale, ColourCase::UniformSaturated] {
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
        .unwrap_or_else(|e| panic!("{}: the fit failed: {e}", case.label()));
        let cap = METAMER_CAP_FACTOR * Tier::Raw.face_up_limit();
        for e in face_up_errors(&fit, &setup.truth) {
            assert!(
                e.delta_e <= cap,
                "{}: zone {} at {} mm under {}: face-up dE2000 {:.3} exceeds the cap {cap} = {METAMER_CAP_FACTOR} x figure {}",
                case.label(),
                e.zone,
                e.size_mm,
                illuminant_label(e.illuminant),
                e.delta_e,
                Tier::Raw.face_up_limit()
            );
        }
    }
}
