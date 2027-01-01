//! A variant's design: the design at a history step, the rule for what a save keeps, and a
//! stored variant's text written and read back.
//!
//! A variant keeps the design file without lighting, history or attached files, so the store
//! stays small and all three front ends read and write the same text. The pictures and the
//! store itself stay with each front end.

use super::{origin::OpenDesign, texts};
use crate::EditorSession;
use pleochroma_cut_core::{
    Design,
    native::{
        CustomMaterialSnapshot, DesignExtras, design_from_str, design_to_string, load_notes_suffix,
    },
};

/// A copy of `session`'s design as it stands at history step `position` (`None` for as it
/// stands now).
///
/// # Errors
///
/// A plain sentence when the step is out of range or cannot be replayed.
pub fn design_at_step(session: &EditorSession, position: Option<usize>) -> Result<Design, String> {
    match position {
        Some(step) if step != session.history_position() => session
            .design_at(step)
            .map_err(|error| format!("The design at that step could not be worked out. {error}")),
        _ => Ok(session.design.clone()),
    }
}

/// A history step as the save form names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepInfo {
    /// The step's number in the history; 0 is the start.
    pub number: usize,
    /// The words the history shows for it; empty for the start.
    pub label: String,
    /// The step's revision; `None` for the start, which never changes.
    pub revision: Option<u64>,
}

/// The history step `number` of `session`, as the save form names it.
///
/// # Errors
///
/// A plain sentence when the step is not in the history.
pub fn step_info(session: &EditorSession, number: usize) -> Result<StepInfo, String> {
    if number == 0 {
        return Ok(StepInfo {
            number,
            label: String::new(),
            revision: None,
        });
    }
    session
        .history_entries()
        .into_iter()
        .find(|entry| entry.position == number)
        .map(|entry| StepInfo {
            number,
            label: entry.label,
            revision: Some(entry.revision),
        })
        .ok_or_else(|| texts::STEP_GONE_TEXT.to_owned())
}

/// The design a save keeps, and which design it belongs to.
#[derive(Debug, Clone)]
pub struct Captured {
    /// The design's id in the library.
    pub uuid: String,
    /// Its design epoch.
    pub epoch: u64,
    /// The design to keep.
    pub design: Design,
    /// It is the design as it stands, not an older step.
    pub is_current: bool,
}

/// The design a save keeps, if `open` still is the design the form was opened for
/// (`opened_for`: its id and design epoch) and, for a history step (`step`: its position and
/// revision), that same step.
///
/// The step is named by its position and revision, and every new history numbers its
/// revisions from zero again, so the pair alone could name a step of another design. The
/// design check comes first for that reason.
///
/// # Errors
///
/// A plain sentence when there is no design, another design is open, the step has been
/// replaced or its design cannot be worked out.
pub fn capture_for_save(
    session: &EditorSession,
    open: &OpenDesign,
    step: Option<(usize, Option<u64>)>,
    opened_for: (&str, u64),
) -> Result<Captured, String> {
    let uuid = open
        .uuid
        .clone()
        .ok_or_else(|| texts::NO_DESIGN_TEXT.to_owned())?;
    if uuid != opened_for.0 || open.epoch != opened_for.1 {
        return Err(texts::FORM_DESIGN_CHANGED_TEXT.to_owned());
    }
    if let Some((position, Some(expected))) = step {
        let unchanged = session
            .history_entries()
            .iter()
            .any(|entry| entry.position == position && entry.revision == expected);
        if !unchanged {
            return Err(texts::STEP_CHANGED_TEXT.to_owned());
        }
    }
    let position = step.map(|(position, _)| position);
    let design = design_at_step(session, position)?;
    let is_current = position.is_none_or(|position| position == session.history_position());
    Ok(Captured {
        uuid,
        epoch: open.epoch,
        design,
        is_current,
    })
}

/// The `.psdd` text a variant of `design` keeps.
///
/// # Errors
///
/// A plain sentence when the design cannot be written (this is not expected for a design that
/// is open in the editor).
pub fn design_text(design: &Design) -> Result<String, String> {
    stored_text(design, None)
}

/// [`design_text`] carrying `material`, the data of the design's custom material.
///
/// A variant is a file like any other, so it names the material as files do (the caller has
/// given the design that name) and carries its data.
///
/// # Errors
///
/// As [`design_text`].
pub fn stored_text(
    design: &Design,
    material: Option<&CustomMaterialSnapshot>,
) -> Result<String, String> {
    let extras = DesignExtras {
        custom_material: material,
        ..DesignExtras::default()
    };
    design_to_string(design, None, &extras)
        .map_err(|error| format!("The design could not be written. {error}"))
}

/// The design a variant's text holds.
///
/// # Errors
///
/// A plain sentence when the text is not a design this version can read.
pub fn design_from_text(text: &str) -> Result<Design, String> {
    stored_design(text).map(|(design, _)| design)
}

/// [`design_from_text`] with the custom-material data the text carries.
///
/// # Errors
///
/// As [`design_from_text`].
pub fn stored_design(text: &str) -> Result<(Design, Option<CustomMaterialSnapshot>), String> {
    stored_design_with_notes(text).map(|(design, material, _)| (design, material))
}

/// What [`stored_design_with_notes`] reads: the design, its custom-material data and the
/// loader's notes.
pub type NotedDesign = (Design, Option<CustomMaterialSnapshot>, String);

/// [`stored_design`] with what the loader set aside or repaired, as [`load_notes_suffix`]
/// words it; empty when there is nothing.
///
/// # Errors
///
/// As [`design_from_text`].
pub fn stored_design_with_notes(text: &str) -> Result<NotedDesign, String> {
    design_from_str(text)
        .map(|loaded| {
            let notes = load_notes_suffix(&loaded.load_notes);
            (loaded.design, loaded.restorable_custom_material, notes)
        })
        .map_err(|error| format!("The saved variant could not be read. {error}"))
}
