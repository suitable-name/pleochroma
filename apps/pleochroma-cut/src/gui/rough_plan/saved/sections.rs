//! The sections of a plan file that live next to a plan in the library: its rough color, the
//! orientations chosen with it and the cutter's stone choices (schema versions 4 and 5).
//!
//! The library keeps them in side tables keyed by the plan's id (`rough_colour` and
//! `stone_pose_choice`, see `gui::rough_colour::store` and `stone_choices`), never in the stored
//! payload. A file carries them as the `[colour]` table, the `[[pose_choices]]` tables (a stone
//! with only a box pose), the `[[wizard_pose_choices]]` tables (the orientations the Rough Color
//! window chose) and the `[[axis.stones]]` tables (a stone with a free pose, a lock or a
//! Reason; the rest of the `[axis]` table, the rules, is part of the payload). An export keeps
//! them and an import brings them back:
//!
//! - **load** (the loader in `pleochroma_cut_core::rough_plan::saved::format`): the sections
//!   are checked against the plan they are in by
//!   `pleochroma_cut_core::rough_plan::saved::sections::check_sections`;
//! - **export** (`stored_sections`, `payload_with_sections`): the side tables are read and the
//!   stored payload is written again with the sections added, at the version its content needs;
//! - **import** ([`stored_payload`], `atomic::import`): the sections are taken out of the
//!   file's document before it is stored, and written to the new plan's side tables.
//!
//! Every document is written by the TOML writer (never by appending text) and read back by the
//! loader before it is handed on, so no export is a file this build would refuse and no import
//! stores a payload that would not open.

use super::{
    axis::{AxisDto, StoneChoiceDto, split_stone_choices},
    dto::{COLOUR_SCHEMA_VERSION, PoseChoiceDto, RoughColourDto, SavedPlanDto},
    format::{LoadedPlan, parse_and_validate_plan},
    stone_choices::load_stone_choices,
};
pub(super) use pleochroma_cut_core::rough_plan::saved::sections::check_poses;
use std::borrow::Cow;
use toml_edit::{DocumentMut, Item, value};

use crate::gui::rough_colour::store::load_rough_colour;
use pleochroma_cut_core::rough_plan::zoned_plan::{RoughColour, encode_zoned};
use pleochroma_vault::db::sqlite::Database;

fn editable(text: &str) -> Result<DocumentMut, String> {
    text.parse()
        .map_err(|error| format!("The plan cannot be read: {error}"))
}

fn checked_text(mut edited: DocumentMut) -> Result<String, String> {
    let dto = document_of(&edited.to_string())?;
    if dto.version != dto.content_version() {
        edited["version"] = value(i64::from(dto.content_version()));
    }
    let text = edited.to_string();
    parse_and_validate_plan(&text)
        .map_err(|error| format!("The written plan would not open again: {error}"))?;
    Ok(text)
}

/// The document of `text`, the text of a plan that passed the loader.
fn document_of(text: &str) -> Result<SavedPlanDto, String> {
    toml::from_str(text).map_err(|e| format!("The plan cannot be read: {}", e.message()))
}

/// Remove side sections while retaining every unrecognized item in the document.
fn payload_without_sections(text: &str) -> Result<String, String> {
    let mut edited = editable(text)?;
    edited.remove("colour");
    edited.remove("pose_choices");
    edited.remove("wizard_pose_choices");
    edited.remove("wizard_best_color");
    if let Some(axis) = edited.get_mut("axis").and_then(Item::as_table_like_mut) {
        axis.remove("stones");
        if axis.is_empty() {
            edited.remove("axis");
        }
    }
    checked_text(edited)
}

/// The text an import stores for the file `text` that loaded as `plan`: the file itself when
/// it has no sections and predates version 4 (so its unknown keys and comments stay), and
/// otherwise the document without its sections, written again.
pub(super) fn stored_payload<'a>(text: &'a str, plan: &LoadedPlan) -> Result<Cow<'a, str>, String> {
    let has_sections = plan.colour.is_some()
        || !plan.pose_choices.is_empty()
        || !plan.wizard_pose_choices.is_empty()
        || plan.wizard_best_color;
    if has_sections || plan.version >= COLOUR_SCHEMA_VERSION {
        payload_without_sections(text).map(Cow::Owned)
    } else {
        Ok(Cow::Borrowed(text))
    }
}

/// A plan's color and orientation choices as the library holds them, ready for a file.
pub(super) struct StoredSections {
    /// The rough color, if the plan has one.
    pub(super) colour: Option<RoughColourDto>,
    /// The stones with only a box pose, ordered by layout and stone.
    pub(super) pose_choices: Vec<PoseChoiceDto>,
    /// The color wizard's orientations, a slot of their own.
    pub(super) wizard_pose_choices: Vec<PoseChoiceDto>,
    /// Whether the Stone Orientation is "Best Color".
    pub(super) wizard_best_color: bool,
    /// The stones with a free pose, a lock or a Reason, ordered by layout and stone.
    pub(super) stone_choices: Vec<StoneChoiceDto>,
}

/// The color and stone choices stored for plan `plan_id`, or `None` when it has neither.
///
/// # Errors
///
/// Returns a message when a side table cannot be read, the stored color cannot be used, or its
/// zones cannot be written.
pub(super) fn stored_sections(
    database: &Database,
    plan_id: i64,
) -> Result<Option<StoredSections>, String> {
    let colour = load_rough_colour(database, plan_id)
        .map_err(|e| format!("Could not read the color of plan #{plan_id}: {e:#}"))?;
    let choices = load_stone_choices(database, plan_id)?;
    // The color wizard's poses are a slot of their own, written beside the planner's.
    let wizard_pose_choices: Vec<PoseChoiceDto> = database
        .stone_pose_choices(plan_id)
        .map_err(|e| format!("Could not read the stone orientations of plan #{plan_id}: {e:#}"))?
        .into_iter()
        .map(|row| PoseChoiceDto {
            layout: row.layout_index,
            stone: row.stone_index,
            pose: row.pose,
        })
        .collect();
    let wizard_best_color = database
        .plan_best_color(plan_id)
        .map_err(|e| format!("Could not read the stone orientation of plan #{plan_id}: {e:#}"))?;
    let (pose_choices, stone_choices) = split_stone_choices(&choices);
    if colour.is_none()
        && !wizard_best_color
        && pose_choices.is_empty()
        && wizard_pose_choices.is_empty()
        && stone_choices.is_empty()
    {
        return Ok(None);
    }
    let colour = colour.as_ref().map(colour_dto).transpose()?;
    Ok(Some(StoredSections {
        colour,
        pose_choices,
        wizard_pose_choices,
        wizard_best_color,
        stone_choices,
    }))
}

/// The file section of a stored color; the zones are written again by `encode_zoned`, the
/// same encoder the library stored them with.
fn colour_dto(colour: &RoughColour) -> Result<RoughColourDto, String> {
    let zoned_json = encode_zoned(&colour.zoned)
        .map_err(|e| format!("The color of the plan cannot be written: {e}"))?;
    Ok(RoughColourDto {
        version: colour.version,
        zoned_json,
        fit_json: colour.fit_json.clone(),
        created: colour.created,
    })
}

/// The stored plan `payload` under `name` with `sections` added, as the text an export writes
/// (at the version its content needs).
///
/// # Errors
///
/// Returns a message when the payload cannot be read, or the document with the sections would
/// not pass the loader (a stored orientation that names a stone the plan does not have, say).
pub(super) fn payload_with_sections(
    payload: &str,
    name: &str,
    sections: StoredSections,
) -> Result<String, String> {
    let renamed = super::format::checked_payload_with_name(payload, name)?;
    let mut edited = editable(&renamed)?;
    let mut dto = document_of(&renamed)?;
    dto.colour = sections.colour;
    dto.pose_choices = sections.pose_choices;
    dto.wizard_pose_choices = sections.wizard_pose_choices;
    dto.wizard_best_color = sections.wizard_best_color;
    dto.axis.get_or_insert_with(AxisDto::default).stones = sections.stone_choices;
    let section_text = toml::to_string(&dto)
        .map_err(|error| format!("The saved sections could not be written: {error}"))?;
    let mut sections = editable(&section_text)?;
    for key in ["colour", "pose_choices", "wizard_pose_choices", "wizard_best_color"] {
        edited.remove(key);
        if let Some(section) = sections.remove(key) {
            edited.insert(key, section);
        }
    }
    let stones = sections
        .get_mut("axis")
        .and_then(Item::as_table_like_mut)
        .and_then(|axis| axis.remove("stones"));
    if let Some(stones) = stones {
        if !edited.contains_key("axis") {
            edited.insert("axis", Item::Table(toml_edit::Table::new()));
        }
        let axis = edited
            .get_mut("axis")
            .and_then(Item::as_table_like_mut)
            .ok_or("The saved axis section is malformed")?;
        axis.insert("stones", stones);
    }
    checked_text(edited)
}
