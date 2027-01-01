//! The texts of `settings.toml` a harness starts the app with.

/// An existing install: Advanced interface, tour done, the question about new versions answered
/// with no.
pub const EXISTING_INSTALL: &str = "[settings]\n\n[settings.update_check]\nenabled = false\n";

pub mod optical_export;

macro_rules! small_still_seed {
    ($width:literal, $height:literal) => {
        /// The optical lesson's small picture still holds the full diagnostic legend.
        pub const SMALL_STILL_SIZE: [u32; 2] = [$width, $height];
        /// The custom still size installed for the optical lesson.
        pub const SMALL_STILL: &str = concat!(
            "[settings.output.still]\nsize_preset = 2\ncustom_width = ",
            stringify!($width), "\ncustom_height = ", stringify!($height), "\n",
        );
    };
}

small_still_seed!(192, 160);

/// `text` with one more table at its end.
#[must_use]
pub fn with_table(text: &str, table: &str) -> String {
    format!("{}\n\n{}\n", text.trim_end(), table.trim_end())
}

#[cfg(test)]
mod tests {
    use super::{EXISTING_INSTALL, SMALL_STILL, SMALL_STILL_SIZE, with_table};
    use pleochroma::renderer::optical_overlay::OpticalPresentation;
    use pleochroma_editor::optical_view::legend::{check_legend_fits, legend_minimum_size};
    use crate::settings::model::{SettingsFile, StillOutput};

    fn read(text: &str) -> SettingsFile {
        toml::from_str(text).expect("the seed is a settings file")
    }

    #[test]
    fn the_small_export_is_what_the_dialog_opens_with() {
        let seeded = read(&with_table(EXISTING_INSTALL, SMALL_STILL)).settings;
        assert_eq!(seeded.update_check.enabled, Some(false));
        let still = seeded.output.sanitised().still;
        let [width, height] = SMALL_STILL_SIZE;
        assert_eq!(
            still,
            StillOutput {
                size_preset: 2,
                custom_width: width,
                custom_height: height,
                ..StillOutput::default()
            }
        );

        assert_eq!(still.picture_size(), (width, height));
        let plain = read(EXISTING_INSTALL).settings;
        assert_eq!(plain.update_check.enabled, Some(false));
        let still = plain.output.sanitised().still;
        assert_ne!(still.picture_size(), (width, height));
    }

    #[test]
    fn the_optical_lesson_still_holds_the_measured_legend() {
        let still = read(&with_table(EXISTING_INSTALL, SMALL_STILL)).settings.output.sanitised().still;
        let (width, height) = still.picture_size();
        let style = OpticalPresentation {
            layers: super::optical_export::LESSON_LAYERS,
            ..OpticalPresentation::default()
        };
        let size = [width, height];
        let [needed_width, needed_height] = legend_minimum_size(size, style).expect("measure lesson legend");
        assert!(width >= needed_width && height >= needed_height);
        assert_eq!(check_legend_fits(size, style), Ok(()));
        assert_eq!(check_legend_fits(size, OpticalPresentation {
            layers: [true; 4],
            map_mode: true,
            scintillation: true,
            ..style
        }), Ok(()));
        let square = [128, 128];
        let [needed_width, needed_height] = legend_minimum_size(square, style).expect("measure old legend");
        assert!(needed_width > square[0]);
        assert_eq!(check_legend_fits(square, style).unwrap_err(), format!(
            "The picture of 128 x 128 pixels is too small for the Optical Diagnostics legend, \
             which needs at least {needed_width} x {needed_height}. Choose a larger size or leave the diagnostics out."
        ));
    }

    #[test]
    fn a_table_is_added_behind_the_text() {
        for (text, table) in [("[a]\nx = 1\n", "[b]\ny = 2\n"), ("[a]\nx = 1", "[b]\ny = 2")] {
            assert_eq!(with_table(text, table), "[a]\nx = 1\n\n[b]\ny = 2\n");
        }
    }
}
