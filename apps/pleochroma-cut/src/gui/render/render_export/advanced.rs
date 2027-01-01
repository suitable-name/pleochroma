//! The "Some advanced settings are in use" note of the export dialog.
//!
//! Simple mode hides the compute choice, the ray-bounce cap, the color space, the transfer and
//! the lighting-preset fan-out. All five are remembered or keep their ticks, so each can be in
//! use: a bounce cap other than the default, a wide-gamut color space, a compute choice or a
//! final-picture-only transfer, or a saved lighting ticked in the Advanced view and still
//! ticked after a switch to Simple. Without a reachable coordinator the export runs on this
//! computer whatever is chosen, so the compute choice and the transfer have no effect then.
//! The note tells the user, rather than leaving a file that looks different for a reason
//! nobody can see.
//!
//! The decision is [`HiddenExportSettings::in_use`], a pure comparison with the dialog's defaults.
//! The dialog (`export_dialog.slint`) asks for it through the pure callback
//! `ExportModel.advanced_in_use`, which [`setup_advanced_in_use_callback`] answers. The same
//! function answers `ExportModel.still_samples`, the samples the dialog shows and sends.

use crate::{
    ExportModel, HiddenExportValues, MainWindow,
    gui::render::output_defaults::{exponent_of, output_engine},
    settings::model::still_samples,
};
use slint::ComponentHandle;

/// What the controls Simple mode hides hold, as the dialog sends them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HiddenExportSettings {
    /// Color-space pill: 0 sRGB (the default), 1 Display P3, 2 Rec.2020.
    pub color_space_index: i32,
    /// Compute pill: 0 local only, 1 remote only, 2 local and remote (the default).
    pub compute_target_index: i32,
    /// Transfer pill: 0 full data (the default), 1 final picture only.
    pub transfer_index: i32,
    /// Max Ray Bounces, as the number of bounces.
    pub max_bounces: i32,
    /// Whether a remote worker is reachable. The compute choice and the transfer only matter
    /// then.
    pub remote_available: bool,
    /// How many saved lightings are ticked for the fan-out: each one is another file, so the
    /// export takes that much longer. The list is hidden in Simple mode but keeps its ticks.
    pub fanout_selected: i32,
}

impl HiddenExportSettings {
    /// The values of an export nobody changed: sRGB, local and remote, full data, 12 bounces
    /// and no ticked lighting.
    pub const DEFAULT: Self = Self {
        color_space_index: 0,
        compute_target_index: 2,
        transfer_index: 0,
        max_bounces: 12,
        remote_available: false,
        fanout_selected: 0,
    };

    /// Whether any hidden setting is off its default.
    #[must_use]
    pub const fn in_use(&self) -> bool {
        let default = Self::DEFAULT;
        self.color_space_index != default.color_space_index
            || self.max_bounces != default.max_bounces
            || self.fanout_selected > 0
            || (self.remote_available
                && (self.compute_target_index != default.compute_target_index
                    || self.transfer_index != default.transfer_index))
    }
}

/// The samples per pixel of the dialog's renderer `engine_index`, tap pill and slider.
fn dialog_samples(engine_index: i32, taps: i32, exponent_raw: f32) -> i32 {
    let engine = output_engine(engine_index, taps, false);
    let samples = still_samples(engine, exponent_of(exponent_raw));
    i32::try_from(samples).unwrap_or(i32::MAX)
}

/// Answers `ExportModel.advanced_in_use`, the pure callback behind the dialog's note, and
/// `ExportModel.still_samples`.
pub(super) fn setup_advanced_in_use_callback(ui: &MainWindow) {
    ui.global::<ExportModel>().on_still_samples(dialog_samples);
    ui.global::<ExportModel>()
        .on_advanced_in_use(|hidden: HiddenExportValues| {
            HiddenExportSettings {
                color_space_index: hidden.color_space_index,
                compute_target_index: hidden.compute_target_index,
                transfer_index: hidden.transfer_index,
                max_bounces: hidden.max_bounces,
                remote_available: hidden.remote_reachable,
                fanout_selected: hidden.lightings_ticked,
            }
            .in_use()
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        gui::color_space_from_index,
        settings::{ExportTransfer, model::StillOutput},
    };
    use pleochroma::color::ColorSpace;
    use pleochroma_cut_ui_units::on_ui_thread;

    const DEFAULT: HiddenExportSettings = HiddenExportSettings::DEFAULT;
    /// The defaults with a reachable coordinator.
    const REACHABLE: HiddenExportSettings = HiddenExportSettings {
        remote_available: true,
        ..HiddenExportSettings::DEFAULT
    };

    #[test]
    fn a_hidden_bounce_cap_counts_as_in_use() {
        for max_bounces in [4, 11, 12, 13, 20, 64] {
            for remote_available in [true, false] {
                let settings = HiddenExportSettings {
                    max_bounces,
                    remote_available,
                    ..DEFAULT
                };
                assert_eq!(settings.in_use(), max_bounces != 12, "{settings:?}");
            }
        }
    }

    #[test]
    fn a_hidden_compute_choice_counts_only_while_a_coordinator_is_reachable() {
        for compute_target_index in [0, 1, 2] {
            for remote_available in [true, false] {
                let settings = HiddenExportSettings {
                    compute_target_index,
                    remote_available,
                    ..DEFAULT
                };
                assert_eq!(
                    settings.in_use(),
                    remote_available && compute_target_index != 2,
                    "{settings:?}"
                );
            }
        }
    }

    #[test]
    fn the_dialog_asks_rust_for_its_samples() {
        assert_eq!(dialog_samples(0, 16, 10.0), 1024);
        assert_eq!(dialog_samples(0, 16, 9.6), 1024);
        assert_eq!(dialog_samples(1, 16, 10.0), 16);
        assert_eq!(dialog_samples(0, 16, 40.0), 32_768);
    }

    #[test]
    fn the_sample_callback_and_the_sizes_are_wired() {
        use crate::{
            SettingsModel, gui::render::parameter_constants::publish_parameter_constants,
            settings::model::STILL_SIZES,
        };
        use slint::Model as _;

        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            publish_parameter_constants(&ui);
            setup_advanced_in_use_callback(&ui);
            assert_eq!(
                ui.global::<ExportModel>().invoke_still_samples(1, 16, 10.0),
                16
            );
            let sizes: Vec<(u32, u32)> = ui
                .global::<SettingsModel>()
                .get_still_sizes()
                .iter()
                .map(|size| (size.width.cast_unsigned(), size.height.cast_unsigned()))
                .collect();
            assert_eq!(sizes, STILL_SIZES);
        });
    }

    #[test]
    fn the_default_values_are_the_stored_defaults() {
        let still = StillOutput::default();
        assert_eq!(DEFAULT.compute_target_index, still.compute.index());
        assert_eq!(u32::try_from(DEFAULT.max_bounces), Ok(still.bounces));
        assert_eq!(DEFAULT.color_space_index, still.color_space_index);
        assert!(!DEFAULT.in_use());
    }

    #[test]
    fn the_dialogs_question_reaches_the_rule_field_by_field() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            setup_advanced_in_use_callback(&ui);
            let model = ui.global::<ExportModel>();
            let base = || HiddenExportValues {
                color_space_index: 0,
                compute_target_index: 2,
                transfer_index: 0,
                max_bounces: 12,
                remote_reachable: true,
                lightings_ticked: 0,
            };
            assert!(!model.invoke_advanced_in_use(base()));
            for changed in [
                HiddenExportValues {
                    color_space_index: 1,
                    ..base()
                },
                HiddenExportValues {
                    compute_target_index: 0,
                    ..base()
                },
                HiddenExportValues {
                    transfer_index: 1,
                    ..base()
                },
                HiddenExportValues {
                    max_bounces: 4,
                    ..base()
                },
                HiddenExportValues {
                    lightings_ticked: 1,
                    ..base()
                },
            ] {
                assert!(model.invoke_advanced_in_use(changed));
            }
            assert!(!model.invoke_advanced_in_use(HiddenExportValues {
                compute_target_index: 0,
                transfer_index: 1,
                remote_reachable: false,
                ..base()
            }));
        });
    }

    /// A ticked saved lighting (hidden in Simple mode) counts as in use,
    /// with the color space, the transfer and the worker availability unchanged. Fails when
    /// the note does not react to the preset.
    #[test]
    fn a_ticked_fanout_lighting_counts_as_in_use() {
        let ticked = HiddenExportSettings {
            fanout_selected: 1,
            ..DEFAULT
        };
        assert!(ticked.in_use());
        let without_remote = HiddenExportSettings {
            remote_available: false,
            ..ticked
        };
        assert!(
            without_remote.in_use(),
            "the fan-out costs time with or without a remote"
        );
    }

    #[test]
    fn the_default_export_is_not_advanced() {
        assert!(!DEFAULT.in_use());
        assert!(
            !HiddenExportSettings {
                remote_available: false,
                ..DEFAULT
            }
            .in_use()
        );
    }

    #[test]
    fn a_wide_gamut_colour_space_counts_as_in_use() {
        for color_space_index in [1, 2] {
            let settings = HiddenExportSettings {
                color_space_index,
                ..DEFAULT
            };
            assert!(settings.in_use(), "{settings:?}");
        }
    }

    #[test]
    fn a_final_picture_transfer_counts_only_while_a_remote_is_reachable() {
        let with_remote = HiddenExportSettings {
            transfer_index: 1,
            ..REACHABLE
        };
        assert!(with_remote.in_use());
        let without_remote = HiddenExportSettings {
            remote_available: false,
            ..with_remote
        };
        assert!(!without_remote.in_use());
    }

    /// The defaults above are the dialog's: pill 0 is sRGB and the full-data transfer, so a
    /// reordered pill row would make the note wrong.
    #[test]
    fn the_default_pills_are_srgb_and_full_data() {
        assert_eq!(
            color_space_from_index(DEFAULT.color_space_index),
            ColorSpace::Srgb
        );
        assert_eq!(
            ExportTransfer::from_index(DEFAULT.transfer_index),
            ExportTransfer::default()
        );
        assert_eq!(ExportTransfer::default().index(), DEFAULT.transfer_index);
    }
}
