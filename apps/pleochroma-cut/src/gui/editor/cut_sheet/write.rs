//! The "thin callback" half of the cutting-sheet/diagram exports: builds the bytes
//! through `pleochroma_editor::cut_sheet`, then does the plain file-system write
//! that has to live somewhere.

use crate::{gui::editor::native_io::ensure_extension, publish::FinalTarget};
use pleochroma::geometry::meet_solver::SolvedTier;
#[cfg(test)]
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{
    CrystalOrientation, Design,
    native::{DesignMetadata, RiRangeChoice},
};
#[cfg(test)]
use pleochroma_editor::cut_sheet::cutting_sheet_document;
use pleochroma_editor::{
    cut_sheet::{
        SheetDetails, SheetMaterials, cutting_sheet_document_with_default,
        cutting_sheet_pdf_with_default, diagram_export_png,
    },
    ri_range::RiStatement,
};
use std::path::{Path, PathBuf};

/// Which file the cutting-sheet export writes: the extension of the picked file decides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SheetFormat {
    /// The self-contained web page: the template, then the additional information.
    Html,
    /// The PDF: the template on US Letter pages.
    Pdf,
}

impl SheetFormat {
    /// [`Self::Pdf`] for a file ending in `.pdf` (any case), else [`Self::Html`].
    #[must_use]
    pub fn of_path(path: &Path) -> Self {
        let pdf = path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"));
        if pdf { Self::Pdf } else { Self::Html }
    }

    /// The path the export writes for a file picked as `path` by the save dialog of this format.
    ///
    /// For [`Self::Pdf`] a name that does not end in `.pdf` gets `.pdf` appended (a file dialog
    /// that does not add the extension of its only file type), so the PDF item never writes the
    /// HTML page. For [`Self::Html`] a name ending in `.html`, `.htm` or `.pdf` (any case) stays,
    /// so that [`Self::of_path`] lets a name ending in `.pdf` write the PDF; every other name
    /// gets `.html` appended.
    #[must_use]
    pub fn path_for(self, path: PathBuf) -> PathBuf {
        match self {
            Self::Pdf => ensure_extension(path, "pdf"),
            Self::Html => {
                let kept = path.extension().is_some_and(|found| {
                    ["html", "htm", "pdf"]
                        .iter()
                        .any(|kept| found.eq_ignore_ascii_case(kept))
                });
                if kept {
                    path
                } else {
                    ensure_extension(path, "html")
                }
            }
        }
    }
}

/// Builds the cutting sheet of `design` and `solved` and writes it to `dest` as HTML.
///
/// The page uses [`SheetDetails::from_design`] for the header. If the stone does not close
/// or the concave tools cannot be resolved, a notice explains why the views are missing.
///
/// Only tests write a sheet without the open design's file details; the Export callback goes
/// through [`write_cutting_sheet_with`]. `custom` feeds the sheet's material resolution (the
/// "RI range" line and the catalogue's refractive indices); no recorded specific gravities are
/// passed, so a custom material without a baked specific gravity prints no carat estimate.
///
/// # Errors
///
/// The reason the sheet could not be built or written, ready to show as a toast.
#[cfg(test)]
pub fn write_cutting_sheet_html(
    design: &Design,
    solved: &[SolvedTier],
    dest: &Path,
    custom: &[GemMaterial],
) -> Result<(), String> {
    let materials = SheetMaterials {
        custom,
        specific_gravity: &[],
    };
    let html = cutting_sheet_document(design, solved, materials).map_err(|e| e.to_string())?;
    FinalTarget::observe(dest.to_path_buf(), false)
        .map_err(|error| error.to_string())?
        .write(html.as_bytes())
}

/// The header details the cutting sheet of `design` prints.
///
/// They are the file's own words ([`SheetDetails::from_metadata`]) and the "RI range" row of the
/// design's RI range choice:
///
/// - Off: the row prints the design's own index, with no range.
/// - From File and Type (`Designer`): the range as stated, whatever `estimate` is.
/// - Pleochroma estimate: `estimate`, the traced range of the design as it is when the sheet is
///   written. With `None` (the cutter exported without the range, or no range was found) the row
///   prints no range. The estimate is never read from the file: it is not stored as a number.
#[must_use]
pub fn sheet_details(
    design: &Design,
    metadata: &DesignMetadata,
    date_text: &str,
    estimate: Option<RiStatement>,
) -> SheetDetails {
    let mut details = SheetDetails::from_metadata(design, metadata, date_text);
    if metadata.ri_range_choice() == RiRangeChoice::Estimate {
        details.ri_range = estimate;
    }
    details
}

/// Builds the cutting sheet with explicit header `details` (the open design's title,
/// designer, shape and notes, and the export date) and writes it to `dest`: as a PDF when
/// `dest` ends in `.pdf` ([`SheetFormat::of_path`]), else as the HTML page.
/// A successful PDF write returns a notice if the font lacked any characters.
///
/// The save dialog belongs to `native_io` (`native_io::pick_file`), so this function needs no
/// `EditorState` or UI and may run on a background thread. The write blocks; keep it off the
/// UI thread.
///
/// `materials` resolves the sheet's refractive index, orientation and carat estimate.
///
/// `stored_default` is the stored default orientation of the design's custom material, read from
/// its library row (`None` for a built-in or a material that stores none).
///
/// # Errors
///
/// Reports the cause of a write, solve, reconstruction, drawing or font failure.
/// If the stone does not close or the concave tools cannot be resolved, PDF export
/// returns the reason and the HTML page shows it in place of the views.
pub(in crate::gui::editor) fn write_cutting_sheet_with(
    design: &Design,
    solved: &[SolvedTier],
    target: &FinalTarget,
    materials: SheetMaterials<'_>,
    stored_default: Option<CrystalOrientation>,
    details: &SheetDetails,
) -> Result<Option<String>, String> {
    match SheetFormat::of_path(target.path()) {
        SheetFormat::Html => {
            let html = cutting_sheet_document_with_default(
                design,
                solved,
                materials,
                stored_default,
                details,
            )
            .map_err(|error| error.to_string())?;
            target.write(html.as_bytes())?;
            Ok(None)
        }
        SheetFormat::Pdf => {
            let pdf =
                cutting_sheet_pdf_with_default(design, solved, materials, stored_default, details)
                    .map_err(|error| error.to_string())?;
            target.write(&pdf.bytes)?;
            Ok(pdf.notice())
        }
    }
}

/// The "thin callback" half of the standalone diagram export: the 2D diagram alone,
/// at print resolution (`pleochroma_editor::cut_sheet::diagram_export_png`),
/// written to `dest`.
///
/// The save-as file-picker is handled by `native_io`, not by this function --
/// see [`write_cutting_sheet_with`]'s own doc comment.
///
/// # Errors
///
/// Reports why the solve, reconstruction, drawing, PNG encoding, provenance update
/// or file write failed. If the stone does not close or the concave tools cannot be
/// resolved, export stops before writing the file.
pub(in crate::gui::editor) fn write_diagram_png_to(
    design: &Design,
    solved: &[SolvedTier],
    target: &FinalTarget,
) -> Result<(), String> {
    let mut png_bytes = diagram_export_png(design, solved)?;
    if let Some(notice) = super::super::loading::recovery_notice(design) {
        add_png_provenance(&mut png_bytes, &notice.sentence())?;
    }
    target.write(&png_bytes)
}

// Insert an uncompressed UTF-8 PNG text chunk immediately before IEND.
fn add_png_provenance(png: &mut Vec<u8>, notice: &str) -> Result<(), String> {
    const TEXT: &[u8] = b"iTXtDescription\0\0\0\0\0";
    const END: &[u8] = b"\0\0\0\0IEND\xaeB\x60\x82";
    if !png.ends_with(END) {
        return Err("The PNG writer did not produce a complete image.".to_owned());
    }
    let size = u32::try_from(TEXT.len() - 4 + notice.len()).map_err(|error| error.to_string())?;
    let crc = TEXT
        .iter()
        .copied()
        .chain(notice.bytes())
        .fold(u32::MAX, |crc, byte| {
            (0..8).fold(crc ^ u32::from(byte), |crc, _| {
                (crc >> 1) ^ if crc & 1 == 0 { 0 } else { 0xedb8_8320 }
            })
        });
    let end = png.len() - END.len();
    png.truncate(end);
    png.extend_from_slice(&size.to_be_bytes());
    png.extend_from_slice(TEXT);
    png.extend_from_slice(notice.as_bytes());
    png.extend_from_slice(&(!crc).to_be_bytes());
    png.extend_from_slice(END);
    Ok(())
}

#[cfg(test)]
pub fn write_diagram_png(
    design: &Design,
    solved: &[SolvedTier],
    dest: &Path,
) -> Result<(), String> {
    let target = FinalTarget::observe(dest.to_path_buf(), false)
        .map_err(|error| error.to_string())?;
    write_diagram_png_to(design, solved, &target)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_cut_core::{ConstraintTier, PreformSpec, ScheduleMeta};
    use pleochroma_editor::ri_range::RiSource;

    #[test]
    fn a_recovery_png_retains_its_warning_and_remains_readable() {
        use image::{DynamicImage, ImageFormat};
        let pixels = DynamicImage::new_rgba8(1, 1);
        let mut bytes = std::io::Cursor::new(Vec::new());
        pixels
            .write_to(&mut bytes, ImageFormat::Png)
            .expect("encode test image");
        let mut bytes = bytes.into_inner();
        let notice = crate::gui::editor::loading::RecoveryNotice::DerivedMasts.sentence();
        add_png_provenance(&mut bytes, &notice).expect("record provenance");
        assert!(
            bytes
                .windows(notice.len())
                .any(|part| part == notice.as_bytes())
        );
        assert!(image::load_from_memory_with_format(&bytes, ImageFormat::Png).is_ok());
    }

    fn round_brilliant() -> Design {
        Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        )
    }

    #[test]
    fn an_exported_diagram_carries_a_text_chunk_only_for_a_recovered_design() {
        const CHUNK: &[u8] = b"iTXtDescription";
        let folder = tempfile::tempdir().expect("export folder");
        let mut design = round_brilliant();
        let solved = design.solve().expect("the round brilliant solves");
        let written = |design: &Design, name: &str| {
            let path = folder.path().join(name);
            write_diagram_png(design, &solved, &path).expect("write the diagram");
            std::fs::read(path).expect("read the diagram")
        };
        let plain = written(&design, "plain.png");
        assert!(!plain.windows(CHUNK.len()).any(|part| part == CHUNK));
        design
            .meta
            .headers
            .push("RECONSTRUCTED -- original masts unavailable".to_owned());
        let recovered = written(&design, "recovered.png");
        assert!(recovered.windows(CHUNK.len()).any(|part| part == CHUNK));
    }

    fn metadata_with(choice: RiRangeChoice) -> DesignMetadata {
        let mut metadata = DesignMetadata::default();
        metadata.set_ri_range_choice(choice);
        metadata
    }

    fn traced() -> RiStatement {
        RiStatement {
            low: 1.63,
            high: None,
            source: RiSource::Estimate,
        }
    }

    #[test]
    fn the_estimate_is_stated_on_the_sheet_only_when_the_design_chose_it() {
        let design = round_brilliant();
        let details = sheet_details(
            &design,
            &metadata_with(RiRangeChoice::Estimate),
            "May 2026",
            Some(traced()),
        );
        assert_eq!(details.ri_range, Some(traced()));
        assert_eq!(details.date_text, "May 2026");

        // Off: the traced range is ignored and the row stays the design's own index.
        let off = sheet_details(
            &design,
            &metadata_with(RiRangeChoice::Off),
            "May 2026",
            Some(traced()),
        );
        assert_eq!(off.ri_range, None);
    }

    #[test]
    fn a_cancelled_or_missing_estimate_writes_the_sheet_without_the_range() {
        let details = sheet_details(
            &round_brilliant(),
            &metadata_with(RiRangeChoice::Estimate),
            "",
            None,
        );
        assert_eq!(details.ri_range, None);
    }

    #[test]
    fn a_designers_range_is_printed_as_stated_and_never_replaced_by_the_estimate() {
        let stated = RiRangeChoice::Designer {
            low: 1.7,
            high: Some(2.15),
        };
        let details = sheet_details(
            &round_brilliant(),
            &metadata_with(stated),
            "",
            Some(traced()),
        );
        let statement = details.ri_range.expect("the stated range");
        assert_eq!(statement.source, RiSource::Designer);
        assert!((statement.low - 1.7).abs() < 1e-9);
        assert!((statement.high.expect("a high end") - 2.15).abs() < 1e-9);
    }

    #[test]
    fn the_pdf_item_always_writes_a_pdf_name() {
        for (picked, written) in [
            ("sheet", "sheet.pdf"),
            ("sheet.pdf", "sheet.pdf"),
            ("s.PDF", "s.PDF"),
            ("sheet.html", "sheet.html.pdf"),
        ] {
            let path = SheetFormat::Pdf.path_for(PathBuf::from(picked));
            assert_eq!(path, PathBuf::from(written), "{picked}");
            assert_eq!(SheetFormat::of_path(&path), SheetFormat::Pdf, "{picked}");
        }
        // The HTML item keeps a name that says HTML or PDF and adds `.html` to every other.
        for (picked, written, format) in [
            ("sheet", "sheet.html", SheetFormat::Html),
            ("ring v1.5", "ring v1.5.html", SheetFormat::Html),
            ("sheet.html", "sheet.html", SheetFormat::Html),
            ("sheet.HTM", "sheet.HTM", SheetFormat::Html),
            ("sheet.pdf", "sheet.pdf", SheetFormat::Pdf),
            ("sheet.PDF", "sheet.PDF", SheetFormat::Pdf),
        ] {
            let path = SheetFormat::Html.path_for(PathBuf::from(picked));
            assert_eq!(path, PathBuf::from(written), "{picked}");
            assert_eq!(SheetFormat::of_path(&path), format, "{picked}");
        }
    }

    #[test]
    fn the_extension_picks_the_sheet_format() {
        for (name, format) in [
            ("sheet.pdf", SheetFormat::Pdf),
            ("sheet.PDF", SheetFormat::Pdf),
            ("sheet.html", SheetFormat::Html),
            ("sheet.htm", SheetFormat::Html),
            ("sheet", SheetFormat::Html),
        ] {
            assert_eq!(SheetFormat::of_path(&PathBuf::from(name)), format, "{name}");
        }
    }
}
