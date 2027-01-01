//! The browser Rough Planner's saved plan text: one `.psrd` document built from the results on
//! screen.
//!
//! The desktop's library stores a plan's rules, the rules it was planned with and its layouts
//! in the payload and keeps the stone choices in side tables beside it; an export writes those
//! choices into the file as `[[pose_choices]]` and `[[axis.stones]]` tables. The browser has no
//! library side tables -- it stores the whole `.psrd` text -- so a browser save writes those
//! sections itself, and the stored text is the kind of file a desktop export writes.
//!
//! - [`ranked_for_save`]: the results `rows_to_save` picks from the layouts on screen, each with
//!   its 1-based rank in the result list.
//! - [`serialize_saved_plan`]: the `.psrd` text of a save: the layouts, designs, settings and
//!   rough of [`SerializeInput`], the Crystal Axis rules and stone choices as they stand, and
//!   the rules the layouts were planned with when they differ from the rules held.

use pleochroma_cut_core::rough_plan::{
    RoughLayout,
    orientation::PlanSettingsOverrides,
    saved::{
        axis::{StoneChoiceDto, split_stone_choices},
        dto::{COLOUR_SCHEMA_VERSION, CRYSTAL_AXIS_SCHEMA_VERSION, PoseChoiceDto, SourceFrameDto},
        format::{
            CarriedSections, RankedLayout, SerializeInput, parse_and_validate_plan,
            payload_version_of, serialize_assembled_plan,
        },
        positions::{remap_pose_choices, remap_stone_choices},
    },
};
use pleochroma_editor::rough_planner::saved_texts::rows_to_save;
use std::fmt::Write as _;

/// The result rows a save covers, from the layouts on screen.
///
/// The starred rows for "save starred" (none when none is starred), every row otherwise,
/// in result order. Each layout keeps the 1-based rank it had in the result list, so a saved
/// plan's ranks name the rows it was saved from.
#[must_use]
pub fn ranked_for_save<'a>(
    layouts: &'a [RoughLayout],
    keep: &[bool],
    selected_only: bool,
) -> Vec<RankedLayout<'a>> {
    rows_to_save(layouts.len(), keep, selected_only)
        .into_iter()
        .filter_map(|row| {
            layouts.get(row).map(|layout| RankedLayout {
                rank: row + 1,
                layout,
            })
        })
        .collect()
}

/// The `.psrd` text of a browser save.
///
/// `input` carries the layouts to store -- the layouts on screen with the cutter's re-fit and
/// hand-turn edits applied, each with its rank in the result list -- and the rough, settings,
/// material and design records the plan was made with. `overrides` are the Crystal Axis rules
/// and stone choices as they stand, the cutter's rule edits included; `planned` are the
/// rules the layouts were planned with, written as `[axis.planned]` when they differ from
/// `overrides`, so a reopened plan still warns that the rules changed since planning.
/// `source_frame` is the file-to-rough transform of an imported scan or mesh.
///
/// `carried` is the rough color and the color wizard's choices of the opened plan the results
/// came from. Its choices name the layouts by their position on screen; they move with the
/// saved layouts like the stone choices, and a choice for a layout the save leaves out is
/// dropped.
///
/// The rules of `overrides` go into the plan's `[axis]` table. Its stone choices are moved to
/// the saved layouts' positions (a choice for a layout the save leaves out is dropped) and
/// written as a desktop export writes them: a stone with only a box pose as a
/// `[[pose_choices]]` table, and a stone that is locked, given a Reason or a free pose as an
/// `[[axis.stones]]` table. The plan's schema version is raised to the oldest one that holds
/// those sections. The text is read back by the loader before it is returned, so a save never
/// stores a plan that would not open again.
///
/// # Errors
///
/// Returns a message when the plan cannot be written or the written text would not open again.
pub fn serialize_saved_plan(
    input: &SerializeInput<'_>,
    overrides: &PlanSettingsOverrides,
    planned: Option<&PlanSettingsOverrides>,
    source_frame: Option<SourceFrameDto>,
    carried: &CarriedSections,
) -> Result<String, String> {
    let ranks: Vec<usize> = input.layouts.iter().map(|ranked| ranked.rank).collect();
    let moved = CarriedSections {
        colour: carried.colour.clone(),
        wizard_pose_choices: remap_pose_choices(&carried.wizard_pose_choices, &ranks),
        wizard_best_color: carried.wizard_best_color,
    };
    let payload = serialize_assembled_plan(input, overrides, planned, source_frame, &moved)?.text;
    let stones = remap_stone_choices(&overrides.stones, &ranks);
    let (poses, rich) = split_stone_choices(&stones);
    if poses.is_empty() && rich.is_empty() {
        return Ok(payload);
    }
    let needed = if rich.is_empty() {
        COLOUR_SCHEMA_VERSION
    } else {
        CRYSTAL_AXIS_SCHEMA_VERSION
    };
    let version = payload_version_of(&payload).unwrap_or(1).max(needed);
    let text = append_stone_choices(&payload, version, &poses, &rich)?;
    parse_and_validate_plan(&text)
        .map_err(|error| format!("The written plan would not open again: {error}"))?;
    Ok(text)
}

/// Appends the `[[pose_choices]]` and `[[axis.stones]]` tables of `poses` and `rich` to
/// `payload` and sets the header's `version` to `version`.
fn append_stone_choices(
    payload: &str,
    version: u32,
    poses: &[PoseChoiceDto],
    rich: &[StoneChoiceDto],
) -> Result<String, String> {
    let mut text = set_header_version(payload, version)?;
    for choice in poses {
        let _ = writeln!(
            text,
            "\n[[pose_choices]]\nlayout = {}\nstone = {}\npose = {}",
            choice.layout, choice.stone, choice.pose
        );
    }
    for choice in rich {
        let _ = writeln!(
            text,
            "\n[[axis.stones]]\nlayout = {}\nstone = {}",
            choice.layout, choice.stone
        );
        if let Some(pose) = choice.pose {
            let _ = writeln!(text, "pose = {pose}");
        }
        if choice.locked {
            text.push_str("locked = true\n");
        }
        if !choice.reason.is_empty() {
            text.push_str("reason = ");
            text.push_str(&toml_string(&choice.reason));
            text.push('\n');
        }
        if let Some(free) = &choice.free_pose {
            let axes: Vec<String> = free.axes.iter().map(|row| float_array(row)).collect();
            let _ = writeln!(
                text,
                "free_pose = {{ center_mm = {}, axes = [{}], mm_per_unit = {} }}",
                float_array(&free.center_mm),
                axes.join(", "),
                toml_float(free.mm_per_unit),
            );
        }
    }
    Ok(text)
}

/// `payload` with the top-level `version` line of its header set to `version`.
fn set_header_version(payload: &str, version: u32) -> Result<String, String> {
    let mut out = String::with_capacity(payload.len() + 16);
    let mut in_header = true;
    let mut found = false;
    for line in payload.split_inclusive('\n') {
        if in_header && line.trim_start().starts_with('[') {
            in_header = false;
        }
        if in_header
            && !found
            && let Some(value) = line.strip_prefix("version = ")
        {
            let digits = value.trim();
            if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err("The plan's header has no readable version.".to_string());
            }
            let _ = writeln!(out, "version = {version}");
            found = true;
            continue;
        }
        out.push_str(line);
    }
    if !found {
        return Err("The plan's header has no version line.".to_string());
    }
    Ok(out)
}

/// `values` as a TOML array of floats.
fn float_array(values: &[f64]) -> String {
    let mut out = String::from("[");
    for (index, &value) in values.iter().enumerate() {
        if index > 0 {
            out.push_str(", ");
        }
        out.push_str(&toml_float(value));
    }
    out.push(']');
    out
}

/// `value` as TOML text for a float: a finite value in the shortest text that reads back as
/// the same value, and the special values in the lower-case spelling TOML defines (the plan
/// loader refuses them where a finite number is required).
fn toml_float(value: f64) -> String {
    if value.is_nan() {
        "nan".to_string()
    } else if value == f64::INFINITY {
        "inf".to_string()
    } else if value == f64::NEG_INFINITY {
        "-inf".to_string()
    } else {
        format!("{value:?}")
    }
}

/// `text` as a TOML basic string, with the escapes TOML defines.
fn toml_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\u{08}' => out.push_str("\\b"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\u{0c}' => out.push_str("\\f"),
            '\r' => out.push_str("\\r"),
            ch if u32::from(ch) < 0x20 || ch == '\u{7f}' => {
                let _ = write!(out, "\\u{:04X}", u32::from(ch));
            }
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}
