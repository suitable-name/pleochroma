//! The one sentence that tells a cutter how the crystal axis runs in the rough, in the words
//! every surface of the app uses (the phone's Cutting Mode, the cutting sheet).
//!
//! The axis is described the way the Stone tab sets it: how far it leans from the table
//! normal and toward which azimuth (see the module documentation of [`super`] for the
//! convention), plus the turn of the second axis of a biaxial stone when one is set.

use super::CrystalOrientation;
use pleochroma::optics::materials::OpticalCharacter;

/// Tilts within this many degrees of 0 or 90 are said as "straight through the table" and
/// "flat in the table plane".
const SNAP_DEG: f64 = 0.5;

/// What the sentence calls the axis of a uniaxial stone: its c axis.
const UNIAXIAL_AXIS: &str = "crystal axis (c-axis)";

/// What the sentence calls the axis of a biaxial stone: the module defines it as gamma, the
/// direction of the largest refractive index, which is not the crystallographic c axis of every
/// biaxial mineral.
const BIAXIAL_AXIS: &str = "crystal axis (the gamma direction, largest refractive index)";

/// `value` in whole degrees on a circle of `full` degrees: a value that rounds up to the whole
/// circle is said as 0.
fn whole_degrees(value: f64, full: f64) -> f64 {
    let rounded = value.round();
    if rounded >= full { 0.0 } else { rounded }
}

/// The `Orient the rough so the crystal axis ... runs ...` sentence for `orientation`.
///
/// It is written for a material of the optical character `character`: the axis of a biaxial
/// stone is named as the gamma direction (the largest refractive index), the axis of any other
/// stone as its c axis.
///
/// - Tilt 0: `runs straight through the table.`
/// - Tilt 90: `lies flat in the table plane, along azimuth 33°.`
/// - Anything between: `leans 40° from the table normal, toward azimuth 120°.`
///
/// A Second Axis turn adds `The second axis is turned 37° about it.` The azimuth runs from
/// the model's `+X` side toward `+Z` (clockwise seen from above the table).
///
/// The azimuth is also named as an index of the design's index gear when `index` is given: it
/// reads `toward azimuth 120° (index 32).`, as the cutting sheet prints it. `index` is the text
/// of the index (`"32"`); it is ignored for an axis through the table, which has no azimuth.
///
/// ```text
/// Orient the rough so the crystal axis (c-axis) leans 40° from the table normal, toward azimuth 120°.
/// Orient the rough so the crystal axis (the gamma direction, largest refractive index) leans 40° ...
/// ```
#[must_use]
pub fn orientation_sentence_for_character(
    orientation: &CrystalOrientation,
    index: Option<&str>,
    character: OpticalCharacter,
) -> String {
    let axis = if crate::material::is_biaxial(character) {
        BIAXIAL_AXIS
    } else {
        UNIAXIAL_AXIS
    };
    sentence(orientation, index, axis)
}

fn sentence(orientation: &CrystalOrientation, index: Option<&str>, axis: &str) -> String {
    let tilt = orientation.axis.tilt_deg();
    let azimuth = whole_degrees(orientation.axis.azimuth_deg(), 360.0);
    let at = index.map_or_else(String::new, |index| format!(" (index {index})"));
    let course = if tilt <= SNAP_DEG {
        "runs straight through the table.".to_owned()
    } else if tilt >= 90.0 - SNAP_DEG {
        format!("lies flat in the table plane, along azimuth {azimuth:.0}\u{b0}{at}.")
    } else {
        format!(
            "leans {tilt:.0}\u{b0} from the table normal, toward azimuth {azimuth:.0}\u{b0}{at}."
        )
    };
    let second = orientation
        .second_turn_deg
        .map_or_else(String::new, |turn| {
            format!(
                " The second axis is turned {:.0}\u{b0} about it.",
                whole_degrees(turn, 180.0)
            )
        });
    format!("Orient the rough so the {axis} {course}{second}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sentence for a uniaxial stone, without an index.
    fn orientation_sentence(orientation: &CrystalOrientation) -> String {
        orientation_sentence_for_character(orientation, None, OpticalCharacter::UniaxialPositive)
    }

    #[test]
    fn the_three_shapes_of_the_sentence() {
        let through = CrystalOrientation::from_angles(0.0, 0.0, None);
        assert_eq!(
            orientation_sentence(&through),
            "Orient the rough so the crystal axis (c-axis) runs straight through the table."
        );
        let flat = CrystalOrientation::from_angles(90.0, 33.0, None);
        assert_eq!(
            orientation_sentence(&flat),
            "Orient the rough so the crystal axis (c-axis) lies flat in the table plane, along azimuth 33\u{b0}."
        );
        let leaning = CrystalOrientation::from_angles(40.0, 120.0, None);
        assert_eq!(
            orientation_sentence(&leaning),
            "Orient the rough so the crystal axis (c-axis) leans 40\u{b0} from the table normal, toward azimuth 120\u{b0}."
        );
    }

    #[test]
    fn a_second_axis_turn_is_named() {
        let turned = CrystalOrientation::from_angles(90.0, 0.0, Some(37.0));
        assert!(
            orientation_sentence(&turned)
                .ends_with(" The second axis is turned 37\u{b0} about it.")
        );
    }

    #[test]
    fn a_line_past_the_equator_reads_as_its_canonical_form() {
        // Tilt 150 from the normal is the same line as tilt 30 on the opposite azimuth.
        let a = CrystalOrientation::from_angles(150.0, 0.0, None);
        let b = CrystalOrientation::from_angles(30.0, 180.0, None);
        assert_eq!(orientation_sentence(&a), orientation_sentence(&b));
    }

    /// A biaxial stone's axis is the gamma direction, not the c axis.
    #[test]
    fn a_biaxial_stones_axis_is_the_gamma_direction_not_the_c_axis() {
        let turned = CrystalOrientation::from_angles(40.0, 120.0, Some(37.0));
        let biaxial =
            orientation_sentence_for_character(&turned, None, OpticalCharacter::BiaxialPositive);
        assert_eq!(
            biaxial,
            "Orient the rough so the crystal axis (the gamma direction, largest refractive \
             index) leans 40\u{b0} from the table normal, toward azimuth 120\u{b0}. The second \
             axis is turned 37\u{b0} about it."
        );
        assert!(!biaxial.contains("c-axis"));
        for character in [
            OpticalCharacter::UniaxialPositive,
            OpticalCharacter::UniaxialNegative,
            OpticalCharacter::Isotropic,
        ] {
            assert_eq!(
                orientation_sentence_for_character(&turned, None, character),
                orientation_sentence(&turned)
            );
        }
        let indexed = orientation_sentence_for_character(
            &turned,
            Some("32"),
            OpticalCharacter::BiaxialNegative,
        );
        assert!(indexed.contains("toward azimuth 120\u{b0} (index 32)."));
    }

    /// An azimuth from 359.5 and a turn from 179.5 are said as 0, never "360" or "180".
    #[test]
    fn an_angle_that_rounds_up_to_a_full_turn_is_said_as_zero() {
        let almost = CrystalOrientation::from_angles(40.0, 359.6, Some(179.7));
        let text = orientation_sentence(&almost);
        assert!(text.contains("toward azimuth 0\u{b0}."), "{text}");
        assert!(text.contains("turned 0\u{b0} about it."), "{text}");
        assert!(!text.contains("360") && !text.contains("180"), "{text}");
        assert_eq!(whole_degrees(359.5, 360.0), 0.0);
        assert_eq!(whole_degrees(179.5, 180.0), 0.0);
        assert_eq!(whole_degrees(359.4, 360.0), 359.0);
        assert_eq!(whole_degrees(179.4, 180.0), 179.0);
    }
}
