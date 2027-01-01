//! `AppSettings::faceting_machine`: the cutter's faceting machine, a per-user preference.
//!
//! The machine decides the direction of the scratches a polished or ground facet shows (see
//! `pleochroma::optics::raytracer::surface::sweep`). Cutters' machines differ, so the setting
//! belongs to the user and is never stored in a design. The default is the plain machine: the
//! dop arm points at the lap centre, so the scratches run parallel to the girdle, with the
//! typical sweep. It is edited from the render UI (`gui::render::faceting_machine_ui`).

use pleochroma::optics::raytracer::surface::FacetingMachine;
use pleochroma_editor::surface_finish::{machine_from_values, within_lap};
use serde::{Deserialize, Serialize};

/// The faceting machine as it is stored in the settings file.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FacetingMachineSetting {
    /// The angle in degrees between the dop arm and the radial line through the contact point.
    pub arm_offset_deg: f32,
    /// The radius of the lap in millimetres.
    pub lap_radius_mm: f32,
    /// The distance in millimetres of the line of the dop arm from the lap centre (`0` when the
    /// arm points at the centre).
    pub mast_distance_mm: f32,
    /// The smaller contact radius of the last polishing pass, in millimetres.
    pub sweep_inner_mm: f32,
    /// The larger contact radius of the last polishing pass, in millimetres.
    pub sweep_outer_mm: f32,
}

impl Default for FacetingMachineSetting {
    /// The default machine: the arm points at the lap centre, a typical sweep.
    fn default() -> Self {
        Self::from_machine(&FacetingMachine::DEFAULT)
    }
}

impl FacetingMachineSetting {
    /// The setting that stands for `machine`.
    #[must_use]
    pub const fn from_machine(machine: &FacetingMachine) -> Self {
        Self {
            arm_offset_deg: machine.arm_offset_deg,
            lap_radius_mm: machine.lap_radius_mm,
            mast_distance_mm: machine.mast_distance_mm,
            sweep_inner_mm: machine.sweep.inner_mm,
            sweep_outer_mm: machine.sweep.outer_mm,
        }
    }

    /// Whether this is the default machine (nothing worth writing to the file).
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// The setting with its mast and its sweep kept on its lap.
    #[must_use]
    pub fn within_lap(self) -> Self {
        let (mast_distance_mm, [sweep_inner_mm, sweep_outer_mm]) = within_lap(
            self.lap_radius_mm,
            self.mast_distance_mm,
            [self.sweep_inner_mm, self.sweep_outer_mm],
        );
        Self {
            mast_distance_mm,
            sweep_inner_mm,
            sweep_outer_mm,
            ..self
        }
    }

    /// The machine the renderer takes, by the rule the browser uses too
    /// ([`machine_from_values`]): an unusable hand-edited value falls back to the default for
    /// that part.
    #[must_use]
    pub fn to_machine(self) -> FacetingMachine {
        machine_from_values(
            self.arm_offset_deg,
            self.lap_radius_mm,
            self.mast_distance_mm,
            self.sweep_inner_mm,
            self.sweep_outer_mm,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::model::{AppSettings, SettingsFile};

    #[test]
    fn the_default_is_the_plain_machine_and_a_file_without_the_key_loads_it() {
        assert_eq!(
            AppSettings::default().faceting_machine.to_machine(),
            FacetingMachine::DEFAULT
        );
        let parsed: SettingsFile = toml::from_str("[settings]\nexposure = 1.2\n").expect("parse");
        assert!(parsed.settings.faceting_machine.is_default());
    }

    #[test]
    fn the_default_machine_is_not_written_and_a_changed_one_round_trips() {
        let text = toml::to_string(&SettingsFile::default()).expect("serialize");
        assert!(!text.contains("faceting_machine"), "{text}");
        let mut file = SettingsFile::default();
        file.settings.faceting_machine.arm_offset_deg = 12.5;
        file.settings.faceting_machine.mast_distance_mm = 30.0;
        let text = toml::to_string(&file).expect("serialize");
        let back: SettingsFile = toml::from_str(&text).expect("parse");
        assert_eq!(
            back.settings.faceting_machine,
            file.settings.faceting_machine
        );
    }

    #[test]
    fn the_setting_round_trips_through_the_model_numbers_and_back_to_a_machine() {
        let setting = FacetingMachineSetting {
            arm_offset_deg: 12.5,
            lap_radius_mm: 120.0,
            mast_distance_mm: 35.0,
            sweep_inner_mm: 50.0,
            sweep_outer_mm: 100.0,
        };
        let machine = setting.to_machine();
        assert_eq!(FacetingMachineSetting::from_machine(&machine), setting);
    }

    #[test]
    fn a_setting_with_an_unusable_lap_is_left_alone() {
        let unusable = FacetingMachineSetting {
            arm_offset_deg: 0.0,
            lap_radius_mm: -3.0,
            mast_distance_mm: 80.0,
            sweep_inner_mm: 40.0,
            sweep_outer_mm: 90.0,
        };
        assert_eq!(unusable.within_lap(), unusable);
        let machine = unusable.to_machine();
        assert_eq!(
            FacetingMachineSetting::from_machine(&machine),
            FacetingMachineSetting {
                lap_radius_mm: 100.0,
                ..unusable
            }
        );

        let usable = FacetingMachineSetting {
            lap_radius_mm: 50.0,
            ..unusable
        };
        assert_eq!(
            usable.within_lap(),
            FacetingMachineSetting {
                mast_distance_mm: 50.0,
                sweep_inner_mm: 40.0,
                sweep_outer_mm: 50.0,
                ..usable
            }
        );

        assert!(FacetingMachineSetting::default().within_lap().is_default());
    }

    #[test]
    fn a_bad_value_falls_back_to_the_default_for_that_part() {
        let bad = FacetingMachineSetting {
            arm_offset_deg: f32::NAN,
            lap_radius_mm: -3.0,
            mast_distance_mm: f32::INFINITY,
            sweep_inner_mm: 90.0,
            sweep_outer_mm: 10.0,
        };
        let machine = bad.to_machine();
        assert_eq!(machine.arm_offset_deg.to_bits(), 0.0f32.to_bits());
        assert_eq!(
            machine.lap_radius_mm.to_bits(),
            FacetingMachine::DEFAULT.lap_radius_mm.to_bits()
        );
        assert_eq!(machine.mast_distance_mm.to_bits(), 0.0f32.to_bits());
        assert!(machine.sweep.inner_mm <= machine.sweep.outer_mm);
    }
}
