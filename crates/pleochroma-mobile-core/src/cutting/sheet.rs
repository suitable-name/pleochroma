//! The printable cutting sheet and the diagram picture, as bytes.
//!
//! Building either takes a moment (the sheet renders four views, the picture is drawn at
//! print resolution), so [`sheet_job`] first copies what is needed out of the state; the
//! returned [`SheetJob`] is `Send` and does the work on any thread.

use pleochroma::{geometry::meet_solver::SolvedTier, optics::materials::GemMaterial};
use pleochroma_cut_core::{
    CrystalOrientation, Design, rough_plan::saved::naming::civil_from_unix_seconds,
};
use pleochroma_editor::{
    cut_sheet::{
        SheetDetails, SheetMaterials, cutting_sheet_document_with_default,
        cutting_sheet_pdf_with_default, diagram_export_png, month_year_text,
    },
    embedded_material::normalize_export_material,
};
use std::sync::Arc;

use super::{CutError, NotSolved, SheetPdf, plan};
use crate::{app_state::AppState, design_props::material_default_orientation, document};

/// Everything the cutting sheet and the diagram picture are drawn from, copied out of the
/// app state.
#[derive(Debug, Clone)]
pub struct SheetJob {
    design: Design,
    pub(super) solved: Vec<SolvedTier>,
    custom: Vec<GemMaterial>,
    /// The recorded specific gravities of the custom materials, for the carat estimate.
    specific_gravity: Vec<(String, f64)>,
    /// The custom material's stored default Crystal Axis. The Orientation block prints for it
    /// even at a tilt of 0.
    stored_default: Option<CrystalOrientation>,
    details: SheetDetails,
}

impl SheetJob {
    /// The sheet's title (the design's title).
    #[must_use]
    pub fn title(&self) -> &str {
        &self.details.title
    }

    /// The self-contained cutting sheet HTML. If the stone does not close or the concave
    /// tools cannot be resolved, the page explains why in place of the views.
    ///
    /// # Errors
    /// Reports an unusable solve, interrupted flat reconstruction, or a failure to
    /// prepare the fonts, draw the views or encode the pictures.
    pub fn html(&self) -> Result<String, String> {
        cutting_sheet_document_with_default(
            &self.design,
            &self.solved,
            SheetMaterials {
                custom: &self.custom,
                specific_gravity: &self.specific_gravity,
            },
            self.stored_default,
            &self.details,
        )
        .map_err(|error| error.to_string())
    }

    /// The standard template on US Letter pages, with a notice if the PDF fonts
    /// cannot print every character.
    ///
    /// # Errors
    /// Reports the cause of a solve, reconstruction, drawing or font failure.
    /// The PDF requires a closed stone with every concave tool resolved.
    pub fn pdf(&self) -> Result<SheetPdf, String> {
        cutting_sheet_pdf_with_default(
            &self.design,
            &self.solved,
            SheetMaterials {
                custom: &self.custom,
                specific_gravity: &self.specific_gravity,
            },
            self.stored_default,
            &self.details,
        )
        .map_err(|error| error.to_string())
    }

    /// The diagram picture at print resolution, PNG-encoded.
    ///
    /// # Errors
    /// Reports why the solve, reconstruction, drawing or PNG encoding failed.
    /// An open stone or an unresolved concave tool prevents export.
    pub fn diagram_png(&self) -> Result<Vec<u8>, String> {
        diagram_export_png(&self.design, &self.solved)
    }
}

/// Copies the open design and its current solve for the sheet and the picture.
/// `date_text` is the export date as the sheet prints it (see [`date_text_now`]).
///
/// # Errors
/// [`NotSolved`] when the design has no solve of its current generation (or no tiers).
pub fn sheet_job(state: &AppState, date_text: &str) -> Result<SheetJob, NotSolved> {
    // The plan check also proves the solve fits the design, which the renderers need.
    let _plan = plan(state)?;
    let generation = state.session.current_generation();
    let solved = state
        .solve
        .current_tiers(generation)
        .ok_or(NotSolved)?
        .to_vec();
    // The sheet names a carried material as its file does, with the file's optics and figure.
    let carried = document::selected_carried(state);
    let mut design = state.session.design.clone();
    let mut custom = Arc::new(document::custom_catalogue(state));
    // Data this build cannot use has no catalogue entry: the sheet then only names it.
    if normalize_export_material(&mut design, &mut custom, carried.as_ref()).is_err() {
        design = document::native_named_design(state);
    }
    let specific_gravity = carried.as_ref().map_or_else(
        || state.props.custom_specific_gravity(),
        |carried| {
            carried
                .snapshot
                .specific_gravity
                .map(|gravity| (carried.native_name.clone(), gravity))
                .into_iter()
                .collect()
        },
    );
    let mut details = SheetDetails::from_metadata(&design, &state.document.metadata, date_text);
    if details.title.is_empty() {
        details.title = document::display_title(state);
    }
    Ok(SheetJob {
        design,
        solved,
        custom: Arc::unwrap_or_clone(custom),
        specific_gravity,
        stored_default: material_default_orientation(state),
        details,
    })
}

/// The cutting sheet HTML of the open design.
///
/// # Errors
/// [`CutError::NotSolved`] without a current solve. [`CutError::Failed`] carries the
/// error from [`SheetJob::html`]. Unresolved concave tools are explained on the page.
pub fn cutting_sheet_html(state: &AppState, date_text: &str) -> Result<String, CutError> {
    let job = sheet_job(state, date_text)?;
    job.html().map_err(CutError::Failed)
}

/// The open design's PDF and any characters its fonts could not print.
///
/// # Errors
/// [`CutError::NotSolved`] without a current solve. [`CutError::Failed`] carries the
/// error from [`SheetJob::pdf`], including the reason a concave tool could not be resolved.
pub fn cutting_sheet_pdf(state: &AppState, date_text: &str) -> Result<SheetPdf, CutError> {
    let job = sheet_job(state, date_text)?;
    job.pdf().map_err(CutError::Failed)
}

/// The diagram of the open design as PNG bytes.
///
/// # Errors
/// [`CutError::NotSolved`] without a current solve. [`CutError::Failed`] carries the
/// error from [`SheetJob::diagram_png`], including the reason a concave tool could not be resolved.
pub fn diagram_png(state: &AppState) -> Result<Vec<u8>, CutError> {
    let job = sheet_job(state, "")?;
    job.diagram_png().map_err(CutError::Failed)
}

/// "October 2026" for the clock's current month (UTC).
#[must_use]
pub fn date_text_now() -> String {
    date_text_for(document::unix_now())
}

/// "October 2026" for the month `unix_seconds` falls in (UTC).
#[must_use]
pub fn date_text_for(unix_seconds: i64) -> String {
    let (year, month, ..) = civil_from_unix_seconds(unix_seconds);
    month_year_text(year, month)
}

/// A file name `<title>_<suffix>` with the characters that file systems refuse replaced
/// by underscores, e.g. `Round Brilliant_cutting_sheet.html`.
#[must_use]
pub fn file_name(title: &str, suffix: &str) -> String {
    let cleaned: String = title
        .trim()
        .chars()
        .map(|c| {
            if c.is_control() || "/\\:*?\"<>|".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let stem = cleaned.trim_matches(|c: char| c == '.' || c == ' ');
    if stem.is_empty() {
        format!("Design{suffix}")
    } else {
        format!("{stem}{suffix}")
    }
}
