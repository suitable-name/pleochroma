//! The Design settings panel's "Some advanced settings are in use" note
//! (`ui/models/design_settings.slint`, `DesignSettingsModel`).
//!
//! The Simple interface hides the extra header lines, the footnotes, the index offset, the
//! printed proportions and the symmetry Mirror switch. A hidden field keeps
//! its value and still applies, so while Simple is on the panel says so when one of them is off
//! its default ("Switch to Advanced to see them") instead of leaving a stone priced, saved or
//! mirrored for a reason nobody can see. The symmetry order itself is not counted: every design
//! has one, so it would make the note show on every design.
//!
//! The decision is [`HiddenDesignSettings::in_use`], a pure function of the fields' texts. The
//! panel asks for it through the pure callback `DesignSettingsModel.advanced_in_use`, which
//! [`setup_design_settings_model`] answers.

use crate::{DesignSettingsModel, HiddenDesignValues, MainWindow};
use pleochroma_editor::{loading::eval_number, words::short_number};
use slint::ComponentHandle;

/// What the controls the Simple interface hides hold, as the panel sends them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct HiddenDesignSettings<'a> {
    /// The Extra Header Lines field.
    pub extra_headers: &'a str,
    /// The Footnotes field.
    pub footnotes: &'a str,
    /// The index offset field, in teeth of the index wheel: zero is the default.
    pub index_offset: &'a str,
    /// The five Printed Proportions fields, joined: blank means none typed.
    pub printed: &'a str,
    /// The symmetry Mirror switch.
    pub mirror: bool,
}

/// Whether a text field holds anything but blanks.
fn typed(text: &str) -> bool {
    !text.trim().is_empty()
}

/// Whether the index offset text is anything but a zero offset. Text that is no number counts
/// as typed (the field does not accept it, but it is not the default either).
fn index_offset_set(text: &str) -> bool {
    if !typed(text) {
        return false;
    }
    eval_number(text, None).map_or(true, |teeth| teeth.abs() > 1e-12)
}

/// Whether the Preform tab's hidden values are off their defaults: a Y offset other than zero,
/// or a specific gravity typed over the material's own.
fn preform_in_use(y_offset: &str, specific_gravity: &str) -> bool {
    index_offset_set(y_offset) || typed(specific_gravity)
}

/// Whether the refractive index override holds anything.
fn index_override_in_use(text: &str) -> bool {
    typed(text)
}

/// The real angle in degrees of an index offset (in teeth) on a gear: `360 * offset / teeth`, as
/// short text (`"11.25"`, at most four decimals, none when whole). Empty when either text is no
/// number, the offset is not finite, or the gear has no teeth: the summary then shows no angle.
pub(super) fn offset_degrees_text(offset: &str, teeth: &str) -> String {
    let (Ok(offset), Ok(teeth)) = (eval_number(offset, None), eval_number(teeth, None)) else {
        return String::new();
    };
    let teeth = teeth.abs();
    if !offset.is_finite() || !teeth.is_finite() || teeth < 0.5 {
        return String::new();
    }
    short_number(360.0 * offset / teeth, 4)
}

impl HiddenDesignSettings<'_> {
    /// Whether any hidden setting is off its default.
    pub(super) fn in_use(&self) -> bool {
        typed(self.extra_headers)
            || typed(self.footnotes)
            || index_offset_set(self.index_offset)
            || typed(self.printed)
            || self.mirror
    }
}

/// Answers `DesignSettingsModel.advanced_in_use`, the pure callback behind the panel's note.
/// Called once from `setup_editor_callbacks`.
pub(in crate::gui::editor) fn setup_design_settings_model(ui: &MainWindow) {
    ui.global::<DesignSettingsModel>()
        .on_advanced_in_use(|values: HiddenDesignValues| {
            HiddenDesignSettings {
                extra_headers: &values.extra_headers,
                footnotes: &values.footnotes,
                index_offset: &values.index_offset,
                printed: &values.printed,
                mirror: values.mirror,
            }
            .in_use()
        });
    ui.global::<DesignSettingsModel>()
        .on_preform_in_use(|y_offset, gravity| preform_in_use(&y_offset, &gravity));
    ui.global::<DesignSettingsModel>()
        .on_index_override_in_use(|text| index_override_in_use(&text));
    ui.global::<DesignSettingsModel>()
        .on_gear_offset_degrees(|offset, teeth| offset_degrees_text(&offset, &teeth).into());
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_cut_ui_units::on_ui_thread;

    /// A fresh design: every hidden field blank or zero, Mirror off.
    const DEFAULT: HiddenDesignSettings<'static> = HiddenDesignSettings {
        extra_headers: "",
        footnotes: "",
        index_offset: "0",
        printed: "",
        mirror: false,
    };

    #[test]
    fn the_summary_shows_the_real_angle_of_the_offset_not_the_teeth() {
        assert_eq!(offset_degrees_text("3", "96"), "11.25");
        assert_eq!(offset_degrees_text("0", "96"), "0");
        assert_eq!(offset_degrees_text("24", "96"), "90");
        assert_eq!(offset_degrees_text("-3", "96"), "-11.25");
        assert_eq!(offset_degrees_text("1.5", " 72 "), "7.5");
        assert_eq!(offset_degrees_text("-0", "96"), "0");
        assert_eq!(offset_degrees_text("-0.00001", "96"), "0");
    }

    #[test]
    fn the_summary_shows_no_angle_without_a_usable_gear_or_offset() {
        for (offset, teeth) in [
            ("x", "96"),
            ("", "96"),
            ("3", "x"),
            ("3", ""),
            ("3", "0"),
            ("3", "0.4"),
            ("1e999", "96"),
        ] {
            assert_eq!(offset_degrees_text(offset, teeth), "", "{offset:?} {teeth:?}");
        }
        assert_eq!(offset_degrees_text("3", "0.5"), "2160");
    }

    #[test]
    fn a_fresh_design_has_no_advanced_settings_in_use() {
        assert!(!DEFAULT.in_use());
    }

    #[test]
    fn blank_and_spaces_count_as_not_typed() {
        let blanks = HiddenDesignSettings {
            extra_headers: "\t",
            footnotes: " ",
            index_offset: "",
            printed: "   ",
            ..DEFAULT
        };
        assert!(!blanks.in_use());
    }

    #[test]
    fn every_hidden_setting_off_its_default_counts_as_in_use() {
        // No `..`: a new field does not compile until it has its case here.
        let HiddenDesignSettings {
            extra_headers: _,
            footnotes: _,
            index_offset: _,
            printed: _,
            mirror: _,
        } = DEFAULT;
        assert!(!DEFAULT.in_use());
        let changed = [
            HiddenDesignSettings {
                extra_headers: "Cut by A",
                ..DEFAULT
            },
            HiddenDesignSettings {
                footnotes: "Use a 3000 lap",
                ..DEFAULT
            },
            HiddenDesignSettings {
                index_offset: "7.5",
                ..DEFAULT
            },
            HiddenDesignSettings {
                printed: "0.62",
                ..DEFAULT
            },
            HiddenDesignSettings {
                mirror: true,
                ..DEFAULT
            },
        ];
        for settings in changed {
            assert!(settings.in_use(), "{settings:?}");
        }
    }

    #[test]
    fn a_zero_index_offset_is_the_default_however_it_is_written() {
        for zero in ["0", "0.0", " 0 ", "-0", "1-1", "0*5"] {
            let settings = HiddenDesignSettings {
                index_offset: zero,
                ..DEFAULT
            };
            assert!(!settings.in_use(), "{zero:?}");
        }
    }

    #[test]
    fn an_index_offset_that_is_no_number_counts_as_typed() {
        let settings = HiddenDesignSettings {
            index_offset: "abc",
            ..DEFAULT
        };
        assert!(settings.in_use());
    }

    #[test]
    fn the_sheet_gets_its_answer_from_the_rule() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            setup_design_settings_model(&ui);
            let model = ui.global::<DesignSettingsModel>();
            let default = || HiddenDesignValues {
                index_offset: "0".into(),
                ..Default::default()
            };
            assert!(!model.invoke_advanced_in_use(default()));
            let changed = [
                HiddenDesignValues {
                    extra_headers: "Cut by A".into(),
                    ..default()
                },
                HiddenDesignValues {
                    footnotes: "Use a 3000 lap".into(),
                    ..default()
                },
                HiddenDesignValues {
                    index_offset: "7.5".into(),
                    ..default()
                },
                HiddenDesignValues {
                    printed: "0.62".into(),
                    ..default()
                },
                HiddenDesignValues {
                    mirror: true,
                    ..default()
                },
            ];
            for values in changed {
                assert!(model.invoke_advanced_in_use(values.clone()), "{values:?}");
            }
            assert!(!model.invoke_advanced_in_use(HiddenDesignValues::default()));
        });
    }

    /// A zero Y offset in any spelling and a blank specific gravity are the defaults.
    #[test]
    fn the_preform_note_counts_an_offset_and_a_specific_gravity() {
        for (offset, gravity, used) in [
            ("0", "", false),
            ("", "", false),
            ("0.00", " ", false),
            ("-0", "", false),
            ("0.2", "", true),
            ("abc", "", true),
            ("0", "2.65", true),
        ] {
            assert_eq!(preform_in_use(offset, gravity), used, "{offset:?} {gravity:?}");
        }
    }

    #[test]
    fn any_text_overrides_the_refractive_index() {
        for (text, used) in [
            ("", false),
            (" ", false),
            ("1.76", true),
            ("0", true),
            ("abc", true),
        ] {
            assert_eq!(index_override_in_use(text), used, "{text:?}");
        }
    }

    #[test]
    fn a_negative_or_calculated_index_offset_is_in_use() {
        for angle in ["-3", "90/4", "0.001"] {
            let settings = HiddenDesignSettings {
                index_offset: angle,
                ..DEFAULT
            };
            assert!(settings.in_use(), "{angle:?}");
        }
    }
}
