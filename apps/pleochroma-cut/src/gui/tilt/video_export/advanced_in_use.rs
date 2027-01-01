//! What the tilt video section holds that the Simple interface hides.

use crate::settings::model::DEFAULT_TILT_VIDEO_FILENAME_TEMPLATE;

/// What the controls of the tilt video section hold that the Simple interface hides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HiddenTiltVideoSettings<'a> {
    pub color_space_index: i32,
    pub bounce_index: i32,
    pub transfer_index: i32,
    /// The Compute choice uses a coordinator, and one is set up.
    pub uses_coordinator: bool,
    pub filename_template: &'a str,
}

impl HiddenTiltVideoSettings<'static> {
    /// What a fresh install holds.
    pub const DEFAULT: Self = Self {
        color_space_index: 0,
        bounce_index: 2,
        transfer_index: 0,
        uses_coordinator: false,
        filename_template: DEFAULT_TILT_VIDEO_FILENAME_TEMPLATE,
    };
}

impl HiddenTiltVideoSettings<'_> {
    /// Whether a hidden value is off its default and has an effect.
    #[must_use]
    pub fn in_use(&self) -> bool {
        let default = HiddenTiltVideoSettings::DEFAULT;
        let template = self.filename_template.trim();
        self.color_space_index != default.color_space_index
            || self.bounce_index != default.bounce_index
            || (self.uses_coordinator && self.transfer_index != default.transfer_index)
            || !(template.is_empty() || template == default.filename_template)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::model::{ExportTransfer, TiltVideoOutput, exact_bounce_index};

    type Held = HiddenTiltVideoSettings<'static>;

    /// The defaults with one change.
    fn with(change: fn(&mut Held)) -> Held {
        let mut held = HiddenTiltVideoSettings::DEFAULT;
        change(&mut held);
        held
    }

    #[test]
    fn each_hidden_tilt_video_setting_counts_as_in_use() {
        let rows = [
            (with(|_| {}), false),
            (with(|held| held.color_space_index = 1), true),
            (with(|held| held.color_space_index = 2), true),
            (with(|held| held.bounce_index = 0), true),
            (with(|held| held.bounce_index = -1), true),
            (with(|held| held.bounce_index = 2), false),
            (with(|held| held.transfer_index = 1), false),
            (
                with(|held| {
                    held.transfer_index = 1;
                    held.uses_coordinator = true;
                }),
                true,
            ),
            (with(|held| held.uses_coordinator = true), false),
            (with(|held| held.filename_template = "{design}"), true),
            (with(|held| held.filename_template = ""), false),
            (with(|held| held.filename_template = "  "), false),
            (
                with(|held| held.filename_template = DEFAULT_TILT_VIDEO_FILENAME_TEMPLATE),
                false,
            ),
        ];
        for (held, expected) in rows {
            assert_eq!(held.in_use(), expected, "{held:?}");
        }
    }

    #[test]
    fn the_defaults_are_the_stored_ones() {
        let stored = TiltVideoOutput::default();
        let default = HiddenTiltVideoSettings::DEFAULT;
        assert_eq!(default.color_space_index, stored.color_space_index);
        assert_eq!(default.bounce_index, exact_bounce_index(stored.bounces));
        assert_eq!(default.filename_template, stored.filename_template);
        assert_eq!(default.transfer_index, ExportTransfer::default().index());
    }
}
