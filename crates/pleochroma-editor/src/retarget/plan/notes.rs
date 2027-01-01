//! The note texts a plan can carry: the flat, steep, crown-estimate and checked notes, the
//! notes on tiers that follow a relation, the guard notes and the Shift's part note.

use super::{PAVILION_MARGIN_CAP_DEG, PlanRow, ShiftedAngle};
use pleochroma_cut_core::optics_hints::{
    AngleGuard, MAX_RETARGET_ANGLE_DEG, MIN_RETARGET_ANGLE_DEG,
};

/// The note shown when the plan lists flat tiers.
pub(super) const FLAT_TIERS_NOTE: &str =
    "Flat facets (the table and the culet) keep their angle: a retarget never tilts them.";

/// The note shown when the plan lists tiers at 89.5 degrees or steeper.
pub(super) const STEEP_TIERS_NOTE: &str =
    "Facets at 89.5\u{b0} or steeper keep their angle: a retarget treats them like the girdle.";

/// The note shown when a crown row carries the crown-window estimate (marked "est."): what
/// the estimate does and does not look at, in plain words.
const CROWN_ESTIMATE_NOTE: &str = "Crown margins marked est. are rough estimates. Each follows one ray down through the crown facet and onto the main pavilion facet on the same side of the stone, and nothing else, so read it as a guide, not a measurement.";

/// The smallest difference between a planned and a checked angle that
/// [`super::RetargetPlan::with_checked`] mentions in a note, in degrees: half the last digit the
/// table shows.
pub(super) const CHECKED_NOTE_DEG: f64 = 0.005;

/// The note of [`super::RetargetPlan::with_checked`] when the check turned a facet visibly.
pub(super) const CHECKED_NOTE: &str = "The check puts the stone back on its meets, which turns some facets a little: the table shows the angles Apply commits.";

/// The notes about tiers that follow a relation: one line per follower, and the reason
/// when the relations cannot be satisfied. `names` is [`super::tier_display_names`].
pub(super) fn relation_notes(
    rows: &[PlanRow],
    names: &[String],
    relation_error: Option<&str>,
) -> Vec<String> {
    let mut notes: Vec<String> = rows
        .iter()
        .filter_map(|row| {
            row.follows.as_ref().map(|relation| {
                let name = names.get(row.tier_index).unwrap_or(&row.name);
                format!("{name} follows {relation}, so it moves with the tiers it reads.")
            })
        })
        .collect();
    if let Some(error) = relation_error {
        notes.push(format!(
            "A tier that follows a relation cannot follow it after this change: {}",
            error.trim_end_matches('.')
        ));
    }
    notes
}

/// Adds [`CROWN_ESTIMATE_NOTE`] when any row's margin is the crown-window estimate.
pub(super) fn push_crown_estimate_note(notes: &mut Vec<String>, rows: &[PlanRow]) {
    if rows.iter().any(|row| row.margin_is_estimate) {
        notes.push(CROWN_ESTIMATE_NOTE.to_string());
    }
}

/// The note that explains why a row was held at a limit, if it was. The held angle is
/// written as a magnitude, like every angle a person reads.
pub(super) fn guard_note(name: &str, old_angle: f64, shifted: &ShiftedAngle) -> Option<String> {
    let held = shifted.angle_deg.abs();
    match shifted.guard {
        AngleGuard::Within => None,
        AngleGuard::HeldAtMinimum => {
            let sign = if old_angle.is_sign_negative() {
                -1.0
            } else {
                1.0
            };
            if shifted.raw_deg * sign <= 0.0 {
                Some(format!(
                    "{name}: the shift would tilt it past the horizontal, so it is held at {held:.2}\u{b0}."
                ))
            } else {
                Some(format!(
                    "{name}: the shift would make it flatter than {MIN_RETARGET_ANGLE_DEG:.0}\u{b0}, so it is held at {held:.2}\u{b0}."
                ))
            }
        }
        AngleGuard::HeldAtMaximum => Some(format!(
            "{name}: the shift would make it steeper than {MAX_RETARGET_ANGLE_DEG:.1}\u{b0}, so it is held at {held:.2}\u{b0}."
        )),
    }
}

/// What the Shift's part note says: how far the pavilion moves, and why no further.
///
/// `turn` is the change of the critical angle in degrees, `plan.part` the Shift's part of it
/// ([`super::shift_part_of`]), `deciding` how many pavilion facets decided it and `windowing`
/// the names of the sloping pavilion facets that already window in the current material. The
/// sentences are the same in every front end, so they name no button.
pub(super) fn part_note(
    turn: f64,
    deciding: usize,
    windowing: &[String],
    plan: &super::RetargetPlan,
) -> String {
    let part = plan.part;
    let mut note = if plan.floor_error.is_some() {
        "The angles are shown for inspection only. The Shift cannot be applied.".to_owned()
    } else if part > 0.0 && plan.rows.iter().any(|row| row.follows.is_some()) {
        format!(
            "The Shift uses {:.2}° of the {turn:.2}° change so the pavilion facets meet their floors together. Linked tiers follow their relations.",
            part * turn
        )
    } else if part <= 0.0 {
        if deciding == 0 {
            "No angle has to move: the design has no pavilion facet the critical angle governs. The Shift changes the material only; Optimize looks for more brilliance.".to_string()
        } else {
            let why = if turn > 0.0 {
                format!(
                    "every pavilion facet stays at least {PAVILION_MARGIN_CAP_DEG:.0} degrees over the new critical angle"
                )
            } else if turn < 0.0 {
                "the critical angle gets smaller, so every pavilion facet has more margin than it had"
                    .to_string()
            } else {
                "the critical angle stays where it is".to_string()
            };
            format!(
                "No angle has to move: {why}. The Shift changes the material only; Optimize looks for more brilliance."
            )
        }
    } else if part.to_bits() == 1.0_f64.to_bits() {
        format!(
            "The pavilion moves by the whole {turn:.2} degrees the critical angle moves: one of its facets has less than {PAVILION_MARGIN_CAP_DEG:.0} degrees of margin and keeps exactly what it has."
        )
    } else {
        format!(
            "The pavilion moves by {:.2} of the {turn:.2} degrees the critical angle moves: as far as its shallowest facet needs to stay {PAVILION_MARGIN_CAP_DEG:.0} degrees over the new critical angle, and no further.",
            part * turn
        )
    };
    if !windowing.is_empty() {
        note.push(' ');
        note.push_str(&windowing_note(windowing));
    }
    note
}

/// The sentence that names the pavilion facets that already window in the current material:
/// they move with the part and do not decide it.
fn windowing_note(names: &[String]) -> String {
    if let [name] = names {
        format!(
            "{name} already windows in the current material, so it does not decide how far the pavilion moves; Optimize can look at it."
        )
    } else {
        format!(
            "{} already window in the current material, so they do not decide how far the pavilion moves; Optimize can look at them.",
            names.join(", ")
        )
    }
}

#[cfg(test)]
mod guard_note_tests;
