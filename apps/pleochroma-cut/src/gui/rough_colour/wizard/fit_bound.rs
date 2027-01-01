//! How far a fitted zone color may be from the color the photos were made of, and what it is
//! measured with.

use super::work::Calibration;
use pleochroma::{
    cast::f64_to_f32,
    optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        zoning::ZoneAbsorption,
    },
};

/// The path through the stone the zone colors are read at, mm.
pub const REFERENCE_PATH_MM: f64 = 10.0;

/// How far a fitted zone color may differ from the color of the photos in any camera channel
/// (transmittance through [`REFERENCE_PATH_MM`]).
///
/// For the two absorbers of this module it accepts
/// a fit whose absorption is a tenth off and refuses one that is a fifth off.
pub const COLOR_TOLERANCE: f32 = 0.05;

/// The absorption of the first kind of zone: green, so the stone looks violet.
pub const GREEN_ABSORBER: Tint = Tint {
    center_nm: 540.0,
    width_nm: 90.0,
    peak_per_mm: 0.06,
};

/// The absorption of the second kind of zone: blue, so that zone looks yellow.
pub const BLUE_ABSORBER: Tint = Tint {
    center_nm: 450.0,
    width_nm: 80.0,
    peak_per_mm: 0.10,
};

/// One band of absorption for a zone: what the synthetic photos of the zone are made of.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tint {
    /// The center of the band, nm.
    pub center_nm: f32,
    /// The width of the band, nm.
    pub width_nm: f32,
    /// The peak absorption, per mm.
    pub peak_per_mm: f32,
}

impl Tint {
    /// The zone absorption of this band.
    #[must_use]
    pub fn absorption(self) -> ZoneAbsorption {
        ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(vec![AbsorptionBand::new(
            self.center_nm,
            self.width_nm,
            self.peak_per_mm,
        )]))
    }
}

/// The color of a zone as the camera sees it.
///
/// The camera RGB of the backlight after [`REFERENCE_PATH_MM`] of the zone's absorption, relative
/// to the empty backlight. This is the quantity the photos constrain (three channels), so a fit is
/// judged on it and not on the absorption at single wavelengths, which three channels cannot pin
/// down.
#[must_use]
pub fn zone_rgb(absorption: &ZoneAbsorption, calibration: &Calibration) -> [f32; 3] {
    let lit = |lambda: f64| calibration.backlight.spectral_power(lambda);
    let reference = calibration.camera.camera_rgb(&lit);
    let through = calibration.camera.camera_rgb(&|lambda| {
        lit(lambda) * (-absorption.alpha(lambda, None) * REFERENCE_PATH_MM).exp()
    });
    std::array::from_fn(|channel| f64_to_f32(through[channel] / reference[channel]))
}

/// Whether the zone colors a wizard fit found are the colors the synthetic photos were made of.
///
/// The same number of zones, and each known color has a fitted color within `tolerance` in every
/// channel (zones are paired by luminance, so their order does not matter). `tolerance` is the
/// caller's bound; [`COLOR_TOLERANCE`] says what it means for a fit.
///
/// # Errors
///
/// What differs, as a sentence.
pub fn fit_matches_input(
    known: &[[f32; 3]],
    fitted: &[[f32; 3]],
    tolerance: f32,
) -> Result<(), String> {
    if known.len() != fitted.len() {
        return Err(format!(
            "the fit found {} zone(s), the photos were made of {}",
            fitted.len(),
            known.len()
        ));
    }
    let luminance =
        |c: &[f32; 3]| 0.2126_f32.mul_add(c[0], 0.7152_f32.mul_add(c[1], 0.0722 * c[2]));
    let sorted = |colors: &[[f32; 3]]| {
        let mut sorted = colors.to_vec();
        sorted.sort_by(|a, b| luminance(a).total_cmp(&luminance(b)));
        sorted
    };
    for (at, (want, got)) in sorted(known).iter().zip(sorted(fitted)).enumerate() {
        if let Some(channel) = (0..3).find(|&i| (want[i] - got[i]).abs() > tolerance) {
            return Err(format!(
                "zone {at}: channel {channel} fitted {:.3}, the photos hold {:.3} (allowed {tolerance})",
                got[channel], want[channel]
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        super::work::{BacklightChoice, CameraChoice, build_calibration},
        BLUE_ABSORBER, COLOR_TOLERANCE, GREEN_ABSORBER, Tint, fit_matches_input, zone_rgb,
    };
    use pleochroma::color::led::LedKind;

    #[test]
    fn the_tolerance_tells_a_tenth_from_a_fifth_of_the_absorption() {
        let calibration = build_calibration(
            &CameraChoice::Fallback,
            &BacklightChoice::Led(LedKind::B3),
            [0.9; 3],
            None,
        )
        .expect("the bundled calibration");
        for tint in [GREEN_ABSORBER, BLUE_ABSORBER] {
            let known = [zone_rgb(&tint.absorption(), &calibration)];
            for (factor, accepted) in [
                (1.0_f32, true),
                (0.9, true),
                (1.1, true),
                (0.8, false),
                (1.2, false),
                (0.0, false),
            ] {
                let other = Tint {
                    peak_per_mm: tint.peak_per_mm * factor,
                    ..tint
                };
                let fitted = [zone_rgb(&other.absorption(), &calibration)];
                let verdict = fit_matches_input(&known, &fitted, COLOR_TOLERANCE);
                if accepted {
                    assert_eq!(verdict, Ok(()), "{tint:?} times {factor}");
                } else {
                    assert!(
                        verdict
                            .as_ref()
                            .is_err_and(|why| why.starts_with("zone 0: channel")),
                        "{tint:?} times {factor}: {verdict:?}"
                    );
                }
            }
        }
        let known = [zone_rgb(&GREEN_ABSORBER.absorption(), &calibration)];
        let fitted = [zone_rgb(&BLUE_ABSORBER.absorption(), &calibration)];
        let verdict = fit_matches_input(&known, &fitted, COLOR_TOLERANCE);
        assert!(
            verdict
                .as_ref()
                .is_err_and(|why| why.starts_with("zone 0: channel")),
            "{verdict:?}"
        );
    }
}
