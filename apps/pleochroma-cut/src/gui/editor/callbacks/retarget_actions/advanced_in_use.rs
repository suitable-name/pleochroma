//! The "Some advanced settings are in use" note of the Retarget dialog.
//!
//! Simple mode hides the crown handling (the follow-the-pavilion switch, the fraction of the
//! pavilion's shift the crown follows, and the scale-by-ratio switch) and the Optimize
//! objective, range, effort and keep-the-look switch. A hidden control
//! keeps its value and still applies, so while Simple mode is on the dialog says so when any of
//! them is off the value the dialog opens with ("Switch to Advanced to see them"), instead of
//! leaving an Optimize search or a crown move for a reason nobody can see.
//!
//! The decision is [`HiddenRetargetSettings::in_use`], a pure comparison with the dialog's
//! opening values. The dialog asks for it through the pure callback
//! `RetargetModel.advanced_in_use`, which [`setup_advanced_in_use_callback`] answers. The tests
//! keep the defaults equal to the search's own, and [`HiddenRetargetSettings::put_in`] opens the
//! dialog with the same values.

use crate::{
    HiddenRetargetValues, MainWindow, RetargetModel,
    gui::editor::retarget::search::{DEFAULT_EFFORT_INDEX, DEFAULT_RANGE_INDEX, SearchSettings},
};
use slint::ComponentHandle;

/// The crown fraction below which the field counts as untouched (the slider steps by 5 %, the
/// percent box takes whole numbers).
const CROWN_FRACTION_EPSILON: f32 = 1e-4;

/// The crown's hidden switches: scaled by the ratio of the critical angles instead of following
/// the pavilion, or following one of the older rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct CrownSwitches {
    /// The crown is scaled by the ratio of the critical angles instead.
    pub scale_crown_by_ratio: bool,
    /// The crown follows the pavilion's vertical stretch (the default); off means one of the
    /// older rules is chosen.
    pub follows_pavilion: bool,
}

/// The Optimize search's hidden switches: the keep-the-look penalty and the girdle allowance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct OptimizeSwitches {
    /// The search penalises options that drift from the design's table size and
    /// crown-to-pavilion ratio (the default); off means the cutter switched it off.
    pub keep_look: bool,
    /// The girdle may thicken by up to 10 % to keep its corners (the default); off means the
    /// cutter switched the allowance off.
    pub girdle_allowance: bool,
}

/// What the controls Simple mode hides hold, as the dialog sends them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct HiddenRetargetSettings {
    /// Fraction (0.0 to 1.0) of the pavilion's shift the crown follows.
    pub crown_fraction: f32,
    /// The crown's hidden switches.
    pub crown: CrownSwitches,
    /// Objective combo index.
    pub objective_index: i32,
    /// Range combo index.
    pub range_index: i32,
    /// Effort combo index.
    pub effort_index: i32,
    /// The Optimize search's hidden switches.
    pub optimize: OptimizeSwitches,
}

impl HiddenRetargetSettings {
    /// The values the dialog opens with.
    #[must_use]
    pub(super) fn defaults() -> Self {
        Self {
            crown_fraction: 0.0,
            crown: CrownSwitches {
                scale_crown_by_ratio: false,
                follows_pavilion: true,
            },
            objective_index: i32::try_from(SearchSettings::default().preset.index()).unwrap_or(0),
            range_index: i32::try_from(DEFAULT_RANGE_INDEX).unwrap_or(0),
            effort_index: i32::try_from(DEFAULT_EFFORT_INDEX).unwrap_or(0),
            optimize: OptimizeSwitches {
                keep_look: SearchSettings::default().keep_look,
                girdle_allowance: SearchSettings::default().girdle.is_some(),
            },
        }
    }

    /// Writes the values into the properties of `RetargetModel`. The option lists must be
    /// filled first: a combo box clamps its index to its list.
    pub(super) fn put_in(self, ui: &MainWindow) {
        let model = ui.global::<RetargetModel>();
        super::crown_percent::show_fraction(ui, self.crown_fraction);
        model.set_scale_crown_by_ratio(self.crown.scale_crown_by_ratio);
        model.set_crown_follows_pavilion(self.crown.follows_pavilion);
        model.set_objective_index(self.objective_index);
        model.set_range_index(self.range_index);
        model.set_effort_index(self.effort_index);
        model.set_keep_look(self.optimize.keep_look);
        model.set_girdle_allowance(self.optimize.girdle_allowance);
    }

    /// Whether any hidden setting is off its default.
    #[must_use]
    pub(super) fn in_use(&self) -> bool {
        let default = Self::defaults();
        self.crown_fraction.abs() > CROWN_FRACTION_EPSILON
            || self.crown.scale_crown_by_ratio != default.crown.scale_crown_by_ratio
            || self.crown.follows_pavilion != default.crown.follows_pavilion
            || self.objective_index != default.objective_index
            || self.range_index != default.range_index
            || self.effort_index != default.effort_index
            || self.optimize.keep_look != default.optimize.keep_look
            || self.optimize.girdle_allowance != default.optimize.girdle_allowance
    }
}

impl From<HiddenRetargetValues> for HiddenRetargetSettings {
    fn from(values: HiddenRetargetValues) -> Self {
        Self {
            crown_fraction: values.crown_fraction,
            crown: CrownSwitches {
                scale_crown_by_ratio: values.scale_crown_by_ratio,
                follows_pavilion: values.crown_follows_pavilion,
            },
            objective_index: values.objective_index,
            range_index: values.range_index,
            effort_index: values.effort_index,
            optimize: OptimizeSwitches {
                keep_look: values.keep_look,
                girdle_allowance: values.girdle_allowance,
            },
        }
    }
}

/// Answers `RetargetModel.advanced_in_use`, the pure callback behind the dialog's note.
pub(super) fn setup_advanced_in_use_callback(ui: &MainWindow) {
    ui.global::<RetargetModel>()
        .on_advanced_in_use(|values| HiddenRetargetSettings::from(values).in_use());
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{
        optimize_run::push_options, proposal::setup_retarget_open_callback, tests::diamond_design,
    };
    use crate::gui::editor::{
        callbacks::test_window::TestWindow,
        retarget::search::{EFFORT_CHOICES, RANGE_CHOICES_DEG},
    };
    use pleochroma_cut_core::ObjectivePreset;
    use pleochroma_cut_ui_units::on_ui_thread;
    use slint::Model as _;

    fn default() -> HiddenRetargetSettings {
        HiddenRetargetSettings::defaults()
    }

    /// What the dialog would hand to `advanced_in_use`.
    fn values(ui: &MainWindow) -> HiddenRetargetValues {
        let model = ui.global::<RetargetModel>();
        HiddenRetargetValues {
            crown_fraction: model.get_crown_fraction(),
            scale_crown_by_ratio: model.get_scale_crown_by_ratio(),
            crown_follows_pavilion: model.get_crown_follows_pavilion(),
            objective_index: model.get_objective_index(),
            range_index: model.get_range_index(),
            effort_index: model.get_effort_index(),
            keep_look: model.get_keep_look(),
            girdle_allowance: model.get_girdle_allowance(),
        }
    }

    /// The Slint struct that holds `settings`.
    fn as_values(settings: HiddenRetargetSettings) -> HiddenRetargetValues {
        HiddenRetargetValues {
            crown_fraction: settings.crown_fraction,
            scale_crown_by_ratio: settings.crown.scale_crown_by_ratio,
            crown_follows_pavilion: settings.crown.follows_pavilion,
            objective_index: settings.objective_index,
            range_index: settings.range_index,
            effort_index: settings.effort_index,
            keep_look: settings.optimize.keep_look,
            girdle_allowance: settings.optimize.girdle_allowance,
        }
    }

    #[test]
    fn the_dialog_opens_with_the_values_the_note_compares_with() {
        on_ui_thread(|| {
            let window = TestWindow::on(diamond_design());
            setup_retarget_open_callback(&window.ui, &window.state, &window.render_ctx);
            let model = window.ui.global::<RetargetModel>();
            model.set_crown_fraction(0.25);
            model.set_scale_crown_by_ratio(true);
            model.set_crown_follows_pavilion(false);
            model.set_objective_index(2);
            model.set_range_index(0);
            model.set_effort_index(0);
            model.set_keep_look(false);
            model.set_girdle_allowance(false);
            model.set_objective_description(ObjectivePreset::ALL[2].description().into());

            model.invoke_open();

            assert_eq!(
                HiddenRetargetSettings::from(values(&window.ui)),
                default()
            );
            assert!(!model.invoke_advanced_in_use(values(&window.ui)));
            assert_eq!(
                model.get_objective_description().as_str(),
                ObjectivePreset::ALL[0].description()
            );
        });
    }

    #[test]
    fn the_opening_values_are_not_advanced() {
        assert!(!default().in_use());
    }

    #[test]
    fn every_hidden_setting_off_its_default_counts_as_in_use() {
        let changed = [
            HiddenRetargetSettings {
                crown_fraction: 0.25,
                ..default()
            },
            HiddenRetargetSettings {
                crown: CrownSwitches {
                    scale_crown_by_ratio: true,
                    ..default().crown
                },
                ..default()
            },
            HiddenRetargetSettings {
                crown: CrownSwitches {
                    follows_pavilion: false,
                    ..default().crown
                },
                ..default()
            },
            HiddenRetargetSettings {
                objective_index: default().objective_index + 1,
                ..default()
            },
            HiddenRetargetSettings {
                range_index: default().range_index + 1,
                ..default()
            },
            HiddenRetargetSettings {
                effort_index: default().effort_index + 1,
                ..default()
            },
            HiddenRetargetSettings {
                optimize: OptimizeSwitches {
                    keep_look: false,
                    ..default().optimize
                },
                ..default()
            },
            HiddenRetargetSettings {
                optimize: OptimizeSwitches {
                    girdle_allowance: false,
                    ..default().optimize
                },
                ..default()
            },
        ];
        on_ui_thread(move || {
            let window = TestWindow::on(diamond_design());
            setup_advanced_in_use_callback(&window.ui);
            let model = window.ui.global::<RetargetModel>();
            for settings in changed {
                let sent = as_values(settings);
                assert_eq!(HiddenRetargetSettings::from(sent.clone()), settings);
                assert!(settings.in_use(), "{settings:?}");
                assert!(model.invoke_advanced_in_use(sent), "{settings:?}");
            }
            assert!(!model.invoke_advanced_in_use(as_values(default())));
            let rounding = HiddenRetargetSettings {
                crown_fraction: 1e-6,
                ..default()
            };
            assert!(!model.invoke_advanced_in_use(as_values(rounding)));
        });
    }

    /// A crown fraction of a rounding error is the default, not a setting.
    #[test]
    fn a_crown_fraction_of_zero_within_rounding_is_not_in_use() {
        let settings = HiddenRetargetSettings {
            crown_fraction: 1e-6,
            ..default()
        };
        assert!(!settings.in_use());
    }

    /// The dialog's combo indices name the same choices the search starts from: the default
    /// range and effort indices point at the default settings' own numbers, and the objective
    /// is the first preset.
    #[test]
    fn the_default_indices_name_the_default_search_settings() {
        let settings = SearchSettings::default();
        let range = usize::try_from(default().range_index)
            .ok()
            .and_then(|index| RANGE_CHOICES_DEG.get(index));
        assert_eq!(range, Some(&settings.range_deg));
        let effort = usize::try_from(default().effort_index)
            .ok()
            .and_then(|index| EFFORT_CHOICES.get(index));
        assert_eq!(effort, Some(&settings.evaluations));
        assert_eq!(default().objective_index, 0);
        on_ui_thread(|| {
            let window = TestWindow::on(diamond_design());
            push_options(&window.ui);
            default().put_in(&window.ui);
            let model = window.ui.global::<RetargetModel>();
            let shown = |list: slint::ModelRc<slint::SharedString>, index: i32| {
                usize::try_from(index)
                    .ok()
                    .and_then(|index| list.row_data(index))
                    .expect("an entry at the index")
            };
            assert_eq!(
                shown(model.get_range_options(), model.get_range_index()).as_str(),
                "6 Degrees Either Side"
            );
            assert_eq!(
                shown(model.get_effort_options(), model.get_effort_index()).as_str(),
                "Normal (300 Steps)"
            );
        });
    }
}
