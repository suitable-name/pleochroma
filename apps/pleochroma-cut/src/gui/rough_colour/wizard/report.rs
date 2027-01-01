//! "Export report": a Markdown file and PNG pictures in a folder the cutter picks. The content is
//! built here from the fit result; the pictures are rasters made by the window.

use super::{
    compare::{chip_rows, lovo_rows, model_rows, predicted_heading, view_name, warning_rows},
    flow::commit_point,
    raster::{Rgba, to_png},
    zone_rows::zone_rows,
};
use crate::publish::StagedFolder;
use pleochroma::optics::zoning::ZonedAbsorption;
use pleochroma_cut_core::rough_plan::colour_fit::solve::ColourFit;
use std::{
    fmt::Write as _,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

/// What the report says.
pub struct ReportInput<'a> {
    /// The rough's name.
    pub rough_name: &'a str,
    /// The rig's name, `None` when the fit does not say.
    pub rig_name: Option<&'a str>,
    /// The names of every view of the rig, by its number; the report lists only those the fit
    /// used.
    pub view_names: &'a [String],
    /// The fit.
    pub fit: &'a ColourFit,
    /// The zone geometry that was fitted.
    pub zoned: &'a ZonedAbsorption,
    /// Notes about the masks, one line each.
    pub mask_notes: &'a [String],
    /// A date line, supplied by the caller (the report itself reads no clock).
    pub date: &'a str,
    /// The views (by rig view index) whose three pictures are written with the report. Only
    /// these are linked; a restored fit has none.
    pub picture_views: &'a [usize],
    /// The settings of the fit, one line each: the surface, the panel, the edge band.
    pub setup_lines: &'a [String],
}

/// A picture of the report.
pub struct ReportImage {
    /// The file name in the folder.
    pub file_name: String,
    /// The picture.
    pub image: Rgba,
}

/// The name of the Markdown file.
pub const REPORT_FILE: &str = "rough-color-report.md";

/// A file-name-safe piece of `text`: letters and digits kept, the rest becomes `-`.
#[must_use]
pub fn slug(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        "view".to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// The file name of a view's picture: `"photo-3-x-upper.png"`.
#[must_use]
pub fn image_file_name(kind: &str, view: usize, view_name: &str) -> String {
    format!("{kind}-{}-{}.png", view + 1, slug(view_name))
}

/// The report as Markdown.
#[must_use]
pub fn markdown(input: &ReportInput<'_>) -> String {
    let fit = input.fit;
    let mut out = String::new();
    // Writing to a `String` cannot fail, so the `fmt::Result`s are discarded.
    let _ = writeln!(out, "# Rough Color Report: {}\n", input.rough_name);
    let _ = writeln!(out, "{}\n", input.date);
    out.push_str("## Setup\n\n");
    let _ = writeln!(
        out,
        "- Rig: {}",
        input.rig_name.unwrap_or("not stored with the plan")
    );
    let fitted: Vec<String> = fit
        .chosen_fit()
        .view_ids
        .iter()
        .map(|&view| view_name(input.view_names, view))
        .collect();
    let _ = writeln!(out, "- Fitted views: {}", fitted.join(", "));
    for line in input.setup_lines {
        let _ = writeln!(out, "- {line}");
    }
    let _ = writeln!(out, "- Zones: {}", fit.n_zones);
    let _ = writeln!(
        out,
        "- Residual: rms {:.2} sigma, structure score {:.2}",
        fit.residual_rms, fit.structured_score
    );
    if let Some(roughness) = &fit.roughness {
        let _ = writeln!(
            out,
            "- Surface roughness (GGX alpha): {:.3}",
            roughness.roughness
        );
    }
    out.push('\n');
    if !input.mask_notes.is_empty() {
        out.push_str("## Masks\n\n");
        for note in input.mask_notes {
            let _ = writeln!(out, "- {note}");
        }
        out.push('\n');
    }
    out.push_str("## Zones\n\n");
    for row in zone_rows(input.zoned) {
        let _ = writeln!(out, "- {}: {}", row.title, row.summary);
    }
    out.push('\n');
    out.push_str("## Models\n\n");
    for row in model_rows(&fit.comparison) {
        let _ = writeln!(out, "- {}", row.text);
    }
    out.push('\n');
    if let Some(lovo) = &fit.lovo {
        out.push_str("## Leave One View Out\n\n");
        for row in lovo_rows(lovo, input.view_names) {
            let _ = writeln!(out, "- {}", row.text);
        }
        out.push('\n');
    }
    let _ = writeln!(out, "## {}\n", predicted_heading(fit));
    out.push_str("| Color | Lab and Uncertainty | sRGB |\n|---|---|---|\n");
    for chip in chip_rows(fit) {
        let _ = writeln!(
            out,
            "| {} | {} | #{:02x}{:02x}{:02x} |",
            chip.label,
            chip.text.replace('\u{b1}', "+/-"),
            chip.srgb[0],
            chip.srgb[1],
            chip.srgb[2]
        );
    }
    out.push('\n');
    let warnings = warning_rows(fit);
    if !warnings.is_empty() {
        out.push_str("## Warnings\n\n");
        for row in warnings {
            let _ = writeln!(out, "- {}", row.text);
        }
        out.push('\n');
    }
    out.push_str("## Pictures\n\n");
    if input.picture_views.is_empty() {
        out.push_str("No pictures were written with this report.\n");
    }
    for (i, name) in input.view_names.iter().enumerate() {
        if !input.picture_views.contains(&i) {
            continue;
        }
        let _ = writeln!(
            out,
            "### {name}\n\n![photo]({}) ![render]({}) ![difference]({})\n",
            image_file_name("photo", i, name),
            image_file_name("render", i, name),
            image_file_name("difference", i, name)
        );
    }
    out
}

/// The folder name of a report inside the chosen folder.
pub const REPORT_FOLDER: &str = "rough-color-report";

/// Writes the Markdown and the pictures as a new report folder inside `folder`.
///
/// The folder is created if missing and the files written are returned. The new report is the
/// first of `rough-color-report`, `rough-color-report-2` and on that is not taken; it is written
/// into a staged folder of its own and put in place in one step, so a failure leaves nothing half
/// written and an earlier report is never touched.
///
/// The write stops when `cancel` is raised. Publishing the staged folder is the commit point:
/// raised before it, nothing is published and the stage goes; raised after it, the report is
/// complete and is reported as written.
///
/// # Errors
///
/// A sentence naming the file that failed, or "Cancelled.".
pub fn write_report(
    folder: &Path,
    markdown: &str,
    images: &[ReportImage],
    cancel: &AtomicBool,
) -> Result<Vec<PathBuf>, String> {
    commit_point(cancel)?;
    let stage = crate::publish::stage_folder_in(folder)
        .map_err(|e| format!("Could not create {}: {e}", folder.display()))?;
    let names = write_into(stage.path(), markdown, images, cancel)?;
    let target = publish_next(stage, folder, cancel)?;
    Ok(names.into_iter().map(|name| target.join(name)).collect())
}

/// Puts the finished stage in place under the first report name that is not taken.
fn publish_next(
    stage: StagedFolder,
    folder: &Path,
    cancel: &AtomicBool,
) -> Result<PathBuf, String> {
    commit_point(cancel)?;
    let mut stage = stage;
    let mut number = 1_u64;
    loop {
        let name = if number == 1 {
            REPORT_FOLDER.to_owned()
        } else {
            format!("{REPORT_FOLDER}-{number}")
        };
        let target = folder.join(name);
        match stage.publish_new(&target) {
            Ok(()) => return Ok(target),
            Err(error) => {
                let (error, unused) = error.into_parts();
                if error.kind() != std::io::ErrorKind::AlreadyExists {
                    return Err(crate::publish::write_failed_sentence(&target, &error));
                }
                stage = unused;
                number += 1;
            }
        }
    }
}

/// Writes the files into `dir` and returns their names. `cancel` is checked before every
/// picture, not only at the publishing rename.
fn write_into(
    dir: &Path,
    markdown: &str,
    images: &[ReportImage],
    cancel: &AtomicBool,
) -> Result<Vec<String>, String> {
    let mut names = Vec::with_capacity(images.len() + 1);
    for picture in images {
        commit_point(cancel)?;
        let bytes = to_png(&picture.image)?;
        let path = dir.join(&picture.file_name);
        std::fs::write(&path, bytes)
            .map_err(|e| crate::publish::write_failed_sentence(&path, &e))?;
        names.push(picture.file_name.clone());
    }
    let path = dir.join(REPORT_FILE);
    std::fs::write(&path, markdown).map_err(|e| crate::publish::write_failed_sentence(&path, &e))?;
    names.push(REPORT_FILE.to_owned());
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::{super::compare::fixtures::sample_fit, super::flow::setup_lines, *};
    use pleochroma::optics::{absorption::AbsorptionTensor, zoning::ZoneAbsorption};
    use pleochroma_cut_core::rough_plan::colour_fit::solve::{FitSetupRecord, FitSurface};

    fn input<'a>(
        fit: &'a ColourFit,
        zoned: &'a ZonedAbsorption,
        names: &'a [String],
        notes: &'a [String],
    ) -> ReportInput<'a> {
        ReportInput {
            rough_name: "Tourmaline 1",
            rig_name: Some("Eight views"),
            view_names: names,
            fit,
            zoned,
            mask_notes: notes,
            date: "2026-10-09",
            picture_views: &[0, 1],
            setup_lines: &[],
        }
    }

    /// The fit-time settings are stated in the Setup section.
    #[test]
    fn the_setup_section_states_the_settings_of_the_fit() {
        let fit = sample_fit();
        let zoned = ZonedAbsorption::new(ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(
            Vec::new(),
        )));
        let settings = FitSetupRecord {
            rough_name: String::new(),
            rig_name: String::new(),
            view_names: Vec::new(),
            mask_notes: Vec::new(),
            surface: FitSurface::Frosted { alpha: 0.25 },
            panel_setback_mm: 30.0,
            panel_size_mm: 80.0,
            edge_band_px: 3,
            coverage_notes: Vec::new(),
        };
        let lines = setup_lines(&settings);
        let mut report = input(&fit, &zoned, &[], &[]);
        report.setup_lines = &lines;
        let text = markdown(&report);
        for needle in [
            "- Surface: frosted, GGX alpha 0.250",
            "- Backlight panel: 80.0 mm wide, 30.0 mm behind the stone",
            "- Edge band: 3 px",
        ] {
            assert!(text.contains(needle), "missing {needle:?} in\n{text}");
        }
    }

    /// The partial-spectral-range note of the calibration is printed in the saved report's Setup
    /// section; complete spectra add no such line.
    #[test]
    fn the_report_states_the_calibrations_coverage_notes() {
        let fit = sample_fit();
        let zoned = ZonedAbsorption::new(ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(
            Vec::new(),
        )));
        let note = "Filter short: its spectrum covers only 450 to 650 nm; outside that range the end values were assumed, which the calibration cannot test.";
        let mut settings = FitSetupRecord {
            rough_name: String::new(),
            rig_name: String::new(),
            view_names: Vec::new(),
            mask_notes: Vec::new(),
            surface: FitSurface::Polished,
            panel_setback_mm: 30.0,
            panel_size_mm: 80.0,
            edge_band_px: 3,
            coverage_notes: vec![note.to_owned()],
        };
        let lines = setup_lines(&settings);
        let mut report = input(&fit, &zoned, &[], &[]);
        report.setup_lines = &lines;
        assert!(markdown(&report).contains(&format!("- {note}")));

        settings.coverage_notes.clear();
        let lines = setup_lines(&settings);
        report.setup_lines = &lines;
        assert!(!markdown(&report).contains("its spectrum covers only"));
    }

    #[test]
    fn the_markdown_has_every_section_and_the_numbers() {
        let fit = sample_fit();
        let zoned = ZonedAbsorption::new(ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(
            Vec::new(),
        )));
        let names = vec!["+X upper".to_owned(), "-X lower".to_owned()];
        let notes = vec!["+X upper: 12 % of the pixels are masked".to_owned()];
        let text = markdown(&input(&fit, &zoned, &names, &notes));
        for needle in [
            "# Rough Color Report: Tourmaline 1",
            "## Setup",
            "- Rig: Eight views",
            "## Masks",
            "## Zones",
            "- Base Zone:",
            "## Models",
            "## Leave One View Out",
            "+X upper: predicted from the other views",
            "## Predicted Colors (Reference 7 mm and 12 mm)",
            "| Base Zone, 7 mm, A |",
            "+/- 1.8 dE",
            "## Warnings",
            "The fit did not converge.",
            "![photo](photo-1-x-upper.png)",
            "![difference](difference-2-x-lower.png)",
        ] {
            assert!(text.contains(needle), "missing {needle:?} in\n{text}");
        }
        assert!(!text.contains("GemRay"));
    }

    #[test]
    fn the_report_of_a_restored_fit_names_what_is_not_stored() {
        let fit = sample_fit();
        let zoned = ZonedAbsorption::new(ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(
            Vec::new(),
        )));
        let mut report = input(&fit, &zoned, &[], &[]);
        report.rig_name = None;
        assert!(markdown(&report).contains("- Rig: not stored with the plan\n"));
        report.rig_name = Some("Eight views");
        assert!(markdown(&report).contains("- Rig: Eight views\n"));
    }

    #[test]
    fn the_setup_section_names_only_the_fitted_views() {
        let zoned = ZonedAbsorption::new(ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(
            Vec::new(),
        )));
        let names = vec!["A".to_owned(), "B".to_owned(), "C".to_owned()];
        for (view_ids, line) in [
            (vec![0, 1], "- Fitted views: A, B\n"),
            (vec![2, 0], "- Fitted views: C, A\n"),
            (vec![0, 4], "- Fitted views: A, View 5\n"),
            (vec![], "- Fitted views: \n"),
        ] {
            let mut fit = sample_fit();
            fit.fits[0].view_ids = view_ids;
            let text = markdown(&input(&fit, &zoned, &names, &[]));
            assert!(text.contains(line), "missing {line:?} in\n{text}");
            assert!(!text.contains("- Views:"), "{text}");
        }
    }

    #[test]
    fn slugs_and_picture_names() {
        assert_eq!(slug("+X upper"), "x-upper");
        assert_eq!(slug("***"), "view");
        assert_eq!(slug("A  b/c"), "a-b-c");
        assert_eq!(
            image_file_name("render", 2, "-Y lower"),
            "render-3-y-lower.png"
        );
    }

    /// A cancelled export publishes nothing and leaves no staging
    /// folder; the same call without the flag publishes.
    #[test]
    fn a_cancelled_export_publishes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let raised = AtomicBool::new(true);
        assert_eq!(
            write_report(dir.path(), "x\n", &[], &raised),
            Err("Cancelled.".to_owned())
        );
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
        let clear = AtomicBool::new(false);
        assert!(write_report(dir.path(), "x\n", &[], &clear).is_ok());
        assert!(dir.path().join(REPORT_FOLDER).join(REPORT_FILE).is_file());
    }

    /// The cancel flag is checked before every picture inside the worker, not only at the
    /// publishing rename: nothing is written once it is raised.
    #[test]
    fn a_cancel_reaches_into_the_picture_writing() {
        let dir = tempfile::tempdir().unwrap();
        let images = vec![ReportImage {
            file_name: "photo-1-a.png".to_owned(),
            image: Rgba::filled(2, 2, [1, 2, 3, 255]),
        }];
        let raised = AtomicBool::new(true);
        assert_eq!(
            write_into(dir.path(), "x\n", &images, &raised),
            Err("Cancelled.".to_owned())
        );
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn the_report_is_written_to_a_folder() {
        let dir = tempfile::tempdir().unwrap();
        let images = vec![ReportImage {
            file_name: "photo-1-a.png".to_owned(),
            image: Rgba::filled(2, 2, [1, 2, 3, 255]),
        }];
        let clear = AtomicBool::new(false);
        let written = write_report(dir.path(), "# hello\n", &images, &clear).unwrap();
        assert_eq!(written.len(), 2);
        let report = dir.path().join(REPORT_FOLDER);
        assert_eq!(
            std::fs::read_to_string(report.join(REPORT_FILE)).unwrap(),
            "# hello\n"
        );
        let png = std::fs::read(report.join("photo-1-a.png")).unwrap();
        assert_eq!(&png[..4], b"\x89PNG");
        let bad = vec![ReportImage {
            file_name: "x.png".to_owned(),
            image: Rgba::filled(0, 0, [0; 4]),
        }];
        let empty = tempfile::tempdir().unwrap();
        assert!(write_report(empty.path(), "x", &bad, &clear).is_err());
        assert_eq!(std::fs::read_dir(empty.path()).unwrap().count(), 0);
    }

    #[test]
    fn two_exports_into_one_folder_do_not_touch_each_other() {
        let dir = tempfile::tempdir().unwrap();
        let first = crate::publish::stage_folder_in(dir.path()).unwrap();
        std::fs::write(first.path().join("a.txt"), "a").unwrap();
        let clear = AtomicBool::new(false);

        let written = write_report(dir.path(), "x\n", &[], &clear).unwrap();
        assert_eq!(
            written,
            vec![dir.path().join(REPORT_FOLDER).join(REPORT_FILE)]
        );
        assert!(first.path().join("a.txt").is_file());
        let raised = AtomicBool::new(true);
        assert!(write_report(dir.path(), "x\n", &[], &raised).is_err());
        assert!(first.path().join("a.txt").is_file());

        let target = publish_next(first, dir.path(), &clear).unwrap();
        let second = format!("{REPORT_FOLDER}-2");
        assert_eq!(target, dir.path().join(&second));
        assert!(target.join("a.txt").is_file());
        assert_eq!(entries(dir.path()), [REPORT_FOLDER.to_owned(), second]);
    }

    /// The names in `folder`, sorted.
    fn entries(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(folder)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn the_next_free_number_is_taken_and_a_late_cancel_counts() {
        let clear = AtomicBool::new(false);

        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(REPORT_FOLDER), "a file").unwrap();
        let second = dir.path().join(format!("{REPORT_FOLDER}-2"));
        std::fs::create_dir(&second).unwrap();
        let stage = crate::publish::stage_folder_in(dir.path()).unwrap();
        let target = publish_next(stage, dir.path(), &clear).unwrap();
        assert_eq!(target, dir.path().join(format!("{REPORT_FOLDER}-3")));
        assert_eq!(
            std::fs::read_to_string(dir.path().join(REPORT_FOLDER)).unwrap(),
            "a file"
        );
        assert_eq!(std::fs::read_dir(&second).unwrap().count(), 0);

        let dir = tempfile::tempdir().unwrap();
        let stage = crate::publish::stage_folder_in(dir.path()).unwrap();
        let raised = AtomicBool::new(true);
        assert_eq!(
            publish_next(stage, dir.path(), &raised),
            Err("Cancelled.".to_owned())
        );
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);

        let dir = tempfile::tempdir().unwrap();
        let stage = crate::publish::stage_folder_in(dir.path()).unwrap();
        std::fs::remove_dir_all(dir.path()).unwrap();
        let error = publish_next(stage, dir.path(), &clear).unwrap_err();
        assert!(error.starts_with("Could not write "), "{error}");
    }

    #[test]
    fn a_report_in_a_used_folder_is_a_new_folder_and_a_failure_leaves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        check_used_folder(dir.path());

        let other = tempfile::tempdir().unwrap();
        {
            let _links = pleochroma_net::atomic_write::refuse_hard_links_in(other.path());
            check_used_folder(other.path());
        }

        let fresh = dir.path().join("new");
        let clear = AtomicBool::new(false);
        assert!(write_report(&fresh, "x", &[], &clear).is_ok());
        assert!(fresh.join(REPORT_FOLDER).join(REPORT_FILE).is_file());

        std::fs::write(dir.path().join("f.txt"), "f").unwrap();
        let under_a_file = dir.path().join("f.txt").join("sub");
        let error = write_report(&under_a_file, "x", &[], &clear).unwrap_err();
        assert!(error.starts_with("Could not create "), "{error}");
    }

    /// Two reports and a failed third into the empty folder `folder`.
    fn check_used_folder(folder: &Path) {
        let one = vec![ReportImage {
            file_name: "photo-1-a.png".to_owned(),
            image: Rgba::filled(2, 2, [1, 2, 3, 255]),
        }];
        let clear = AtomicBool::new(false);
        let first = write_report(folder, "first\n", &one, &clear).unwrap();
        assert!(first[0].starts_with(folder.join(REPORT_FOLDER)));
        let second = write_report(folder, "second\n", &[], &clear).unwrap();
        let second_folder = folder.join(format!("{REPORT_FOLDER}-2"));
        assert_eq!(second, vec![second_folder.join(REPORT_FILE)]);
        // The old stone photo is not in the new report's folder.
        assert!(!second_folder.join("photo-1-a.png").exists());
        assert_eq!(
            std::fs::read_to_string(folder.join(REPORT_FOLDER).join(REPORT_FILE)).unwrap(),
            "first\n"
        );

        let bad = vec![ReportImage {
            file_name: "x.png".to_owned(),
            image: Rgba::filled(0, 0, [0; 4]),
        }];
        assert!(write_report(folder, "third\n", &bad, &clear).is_err());
        assert!(!folder.join(format!("{REPORT_FOLDER}-3")).exists());
        assert_eq!(
            entries(folder),
            vec![REPORT_FOLDER.to_owned(), format!("{REPORT_FOLDER}-2")],
            "no staging folder is left behind"
        );
    }

    #[test]
    fn the_heading_and_the_rows_name_the_exact_width_of_the_fit() {
        let zoned = ZonedAbsorption::new(ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(
            Vec::new(),
        )));
        for size in ["6.5", "7.4", "12.5"] {
            let mut fit = sample_fit();
            fit.fits[0].predictions[0].size_mm = size.parse().unwrap();
            let text = markdown(&input(&fit, &zoned, &[], &[]));
            for needle in [
                format!("## Predicted Colors (Reference 7 mm and {size} mm)"),
                format!("| Zone 1, {size} mm, A |"),
            ] {
                assert!(text.contains(&needle), "missing {needle:?} in\n{text}");
            }
        }
    }

    /// The Markdown links only the pictures that are written; a report
    /// without pictures (a restored fit) links none.
    #[test]
    fn the_markdown_links_only_the_written_pictures() {
        let fit = sample_fit();
        let zoned = ZonedAbsorption::new(ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(
            Vec::new(),
        )));
        let names = vec!["+X upper".to_owned(), "-X lower".to_owned()];
        let mut report = input(&fit, &zoned, &names, &[]);
        report.picture_views = &[1];
        let text = markdown(&report);
        assert!(!text.contains("photo-1-x-upper.png"), "{text}");
        assert!(text.contains("![photo](photo-2-x-lower.png)"));
        report.picture_views = &[];
        let text = markdown(&report);
        assert!(!text.contains("![photo]"), "{text}");
        assert!(text.contains("No pictures were written"));
    }
}
