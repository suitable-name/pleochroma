//! `AppSettings::tray_reflection`: the "Tray Reflection" slider's head-on reflectance of the
//! glossy tray under the stone, its slider mapping and the one rule every loaded or edited
//! value passes through.
//!
//! The rule's one definition is `pleochroma_vault::model::design_lighting::values`'s
//! [`clamp_tray_reflection`], shared with the browser app; this module re-exports it.

pub use pleochroma_vault::model::design_lighting::values::clamp_tray_reflection;

/// The Tray Reflection slider's percent (`0..=100`) as a head-on reflectance, snapped to whole
/// percents and limited to `0.0..=1.0` (NaN means off).
#[must_use]
pub fn tray_reflection_from_percent(percent: f32) -> f32 {
    clamp_tray_reflection(percent.round() / 100.0)
}

/// A reflectance as the Tray Reflection slider's percent (`0.0..=100.0`).
#[must_use]
pub fn percent_from_tray_reflection(reflection: f32) -> f32 {
    clamp_tray_reflection(reflection) * 100.0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The slider's whole percents map to a reflectance and back.
    #[test]
    fn the_tray_reflection_slider_snaps_to_whole_percents() {
        assert_eq!(tray_reflection_from_percent(0.0).to_bits(), 0);
        assert_eq!(
            tray_reflection_from_percent(4.2).to_bits(),
            0.04f32.to_bits()
        );
        assert_eq!(
            tray_reflection_from_percent(250.0).to_bits(),
            1.0f32.to_bits()
        );
        assert_eq!(tray_reflection_from_percent(f32::NAN).to_bits(), 0);
        assert_eq!(
            percent_from_tray_reflection(0.5).to_bits(),
            50.0f32.to_bits()
        );
    }

    /// Off is always `+0.0`; the top end is `1.0`, also for infinity.
    #[test]
    fn the_clamp_reads_every_off_value_as_positive_zero() {
        for off in [-0.0f32, 0.0, -0.5, f32::NEG_INFINITY, f32::NAN] {
            assert_eq!(clamp_tray_reflection(off).to_bits(), 0, "{off}");
        }
        assert_eq!(clamp_tray_reflection(0.04).to_bits(), 0.04f32.to_bits());
        assert_eq!(clamp_tray_reflection(1.0).to_bits(), 1.0f32.to_bits());
        assert_eq!(clamp_tray_reflection(7.0).to_bits(), 1.0f32.to_bits());
        assert_eq!(
            clamp_tray_reflection(f32::INFINITY).to_bits(),
            1.0f32.to_bits()
        );
    }

    /// A lighting leaves an off tray reflection out of the stored text (a stored lighting
    /// without the key stays byte-identical to the earlier format), and writes a reflection
    /// that is on; the same helper skips the unturned environment map yaw.
    #[test]
    fn the_skip_helper_leaves_out_an_off_value_only() {
        assert!(super::super::is_default_value(&0.0f32));
        assert!(super::super::is_default_value(&-0.0f32));
        assert!(!super::super::is_default_value(&0.01f32));
        assert!(!super::super::is_default_value(&90.0f32));
    }
}
