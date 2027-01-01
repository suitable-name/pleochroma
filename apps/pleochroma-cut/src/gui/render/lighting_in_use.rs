//! The "Some advanced settings are in use" notes of the Lighting tab.
//!
//! Simple mode hides the Viewer block (surface glare and head shadow) and the three Stone Pose
//! angle rows. A hidden setting keeps its value and still applies, so while Simple is on the tab
//! says so when one of them is off the value its reset link puts back.
//!
//! The decision is [`HiddenLighting::viewer_in_use`] and [`HiddenLighting::pose_in_use`]. The
//! tab asks through the pure callbacks `SettingsModel.viewer_in_use` and
//! `SettingsModel.pose_in_use`, which [`setup_lighting_in_use_callbacks`] answers.

use crate::{HiddenLightingValues, MainWindow, SettingsModel};
use slint::ComponentHandle;

/// How far a pose angle may lie from zero and still count as not posed.
const HALF_DEGREE: f32 = 0.5;

/// What the controls Simple mode hides hold, as the tab sends them: the two whole numbers are
/// the shown, rounded values, the two `_counts` say whether the control has an effect under the
/// light on screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HiddenLighting {
    /// Surface glare in percent.
    pub glare_pct: i32,
    /// Whether the glare slider applies (not under an HDR map).
    pub glare_counts: bool,
    /// Head-shadow radius in degrees.
    pub head_shadow_deg: i32,
    /// Whether the head shadow applies (not under an HDR map or a studio light).
    pub head_shadow_counts: bool,
    /// Stone tilt in degrees.
    pub tilt_deg: f32,
    /// Stone turn in degrees.
    pub turn_deg: f32,
    /// Stone spin in degrees.
    pub spin_deg: f32,
}

impl HiddenLighting {
    /// The values the reset links put back.
    pub const DEFAULT: Self = Self {
        glare_pct: 100,
        glare_counts: true,
        head_shadow_deg: 16,
        head_shadow_counts: true,
        tilt_deg: 0.0,
        turn_deg: 0.0,
        spin_deg: 0.0,
    };

    /// Whether the hidden Viewer block holds a value that has an effect and is not its default.
    #[must_use]
    pub const fn viewer_in_use(&self) -> bool {
        (self.glare_pct < Self::DEFAULT.glare_pct && self.glare_counts)
            || (self.head_shadow_deg != Self::DEFAULT.head_shadow_deg && self.head_shadow_counts)
    }

    /// Whether the stone is posed: an angle is off zero by more than half a degree. A turn or a
    /// spin of a full circle is zero too; a tilt of a full circle is not.
    #[must_use]
    pub fn pose_in_use(&self) -> bool {
        let off_zero = |angle: f32| angle.abs() > HALF_DEGREE;
        let off_the_circle = |angle: f32| off_zero(angle) && (angle.abs() - 360.0).abs() > HALF_DEGREE;
        off_zero(self.tilt_deg) || off_the_circle(self.turn_deg) || off_the_circle(self.spin_deg)
    }
}

impl From<HiddenLightingValues> for HiddenLighting {
    fn from(values: HiddenLightingValues) -> Self {
        Self {
            glare_pct: values.glare_pct,
            glare_counts: values.glare_counts,
            head_shadow_deg: values.head_shadow_deg,
            head_shadow_counts: values.head_shadow_counts,
            tilt_deg: values.tilt_deg,
            turn_deg: values.turn_deg,
            spin_deg: values.spin_deg,
        }
    }
}

/// Answers `SettingsModel.viewer_in_use` and `SettingsModel.pose_in_use`.
pub(in crate::gui) fn setup_lighting_in_use_callbacks(ui: &MainWindow) {
    let model = ui.global::<SettingsModel>();
    model.on_viewer_in_use(|values| HiddenLighting::from(values).viewer_in_use());
    model.on_pose_in_use(|values| HiddenLighting::from(values).pose_in_use());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::model::{AppSettings, percent_from_surface_glare};

    const DEFAULT: HiddenLighting = HiddenLighting::DEFAULT;

    #[test]
    fn the_viewer_values_off_their_defaults_count_only_while_they_apply() {
        assert!(!DEFAULT.viewer_in_use());
        for (settings, used) in [
            (HiddenLighting { glare_pct: 95, ..DEFAULT }, true),
            (
                HiddenLighting {
                    glare_pct: 95,
                    glare_counts: false,
                    ..DEFAULT
                },
                false,
            ),
            (HiddenLighting { head_shadow_deg: 15, ..DEFAULT }, true),
            (HiddenLighting { head_shadow_deg: 17, ..DEFAULT }, true),
            (
                HiddenLighting {
                    head_shadow_deg: 17,
                    head_shadow_counts: false,
                    ..DEFAULT
                },
                false,
            ),
        ] {
            assert_eq!(settings.viewer_in_use(), used, "{settings:?}");
        }
    }

    #[test]
    fn a_pose_counts_past_half_a_degree_and_a_full_turn_is_no_turn() {
        assert!(!DEFAULT.pose_in_use());
        for (angle, used) in [(0.5, false), (-0.5, false), (0.51, true), (-0.51, true), (360.0, true)] {
            let settings = HiddenLighting { tilt_deg: angle, ..DEFAULT };
            assert_eq!(settings.pose_in_use(), used, "tilt {angle}");
        }
        for (angle, used) in [(0.5, false), (359.5, false), (360.0, false), (0.51, true), (359.49, true)] {
            let turned = HiddenLighting { turn_deg: angle, ..DEFAULT };
            assert_eq!(turned.pose_in_use(), used, "turn {angle}");
            let spun = HiddenLighting { spin_deg: angle, ..DEFAULT };
            assert_eq!(spun.pose_in_use(), used, "spin {angle}");
        }
    }

    /// The defaults must be what a fresh install holds, or the note would show on every start.
    #[test]
    fn the_default_values_are_the_persisted_defaults() {
        let persisted = AppSettings::default();
        let number = |value: i32| f32::from(i16::try_from(value).expect("a small number"));
        assert_eq!(
            percent_from_surface_glare(persisted.surface_glare),
            number(DEFAULT.glare_pct)
        );
        assert_eq!(persisted.head_shadow_deg, number(DEFAULT.head_shadow_deg));
        assert_eq!(
            persisted.stone_pose,
            [DEFAULT.tilt_deg, DEFAULT.turn_deg, DEFAULT.spin_deg]
        );
    }
}
