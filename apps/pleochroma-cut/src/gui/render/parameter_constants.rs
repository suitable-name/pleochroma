//! Publishes the Rust-owned constants of the Render & Output tab to Slint.
//!
//! These are the one bounce ladder, the sample and thumbnail ranges
//! (`SettingsModel.bounce_ladder`, `*_samples_*_exponent`, `preview_*_min/max`) and the Lighting
//! tab's exposure and light elevation ranges. Slint keeps no literal copies once its pickers read
//! these.

use crate::{
    MainWindow, PictureSize, SettingsModel,
    settings::model::{
        BOUNCE_LADDER, EXPORT_SAMPLES_EXPONENT_RANGE, EXPOSURE_RANGE, LIVE_SAMPLES_EXPONENT_RANGE,
        MAX_EXPORT_DIM, MIN_EXPORT_DIM, MIN_VIDEO_DIM, PITCH_RANGE_RAD, PREVIEW_SAMPLES_RANGE,
        PREVIEW_SIZE_RANGE, STILL_SIZES,
    },
};
use slint::{ComponentHandle, ModelRc, VecModel};

fn as_i32(value: u32) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

/// Pushes the constants into `SettingsModel`. Called once, when the window is built.
pub(in crate::gui) fn publish_parameter_constants(ui: &MainWindow) {
    let settings = ui.global::<SettingsModel>();
    let ladder: Vec<i32> = BOUNCE_LADDER.iter().map(|&rung| as_i32(rung)).collect();
    settings.set_bounce_ladder(ModelRc::new(VecModel::from(ladder)));
    let sizes: Vec<PictureSize> = STILL_SIZES
        .iter()
        .map(|&(width, height)| PictureSize {
            width: as_i32(width),
            height: as_i32(height),
        })
        .collect();
    settings.set_still_sizes(ModelRc::new(VecModel::from(sizes)));
    settings.set_live_samples_min_exponent(as_i32(LIVE_SAMPLES_EXPONENT_RANGE.0));
    settings.set_live_samples_max_exponent(as_i32(LIVE_SAMPLES_EXPONENT_RANGE.1));
    settings.set_export_min_dimension(as_i32(MIN_EXPORT_DIM));
    settings.set_export_max_dimension(as_i32(MAX_EXPORT_DIM));
    settings.set_video_min_dimension(as_i32(MIN_VIDEO_DIM));
    settings.set_export_samples_min_exponent(as_i32(EXPORT_SAMPLES_EXPONENT_RANGE.0));
    settings.set_export_samples_max_exponent(as_i32(EXPORT_SAMPLES_EXPONENT_RANGE.1));
    settings.set_preview_samples_min(as_i32(PREVIEW_SAMPLES_RANGE.0));
    settings.set_preview_samples_max(as_i32(PREVIEW_SAMPLES_RANGE.1));
    settings.set_preview_size_min(as_i32(PREVIEW_SIZE_RANGE.0));
    settings.set_preview_size_max(as_i32(PREVIEW_SIZE_RANGE.1));
    settings.set_exposure_min(EXPOSURE_RANGE.0);
    settings.set_exposure_max(EXPOSURE_RANGE.1);
    settings.set_light_elevation_min_deg(PITCH_RANGE_RAD.0.to_degrees());
    settings.set_light_elevation_max_deg(PITCH_RANGE_RAD.1.to_degrees());
}

#[cfg(test)]
mod tests {
    use crate::settings::model::{BOUNCE_LADDER, STILL_SIZES};
    use pleochroma_cut_test_support::app_source;

    /// The numbers of a written Slint list such as `[4, 8, 12]`.
    fn rungs(value: &str) -> Vec<u32> {
        value
            .trim()
            .trim_start_matches('[')
            .trim_end_matches(']')
            .split(',')
            .map(str::trim)
            .filter(|rung| !rung.is_empty())
            .map(|rung| rung.parse().expect("an integer rung"))
            .collect()
    }

    /// Slint's placeholder ladder (what the pickers show before `publish_parameter_constants`
    /// runs, and what the live preview of the .slint files uses) is the Rust ladder.
    #[test]
    fn the_slint_placeholder_ladder_is_the_rust_ladder() {
        let text = pleochroma_cut_test_support::app_source::source("ui/models/settings.slint");
        let tree = pleochroma_rules::SlintTree::new(&text);
        let global = tree
            .blocks()
            .iter()
            .position(|block| block.component.as_deref() == Some("SettingsModel"))
            .expect("settings.slint declares SettingsModel");
        let ladder = tree
            .bindings(global)
            .into_iter()
            .find(|binding| binding.name == "bounce-ladder")
            .expect("SettingsModel writes out the placeholder ladder");
        assert_eq!(rungs(&ladder.value), BOUNCE_LADDER);
        assert_eq!(rungs("[4, 8,\n 12]"), [4, 8, 12]);
    }

    /// The dialogs and the Rust readers take the fixed sizes from one table, and Slint's
    /// placeholder is that table.
    #[test]
    fn the_dialogs_read_the_published_sizes() {
        let settings = app_source::read("ui/models/settings.slint");
        let written = settings
            .lines()
            .find_map(|line| line.split_once("still_sizes:"))
            .expect("settings.slint writes out the placeholder sizes")
            .1;
        let numbers: Vec<u32> = written
            .split(|c: char| !c.is_ascii_digit())
            .filter(|number| !number.is_empty())
            .map(|number| number.parse().expect("a number"))
            .collect();
        let table: Vec<u32> = STILL_SIZES
            .iter()
            .flat_map(|&size| <[u32; 2]>::from(size))
            .collect();
        assert_eq!(numbers, table);

        let dialogs = [
            "ui/components/export_dialog.slint",
            "ui/components/render_jobs/job_edit_dialog.slint",
        ]
        .map(|path| {
            let code: String = app_source::parts(path)
                .iter()
                .map(pleochroma_rules::SourceText::code)
                .collect();
            (path, code)
        });
        for (path, code) in &dialogs {
            assert!(code.contains("SettingsModel.still_sizes"), "{path}");
        }
        let rust = |path: &str| app_source::source(path).without_test_items(&[]);
        let readers = [
            "src/gui/render_jobs/check_set.rs",
            "src/gui/render_jobs/edit/seed.rs",
        ]
        .map(|path| (path, rust(path).code()));
        let summary = "src/gui/render/output_defaults.rs";
        let summary = [(summary, rust(summary).code_and_strings())];
        for (path, text) in dialogs.iter().chain(&readers).chain(&summary) {
            assert!(!text.contains("3840") && !text.contains("2160"), "{path}");
        }
    }
}
