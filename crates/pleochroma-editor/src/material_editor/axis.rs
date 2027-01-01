//! The material editor's default crystal-axis form: the direction a custom material's crystal
//! axis (and, for a biaxial material, its Second Axis) turns to when a design uses it.

use pleochroma::optics::materials::OpticalCharacter;

/// Largest tilt of the crystal axis from the vertical, in degrees.
const MAX_TILT_DEG: f32 = 90.0;
/// The azimuth range is `0..=MAX_AZIMUTH_DEG` (a full turn).
const MAX_AZIMUTH_DEG: f32 = 360.0;
/// The Second Axis turn range is `0..=MAX_SECOND_DEG` (a line, so half a turn).
const MAX_SECOND_DEG: f32 = 180.0;

/// The default crystal-axis orientation the dialog hands to Save, in degrees. `tilt` and
/// `azimuth` are both set or both `None` (the material's built-in axis).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DefaultAxisForm {
    /// Tilt from the stone's vertical (0 to 90), in degrees.
    pub tilt: Option<f32>,
    /// Azimuth around the vertical (0 to 360), in degrees.
    pub azimuth: Option<f32>,
    /// Second Axis turn of a biaxial material (0 to 180), in degrees.
    pub second: Option<f32>,
}

impl DefaultAxisForm {
    /// What a material of `character` may store: nothing for an isotropic one, no Second Axis
    /// for a non-biaxial one, and every angle finite and clamped into its range. Tilt and
    /// azimuth are kept or dropped together.
    #[must_use]
    pub fn resolved(self, character: OpticalCharacter) -> Self {
        if character == OpticalCharacter::Isotropic {
            return Self::default();
        }
        let clamp = |value: Option<f32>, max: f32| {
            value.filter(|v| v.is_finite()).map(|v| v.clamp(0.0, max))
        };
        let (Some(tilt), Some(azimuth)) = (
            clamp(self.tilt, MAX_TILT_DEG),
            clamp(self.azimuth, MAX_AZIMUTH_DEG),
        ) else {
            return Self::default();
        };
        let biaxial = matches!(
            character,
            OpticalCharacter::BiaxialPositive | OpticalCharacter::BiaxialNegative
        );
        Self {
            tilt: Some(tilt),
            azimuth: Some(azimuth),
            second: if biaxial {
                clamp(self.second, MAX_SECOND_DEG)
            } else {
                None
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(tilt: f32, azimuth: f32, second: Option<f32>) -> DefaultAxisForm {
        DefaultAxisForm {
            tilt: Some(tilt),
            azimuth: Some(azimuth),
            second,
        }
    }

    #[test]
    fn an_isotropic_material_stores_no_axis() {
        assert_eq!(
            set(30.0, 45.0, Some(10.0)).resolved(OpticalCharacter::Isotropic),
            DefaultAxisForm::default()
        );
    }

    #[test]
    fn a_uniaxial_material_drops_the_second_axis_and_a_biaxial_one_keeps_it() {
        let form = set(30.0, 45.0, Some(10.0));
        assert_eq!(
            form.resolved(OpticalCharacter::UniaxialNegative),
            set(30.0, 45.0, None)
        );
        assert_eq!(
            form.resolved(OpticalCharacter::BiaxialPositive),
            set(30.0, 45.0, Some(10.0))
        );
    }

    #[test]
    fn tilt_and_azimuth_are_kept_or_dropped_together_and_clamped() {
        let half = DefaultAxisForm {
            tilt: Some(30.0),
            ..DefaultAxisForm::default()
        };
        assert_eq!(
            half.resolved(OpticalCharacter::UniaxialPositive),
            DefaultAxisForm::default()
        );
        assert_eq!(
            set(120.0, 400.0, Some(200.0)).resolved(OpticalCharacter::BiaxialNegative),
            set(90.0, 360.0, Some(180.0))
        );
        assert_eq!(
            set(f32::NAN, 10.0, None).resolved(OpticalCharacter::UniaxialPositive),
            DefaultAxisForm::default()
        );
    }
}
