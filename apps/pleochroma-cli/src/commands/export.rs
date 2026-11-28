//! `export`: the design as `.asc` cutting instructions, a `.psdd` file, a Gem Cut Studio
//! file or the cutting sheet as a web page or a PDF.
//!
//! Every format is written from the same solve the other commands use, so a design that does
//! not solve and close is refused (exit 2) and nothing is written. The contents of each format
//! are the ones the editor writes:
//!
//! - `asc`: `pleochroma_formats::asc::to_asc_string` on the editor's export schedule (effective
//!   refractive index, solved masts, concave footnotes), with the CRLF line ends `GemCAD` writes.
//! - `psdd` (alias `pleochroma`): the file the design was opened from, with the design
//!   swapped in (see [`Loaded::design_text`]).
//! - `gcs`: `pleochroma_formats::gcs::to_gcs_string_with_frosting` on the `asc` schedule,
//!   with the design's frosted tiers and facets (experimental, as in the editor).
//! - `html`: `pleochroma_editor::cut_sheet::cutting_sheet_document_with_default`: the cutting
//!   instructions in the standard template (the four views as line drawings), then the shaded
//!   renderings, masts and carat estimate. Headed by the file's own title, designer, shape and
//!   notes (else the `.asc` header lines), and the `--date` text.
//! - `pdf`: `pleochroma_editor::cut_sheet::cutting_sheet_pdf_with_default`: the same template as a
//!   PDF on US Letter pages, the only binary format.
//!
//! The desktop editor also stamps the library entry a design came from into the footnotes of an
//! exported `.asc` or `.gcs`, and marks a schedule rebuilt from an angle table; a command line
//! has no such entry and no such table, so the CLI leaves both out.

use super::open;
use crate::{
    args::{ExportArgs, ExportFormat},
    load::Loaded,
    materials::Catalogue,
    outcome::{CliError, CommandResult, Outcome},
    stone::analyze,
};
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::Design;
use pleochroma_editor::cut_sheet::{
    cutting_sheet_document_with_default, cutting_sheet_pdf_with_default,
};
use pleochroma_formats::{
    asc::{AscSchedule, to_asc_string},
    gcs::to_gcs_string_with_frosting,
};

/// The schedule `.asc` and `.gcs` are written from: the effective refractive index (custom
/// materials taken into account), the solved masts, and the concave tiers as footnotes. The
/// desktop's Export builds the same schedule.
///
/// # Errors
///
/// [`CliError::design`] naming `kind` when the solved tiers do not match the design.
fn export_schedule(
    design: &Design,
    solved: &[SolvedTier],
    catalogue: &Catalogue,
    kind: &str,
) -> Result<AscSchedule, CliError> {
    let mut schedule = design
        .try_to_asc_schedule_from_solved_with(solved, catalogue.custom())
        .map_err(|error| CliError::design(format!("cannot write the design as {kind}: {error}")))?;
    design.append_concave_footnotes(&mut schedule);
    Ok(schedule)
}

/// What `export` writes: text for every format but `pdf`, bytes for it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Exported {
    /// A text format.
    Text(String),
    /// A binary format (the PDF sheet).
    Bytes(Vec<u8>),
}

/// The contents of `loaded` in `format`. `date_text` is what the html and pdf sheets print
/// beside the designer (empty prints no date); no other format reads it.
///
/// # Errors
///
/// [`CliError::design`] when the design is not a usable stone, or the format's writer refuses
/// it (a header or footnote it cannot hold, planes that do not enclose a stone).
fn export_contents(
    loaded: &Loaded,
    catalogue: &Catalogue,
    format: ExportFormat,
    date_text: &str,
) -> Result<Exported, CliError> {
    let design = &loaded.design;
    let analysis = analyze(design);
    let solved = analysis.require_stone(design)?;
    match format {
        ExportFormat::Asc => {
            let schedule = export_schedule(design, solved, catalogue, ".asc")?;
            to_asc_string(&schedule)
                .map(Exported::Text)
                .map_err(|error| {
                    CliError::design(format!("cannot write the design as .asc: {error}"))
                })
        }
        ExportFormat::Psdd => loaded.design_text(design, catalogue).map(Exported::Text),
        ExportFormat::Gcs => {
            let schedule = export_schedule(design, solved, catalogue, ".gcs")?;
            to_gcs_string_with_frosting(&schedule, &design.gcs_frosting_spec())
                .map(Exported::Text)
                .map_err(|error| {
                    CliError::design(format!("cannot write the design as .gcs: {error}"))
                })
        }
        // The library material's stored default axis rides along, so a custom material's default
        // prints the sheet's Orientation block as the desktop's sheet does.
        ExportFormat::Html => cutting_sheet_document_with_default(
            design,
            solved,
            catalogue.custom(),
            catalogue.stored_default(design),
            &loaded.sheet_details(date_text),
        )
        .map(Exported::Text)
        .map_err(|error| CliError::design(format!("cannot write the design as .html: {error}"))),
        ExportFormat::Pdf => cutting_sheet_pdf_with_default(
            design,
            solved,
            catalogue.custom(),
            catalogue.stored_default(design),
            &loaded.sheet_details(date_text),
        )
        .map(Exported::Bytes)
        .map_err(|error| CliError::design(format!("cannot write the design as .pdf: {error}"))),
    }
}

/// Runs `export` on an opened design.
///
/// # Errors
///
/// See [`export_contents`].
fn execute(loaded: &Loaded, catalogue: &Catalogue, args: &ExportArgs) -> CommandResult {
    let exported = export_contents(
        loaded,
        catalogue,
        args.format,
        args.date.as_deref().unwrap_or_default(),
    )?;
    let outcome = Outcome::default();
    Ok(match exported {
        Exported::Text(text) => outcome.with_file(args.out.clone(), text),
        Exported::Bytes(bytes) => outcome.with_binary_file(args.out.clone(), bytes),
    })
}

/// Runs `export`.
///
/// # Errors
///
/// [`CliError`] when the design cannot be opened or is not a usable stone, or the format's
/// writer refuses it.
pub fn run(args: &ExportArgs) -> CommandResult {
    let (loaded, catalogue) = open(&args.design, args.db.as_deref())?;
    execute(&loaded, &catalogue, args)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        load::from_bytes,
        outcome::{EXIT_DESIGN, EXIT_OK, EXIT_USAGE},
        testing,
    };
    use pleochroma_cut_core::{Design, Edit, PreformSpec, ScheduleMeta, TierFrosting};
    use pleochroma_formats::{
        asc::AscTier,
        gcs::{gcs_to_asc_schedule, parse_gcs, to_gcs_string},
    };

    fn loaded() -> Loaded {
        Loaded::in_memory(testing::template(), "round.psdd")
    }

    /// The contents of a text format.
    fn export_text(
        loaded: &Loaded,
        catalogue: &Catalogue,
        format: ExportFormat,
        date_text: &str,
    ) -> Result<String, CliError> {
        match export_contents(loaded, catalogue, format, date_text)? {
            Exported::Text(text) => Ok(text),
            Exported::Bytes(_) => panic!("{format:?} is a binary format"),
        }
    }

    fn text_in(format: ExportFormat) -> String {
        export_text(&loaded(), &Catalogue::default(), format, "").expect("exports")
    }

    fn pdf_bytes() -> Vec<u8> {
        match export_contents(&loaded(), &Catalogue::default(), ExportFormat::Pdf, "")
            .expect("exports")
        {
            Exported::Bytes(bytes) => bytes,
            Exported::Text(_) => panic!("the PDF is bytes"),
        }
    }

    #[test]
    fn asc_text_opens_again_with_the_same_number_of_tiers() {
        let text = text_in(ExportFormat::Asc);
        let again = from_bytes("round.asc", text.as_bytes()).expect("the exported .asc opens");
        assert_eq!(again.design.tiers.len(), testing::template().tiers.len());
    }

    /// The desktop's Export builds the schedule with `to_asc_schedule_with`, adds the concave
    /// footnotes and writes it with `to_asc_string` (`native_io/export.rs`,
    /// `schedule_file_text_with_frosting`),
    /// which ends every line with CRLF as `GemCAD` does. The CLI's `.asc` must be those bytes.
    #[test]
    fn asc_text_is_what_the_editors_export_writes() {
        let design = testing::template();
        let mut schedule = design.to_asc_schedule_with(&[]).expect("the design solves");
        design.append_concave_footnotes(&mut schedule);
        let editor = to_asc_string(&schedule).expect("the editor's schedule is writable");
        let text = text_in(ExportFormat::Asc);
        assert_eq!(text, editor);
        assert!(text.contains("\r\n"), "CRLF line ends");
        assert!(
            !text.replace("\r\n", "").contains('\n'),
            "no bare line feed"
        );
    }

    #[test]
    fn design_text_opens_again_as_the_same_design() {
        let text = text_in(ExportFormat::Psdd);
        let again = from_bytes("round.psdd", text.as_bytes()).expect("opens");
        assert_eq!(
            testing::shape(&again.design),
            testing::shape(&testing::template())
        );
    }

    #[test]
    fn gcs_text_is_a_gem_cut_studio_file_that_opens_again() {
        let text = text_in(ExportFormat::Gcs);
        assert!(
            text.starts_with("<GemCutStudio"),
            "{}",
            &text[..text.len().min(60)]
        );
        let again = from_bytes("round.gcs", text.as_bytes()).expect("the exported .gcs opens");
        assert_ne!(again.design.tiers.len(), 0);
    }

    /// The `.gcs` the command writes states the design's frosting, as the editor's export does,
    /// and a polished design's text is exactly the plain writer's.
    #[test]
    fn gcs_text_states_the_frosting_and_a_polished_design_is_unchanged() {
        let design = testing::template();
        let analysis = analyze(&design);
        let solved = analysis
            .require_stone(&design)
            .expect("the template is a stone");
        let schedule = export_schedule(&design, solved, &Catalogue::default(), ".gcs")
            .expect("the template has a schedule");
        let polished = text_in(ExportFormat::Gcs);
        assert_eq!(polished, to_gcs_string(&schedule).expect("writable"));
        assert!(
            !polished.contains("frosting=\""),
            "a polished design says none"
        );

        let mut frosted = testing::template();
        frosted
            .apply_edit(Edit::SetTierFrosting {
                index: 0,
                frosting: Some(TierFrosting::Tier),
            })
            .expect("the tier exists");
        let text = export_text(
            &Loaded::in_memory(frosted, "frosted.psdd"),
            &Catalogue::default(),
            ExportFormat::Gcs,
            "",
        )
        .expect("exports");
        assert!(text.contains("frosting=\""), "the frosted tier is written");
    }

    /// The index positions of a tier modulo the gear, sorted: tooth 0 and tooth `gear` are the
    /// same position, and a tier with no index sits at tooth 0.
    fn positions(tier: &AscTier, gear: f64) -> Vec<f64> {
        let mut found: Vec<f64> = if tier.indices.is_empty() {
            vec![0.0]
        } else {
            tier.indices
                .iter()
                .map(|index| {
                    let place = index.rem_euclid(gear);
                    if gear - place < 1e-6 { 0.0 } else { place }
                })
                .collect()
        };
        found.sort_by(f64::total_cmp);
        found
    }

    /// What the writer is given is what the reader gets back: every tier keeps its angle (the
    /// girdle may change side, `.gcs` puts it on the pavilion), its name and its index
    /// positions, and the header values survive. The geometry and the depths are Gem Cut
    /// Studio's own normalised frame, so they are not compared here.
    #[test]
    fn the_gcs_file_reads_back_to_the_schedule_it_was_written_from() {
        let design = testing::template();
        let analysis = analyze(&design);
        let solved = analysis
            .require_stone(&design)
            .expect("the template is a stone");
        let schedule = export_schedule(&design, solved, &Catalogue::default(), ".gcs")
            .expect("the template has a schedule");
        let text = to_gcs_string(&schedule).expect("the schedule is writable");
        let again = gcs_to_asc_schedule(&parse_gcs(&text).expect("the writer's output parses"));
        assert_eq!(again.tiers.len(), schedule.tiers.len());
        assert_eq!(again.gear_teeth, schedule.gear_teeth.abs());
        assert!((again.refractive_index - schedule.refractive_index).abs() < 1e-9);
        assert_eq!(again.headers.first(), schedule.headers.first());
        let gear = f64::from(schedule.gear_teeth.abs());
        for (k, (back, was)) in again.tiers.iter().zip(&schedule.tiers).enumerate() {
            let girdle = was.angle_deg.abs() == 90.0;
            assert!(
                (back.angle_deg - was.angle_deg).abs() < 1e-6 || girdle,
                "tier {k} ({}): angle {} came back as {}",
                was.name,
                was.angle_deg,
                back.angle_deg
            );
            if was.angle_deg == 0.0 {
                assert_eq!(
                    back.angle_deg.is_sign_negative(),
                    was.angle_deg.is_sign_negative(),
                    "tier {k} ({}): a table is +0, a culet -0",
                    was.name
                );
            }
            assert_eq!(back.name, was.name, "tier {k}");
            let (after, before) = (positions(back, gear), positions(was, gear));
            assert_eq!(after.len(), before.len(), "tier {k} ({})", was.name);
            assert!(
                after.iter().zip(&before).all(|(a, b)| (a - b).abs() < 1e-4),
                "tier {k} ({}): index positions {before:?} came back as {after:?}",
                was.name
            );
        }
    }

    #[test]
    fn html_text_is_the_cutting_sheet() {
        let text = text_in(ExportFormat::Html);
        assert!(
            text.to_ascii_lowercase().contains("<html"),
            "{}",
            &text[..text.len().min(60)]
        );
    }

    /// A custom library material's stored default axis (even "tilt 0") prints the sheet's
    /// Orientation block; the same material with no stored default prints none.
    #[test]
    fn the_html_sheet_prints_the_orientation_of_a_stored_default_axis() {
        use crate::materials::named_selection;
        use pleochroma_vault::model::material::CustomMaterialRow;

        let row = |tilt: Option<f32>, azimuth: Option<f32>| CustomMaterialRow {
            name: "Blue Fan".to_string(),
            refractive_index: 1.76,
            dispersion: 0.02,
            // A uniaxial material: the Orientation block is only printed for a material that
            // has a crystal axis (an isotropic one prints none, stored default or not).
            birefringence: -0.008,
            absorption_rgb: [0.0, 0.0, 0.0],
            crystal_system: Some("Trigonal".to_string()),
            optical_character: Some("UniaxialNegative".to_string()),
            biaxial_delta_beta_alpha: None,
            per_axis_dispersion_json: None,
            specific_gravity: None,
            color_recipe_json: None,
            dispersion_model_json: None,
            absorption_bands_json: None,
            c_axis_tilt_deg: tilt,
            c_axis_azimuth_deg: azimuth,
            c_axis_second_azimuth_deg: None,
            inclusion_families_json: None,
            structure_json: None,
            gem_data_json: None,
        };
        let mut design = testing::template();
        design.material = named_selection(&design.material, "Blue Fan");
        let loaded = Loaded::in_memory(design, "fan.psdd");
        let sheet = |catalogue: &Catalogue| {
            export_text(&loaded, catalogue, ExportFormat::Html, "").expect("exports")
        };

        let stored = sheet(&Catalogue::from_rows(&[row(Some(0.0), Some(0.0))], None));
        assert!(stored.contains("<h2>Orientation</h2>"), "{stored}");
        let unset = sheet(&Catalogue::from_rows(&[row(None, None)], None));
        assert!(!unset.contains("<h2>Orientation</h2>"), "{unset}");
    }

    /// The date is text the caller gives: none leaves the template's date cell blank (so the
    /// output never depends on a clock), and the given text is printed there.
    #[test]
    fn the_html_sheet_prints_the_given_date_and_no_other() {
        let without = text_in(ExportFormat::Html);
        assert!(
            without.contains("<p class=\"date\">&nbsp;</p>"),
            "{without}"
        );
        let with = export_text(
            &loaded(),
            &Catalogue::default(),
            ExportFormat::Html,
            "October 2026",
        )
        .expect("exports");
        assert!(
            with.contains("<p class=\"date\">October 2026</p>"),
            "{with}"
        );
    }

    #[test]
    fn the_same_export_is_the_same_text_every_time() {
        for format in [ExportFormat::Asc, ExportFormat::Gcs, ExportFormat::Html] {
            assert_eq!(text_in(format), text_in(format), "{format:?}");
        }
        assert_eq!(pdf_bytes(), pdf_bytes(), "the PDF has no date and no ID");
    }

    /// `--format pdf` writes the cutting sheet as a PDF: the template with the design's own
    /// sections, in bytes.
    #[test]
    fn pdf_bytes_are_the_cutting_sheet() {
        let bytes = pdf_bytes();
        assert!(bytes.starts_with(b"%PDF-"));
        let has = |needle: &[u8]| bytes.windows(needle.len()).any(|window| window == needle);
        assert!(has(b"(Pavilion)"));
        assert!(has(b"(Crown)"));
    }

    #[test]
    fn a_design_that_is_not_a_stone_is_refused_in_every_format() {
        let empty = Design::new(
            PreformSpec::block(2.0, 1.0, 4.0),
            ScheduleMeta::standard_round_brilliant(),
            Vec::new(),
        );
        let loaded = Loaded::in_memory(empty, "empty.psdd");
        for format in [
            ExportFormat::Asc,
            ExportFormat::Psdd,
            ExportFormat::Gcs,
            ExportFormat::Html,
            ExportFormat::Pdf,
        ] {
            let error =
                export_contents(&loaded, &Catalogue::default(), format, "").expect_err("no stone");
            assert_eq!(error.code, EXIT_DESIGN, "{format:?}: {}", error.message);
        }
    }

    /// An `--out` file ending in `.pdf` picks the PDF and writes its bytes as they are.
    #[test]
    fn end_to_end_a_pdf_file_is_written_as_bytes() {
        let input = testing::write_design("export-e2e-pdf.psdd", &testing::template());
        let target = testing::temp_path("export-e2e.pdf")
            .to_string_lossy()
            .into_owned();
        let outcome = testing::run(&["export", &input, "--out", &target]);
        assert_eq!(outcome.exit, EXIT_OK, "{}", outcome.stderr);
        assert_eq!(outcome.files.len(), 1);
        let file = &outcome.files[0];
        assert!(file.contents().starts_with(b"%PDF-"));
        assert_eq!(file.text, "", "a binary file has no text");
    }

    #[test]
    fn end_to_end_export_writes_one_file_and_prints_nothing() {
        let input = testing::write_design("export-e2e.psdd", &testing::template());
        let target = testing::temp_path("export-e2e.asc")
            .to_string_lossy()
            .into_owned();
        let outcome = testing::run(&["export", &input, "--format", "asc", "--out", &target]);
        assert_eq!(outcome.exit, EXIT_OK, "{}", outcome.stderr);
        assert_eq!(outcome.stdout, "");
        assert_eq!(outcome.files.len(), 1);
        assert!(testing::file_text(&outcome, &target).is_some_and(|text| !text.is_empty()));
    }

    #[test]
    fn end_to_end_the_format_follows_the_file_extension_when_none_is_given() {
        let input = testing::write_design("export-e2e-ext.psdd", &testing::template());
        let target = testing::temp_path("export-e2e-ext.html")
            .to_string_lossy()
            .into_owned();
        let outcome = testing::run(&["export", &input, "--out", &target]);
        assert_eq!(outcome.exit, EXIT_OK, "{}", outcome.stderr);
        let text = testing::file_text(&outcome, &target).expect("written");
        assert!(text.to_ascii_lowercase().contains("<html"));
    }

    #[test]
    fn end_to_end_an_unknown_extension_without_a_format_is_a_usage_error() {
        let input = testing::write_design("export-e2e-bad.psdd", &testing::template());
        let target = testing::temp_path("export-e2e-bad.dat")
            .to_string_lossy()
            .into_owned();
        let outcome = testing::run(&["export", &input, "--out", &target]);
        assert_eq!(outcome.exit, EXIT_USAGE, "{}", outcome.stderr);
        assert_eq!(outcome.files.len(), 0);
    }
}
