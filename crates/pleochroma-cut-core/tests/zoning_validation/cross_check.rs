//! Forward model versus the main CPU tracer in a white furnace.
//!
//! Both see the same cube, the same zoned absorption and the same uniform light, with the
//! mean relative radiance within 1 percent. This catches drift between the two tracers' twins
//! (Fresnel, path lengths per zone, the unit chain from model units to millimetres, the zone
//! kernels).
//!
//! The neutral absorption is wavelength independent (a very wide band) so that the different spectral
//! integration of the two (camera channels against CIE functions) does not enter; the camera and
//! the light spectrum are matched anyway. A separate set keeps the peaked energy band as a
//! check on the spectral integration itself. Only the unit cube is compared: the main tracer works on
//! facet planes, in air, polished, so it cannot express the irregular, frosted, holder and
//! immersion roughs (those are covered by the forward model alone).

use crate::synth::{
    Agreement, ColourCase, Truth, camera_furnace_rgb, furnace_agreement, furnace_agreement_blocks,
    furnace_agreement_rgb, furnace_camera_rgb,
};

/// The limit on the mean relative radiance difference.
const LIMIT: f64 = 0.01;

/// The starting samples of the forward model per pixel and of the main tracer per working pixel.
const START_SAMPLES: (usize, u32) = (256, 400);
/// The forward samples at which the retries stop (each retry has four times the samples of the
/// last one, for both tracers).
const MAX_FORWARD_SAMPLES: usize = 4096;

/// A miss of `LIMIT` within two combined Monte-Carlo standard errors is noise, not bias, and
/// is settled by tracing more paths (up to `MAX_FORWARD_SAMPLES`). A miss beyond two standard
/// errors is a bias and is reported as it is.
///
/// The forward standard error comes from the actual absorbed radiance
/// along the stored paths, with the channels averaged on each path.
/// Both tracers weight wavelengths alike on the furnace grid at 2.5 nm spacing. The quadrature error
/// of a 23 nm sigma band is negligible at that spacing, so a persistent bias is a transport
/// difference, not a quadrature one.
fn needs_more_samples(a: &Agreement) -> bool {
    a.relative_difference() > LIMIT && a.z_score() <= 2.0
}

/// [`furnace_agreement`] with the retries of [`needs_more_samples`].
fn settled_mean(truth: &Truth) -> Agreement {
    let (mut forward, mut main) = START_SAMPLES;
    loop {
        let agreement = furnace_agreement(truth, forward, main);
        if !needs_more_samples(&agreement) || forward >= MAX_FORWARD_SAMPLES {
            return agreement;
        }
        forward *= 4;
        main *= 4;
    }
}

/// Keep a decisive failure even when a different channel or quadrant is noisy.
fn retry_group<'a>(agreements: impl IntoIterator<Item = &'a Agreement>) -> bool {
    let mut retry = false;
    for agreement in agreements {
        if agreement.relative_difference() <= LIMIT {
            continue;
        }
        if !needs_more_samples(agreement) {
            return false;
        }
        retry = true;
    }
    retry
}

#[test]
fn a_noisy_member_cannot_hide_a_decisive_failure_in_the_same_round() {
    let noisy = Agreement {
        forward: 0.96,
        main: 1.0,
        forward_se: 0.04,
        main_se: 0.0,
        raw: None,
    };
    let decisive = Agreement {
        forward_se: 0.01,
        ..noisy
    };
    let passing = Agreement {
        forward: 1.0,
        ..noisy
    };
    assert!(retry_group([&passing, &noisy]));
    assert!(!retry_group([&passing]));
    assert!(!retry_group([&noisy, &decisive]));
    assert!(!retry_group([&decisive, &noisy]));
}

/// Compare the three camera channels in the same round.
fn settled_channels(truth: &Truth) -> [Agreement; 3] {
    let (mut forward, mut main) = START_SAMPLES;
    loop {
        let channels = furnace_agreement_rgb(truth, forward, main);
        if !retry_group(&channels) || forward >= MAX_FORWARD_SAMPLES {
            return channels;
        }
        forward *= 4;
        main *= 4;
    }
}

/// [`furnace_agreement_blocks`] with the retries of [`needs_more_samples`] for any block.
fn settled_blocks(truth: &Truth) -> Vec<(usize, usize, Agreement)> {
    let (mut forward, mut main) = START_SAMPLES;
    loop {
        let blocks = furnace_agreement_blocks(truth, forward, main);
        if !retry_group(blocks.iter().map(|(_, _, a)| a)) || forward >= MAX_FORWARD_SAMPLES {
            return blocks;
        }
        forward *= 4;
        main *= 4;
    }
}

/// Every block of `truth` within `LIMIT` of the main tracer, every block printed. A miss beyond
/// two standard errors at the largest sample count is a bias between the tracers.
fn check_blocks(label: &str, blocks: &[(usize, usize, Agreement)]) {
    assert!(
        !blocks.is_empty(),
        "{label}: the forward model kept no pixel"
    );
    assert_eq!(
        blocks.len(),
        12,
        "{label}: every quadrant of all three views"
    );
    for (view, quadrant, agreement) in blocks {
        eprintln!(
            "{label} view {view} quadrant {quadrant}: forward {:.5} main {:.5} relative {:.4} z {:.2}",
            agreement.forward,
            agreement.main,
            agreement.relative_difference(),
            agreement.z_score()
        );
        assert!(
            agreement.relative_difference() <= LIMIT,
            "{label} view {view} quadrant {quadrant}: forward {:.5} against main tracer {:.5} (relative difference {:.4} > {LIMIT}, {:.1} combined standard errors: {}), raw [forward, main, forward SE, main SE] {:?}",
            agreement.forward,
            agreement.main,
            agreement.relative_difference(),
            agreement.z_score(),
            if agreement.z_score() <= 2.0 {
                "compatible with noise even at the largest sample count"
            } else {
                "a BIAS between the tracers"
            },
            agreement.raw,
        );
    }
}

/// The bicolor cube agrees with the main tracer quadrant by quadrant, not only in the
/// mean over all pixels. The premise, from the main tracer alone: in at least one view the
/// largest and the smallest quadrant mean differ by more than 5 percent of the view mean, so the
/// scene has structure a wrong-sided zone or a swapped pixel axis would move.
#[test]
fn the_bicolour_cube_agrees_quadrant_by_quadrant_with_the_main_tracer() {
    check_bicolor(&Truth::neutral(0.05, Some(0.25), 0.3));
}

#[test]
fn the_energy_band_bicolor_cube_agrees_quadrant_by_quadrant() {
    check_bicolor(&Truth::energy_band(0.05, Some(0.25), 0.3));
}

fn check_bicolor(truth: &Truth) {
    let blocks = settled_blocks(truth);
    let views = blocks
        .iter()
        .map(|(view, _, _)| *view)
        .max()
        .map_or(0, |v| v + 1);
    let mut structured = false;
    for view in 0..views {
        let means: Vec<f64> = blocks
            .iter()
            .filter(|(v, _, _)| *v == view)
            .map(|(_, _, a)| {
                a.raw
                    .expect("bicolor quadrants retain their raw measurements")[1]
            })
            .collect();
        if means.is_empty() {
            continue;
        }
        let high = means.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let low = means.iter().copied().fold(f64::INFINITY, f64::min);
        let mean = means.iter().sum::<f64>() / means.len() as f64;
        structured |= (high - low) > 0.05 * mean;
    }
    assert!(
        structured,
        "no view of the bicolor cube shows a quadrant difference of 5 percent: the check would not see a wrong-sided zone"
    );
    check_blocks("bicolor", &blocks);
}

/// A uniform cube agrees with the main tracer quadrant by quadrant (the quadrants of a
/// uniform stone differ only by the geometry of the cube in view).
#[test]
fn the_uniform_cube_agrees_quadrant_by_quadrant() {
    check_blocks("uniform", &settled_blocks(&Truth::neutral(0.15, None, 0.0)));
}

#[test]
fn the_energy_band_uniform_cube_agrees_quadrant_by_quadrant() {
    let truth = Truth::energy_band(0.15, None, 0.0);
    check_blocks("uniform energy band", &settled_blocks(&truth));
}

#[test]
fn the_neutral_spectra_are_flat_to_one_part_in_a_thousand_across_the_furnace() {
    let uniform = Truth::neutral(0.15, None, 0.0);
    let bicolor = Truth::neutral(0.05, Some(0.25), 0.3);
    for nm in 380..=780 {
        for (truth, zone, expected) in [
            (&uniform, 0, 0.15),
            (&bicolor, 0, 0.05),
            (&bicolor, 1, 0.25),
        ] {
            let measured = truth.alpha(zone, f64::from(nm));
            assert!(
                (measured / expected - 1.0).abs() <= 0.001,
                "{nm} nm: {measured} vs {expected}"
            );
        }
    }
}

fn check(label: &str, truth: &Truth) {
    let agreement = settled_mean(truth);
    assert!(
        agreement.relative_difference() <= LIMIT,
        "{label}: forward {:.5} against main tracer {:.5} (relative difference {:.4} > {LIMIT}, {:.1} combined standard errors: {})",
        agreement.forward,
        agreement.main,
        agreement.relative_difference(),
        agreement.z_score(),
        if agreement.z_score() <= 2.0 {
            "compatible with noise even at the largest sample count"
        } else {
            "a BIAS between the tracers"
        }
    );
}

#[test]
fn forward_model_and_main_tracer_agree_in_the_white_furnace() {
    // A clear stone: only the Fresnel and the total reflections.
    check("clear", &Truth::neutral(0.0, None, 0.0));
    // A uniformly absorbing stone: the path length inside the stone.
    check("uniform", &Truth::neutral(0.15, None, 0.0));
    // A neutral bicolor: the per-zone path lengths and the unit chain.
    check("bicolor", &Truth::neutral(0.05, Some(0.25), 0.3));
    check("uniform energy band", &Truth::energy_band(0.15, None, 0.0));
    check(
        "bicolor energy band",
        &Truth::energy_band(0.05, Some(0.25), 0.3),
    );
}

/// A clear stone cannot show a color-dependent calibration offset, a colored one can, so the
/// agreement is checked per camera channel for the two uniform colors.
#[test]
fn coloured_stones_agree_per_camera_channel_in_the_white_furnace() {
    for case in [ColourCase::UniformPale, ColourCase::UniformSaturated] {
        let truth = Truth::new(case, 0.3);
        let channels = settled_channels(&truth);
        for (name, agreement) in ["red", "green", "blue"].iter().zip(&channels) {
            assert!(
                agreement.relative_difference() <= LIMIT,
                "{} {name}: forward {:.5} against main tracer {:.5} (relative difference {:.4} > {LIMIT}, {:.1} combined standard errors: {})",
                case.label(),
                agreement.forward,
                agreement.main,
                agreement.relative_difference(),
                agreement.z_score(),
                if agreement.z_score() <= 2.0 {
                    "compatible with noise even at the largest sample count"
                } else {
                    "a BIAS between the tracers"
                }
            );
        }
    }
}

/// The two references of the empty furnace, the camera-response one the photos are normalised
/// with and the 1 nm CMF reconstruction, must be the same quantity.
#[test]
fn the_two_furnace_references_are_the_same_quantity() {
    let setup = crate::synth::Setup::new(&crate::synth::SetupSpec::default());
    let by_camera = camera_furnace_rgb(&setup.camera);
    let by_cmf = furnace_camera_rgb();
    for c in 0..3 {
        let relative = (by_camera[c] - by_cmf[c]).abs() / by_cmf[c].abs();
        assert!(
            relative < 5e-3,
            "channel {c}: camera {:.6} against CMF {:.6} (relative {relative:.5})",
            by_camera[c],
            by_cmf[c]
        );
    }
}
