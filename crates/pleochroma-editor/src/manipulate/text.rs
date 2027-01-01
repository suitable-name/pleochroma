//! Every user-facing string of the direct-manipulation tools.
//!
//! Living here lets the desktop, the web and the mobile app word them identically for the
//! same input: handle hover hints, the live drag hint, the toast after a drag, and the
//! slice tool's hints and toasts.

use super::{
    drag::{DragValue, SnapMode},
    handles::{HandleAvailability, HandleKind},
};
use crate::{session::DepthRule, tier_label::shown_tier_name};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{Design, TierTarget};

/// Which input the person is using: a pointer or touch.
///
/// Hints word their keep, discard and leave steps for that input, and only a pointer
/// hint names keys: a touch screen has none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputStyle {
    /// Mouse or trackpad: hints name the keys that do what the on-screen controls do.
    Pointer,
    /// Touch: hints name the on-screen controls only.
    Touch,
}

/// The toast after a cancel that restored the design.
pub const DRAG_CANCELLED_TOAST: &str = "Drag cancelled. The design is back the way it was.";

/// The toast when a drag found another edit of the same design since it began and so was
/// not undone.
pub const DRAG_CANCEL_SKIPPED_TOAST: &str = "Something else changed the design during the drag, so the drag was not undone. Use Undo to step back.";

/// The toast when another edit of the same design came under a running drag, which stops it.
pub const DRAG_DESIGN_MOVED_TOAST: &str = "Something else changed the design during the drag, so the drag stopped. Use Undo to step back.";

/// The toast when another design was opened under a running drag.
///
/// Undo belongs to the new design, so it is not named.
pub const DRAG_OTHER_DESIGN_TOAST: &str =
    "Another design was opened during the drag, so the drag stopped.";

/// The hint when a depth drag cannot start.
pub const NEEDS_SOLVE_HINT: &str =
    "Solve the design first: a depth drag needs the tier's solved mast.";

/// The hint after a line too short to define a plane.
pub const SLICE_TOO_SHORT_HINT: &str =
    "That line is too short to cut a facet. Drag a longer line across the stone.";

/// The hint when there is no picture of the stone yet.
pub const SLICE_NEEDS_PICTURE_HINT: &str =
    "Nothing to slice yet: solve the design first so the stone is on screen.";

/// The toast when an edit of the committed design ended the Slice session.
pub const SLICE_CHANGED_TOAST: &str = "Slice discarded: the design changed.";

/// The toast when a tier-list selection ended the Slice session.
pub const SLICE_SELECTION_TOAST: &str = "Slice discarded: another tier was selected.";

/// The toast when a preview ended the Slice session.
pub const SLICE_PREVIEW_TOAST: &str = "Slice discarded: a preview was started.";

/// What the hint line and the refused Keep say while the provisional tier cuts nothing.
///
/// A fresh slice sits exactly at the tangency mast, so it has no facet on the stone
/// until its depth handle is dragged inward.
pub const SLICE_NO_DEPTH_HINT: &str =
    "Drag the depth handle inward first: the facet does not touch the stone yet.";

/// Why the depth handle is not on screen, after the handles that are.
pub const DEPTH_HIDDEN_SENTENCE: &str = "D is hidden while you look straight at the facet.";

/// [`SLICE_NO_DEPTH_HINT`] while the depth handle it asks for is hidden.
pub const SLICE_TURN_FOR_DEPTH_HINT: &str = "The facet does not touch the stone yet. D is hidden while you look straight at the facet: turn the stone to drag it inward.";

/// The letters of the handles `shown`, as a sentence lists them: `A, D or I`, `A or I`.
#[must_use]
pub fn handle_letters(shown: HandleAvailability) -> String {
    let letters: Vec<&str> = [(shown.angle, "A"), (shown.depth, "D"), (shown.index, "I")]
        .into_iter()
        .filter_map(|(on, letter)| on.then_some(letter))
        .collect();
    match letters.split_last() {
        None => String::new(),
        Some((last, [])) => (*last).to_owned(),
        Some((last, first)) => format!("{} or {last}", first.join(", ")),
    }
}

/// What a refused Keep says while the picture of the slice is still being drawn.
pub const SLICE_WAITING_HINT: &str = "The picture is still updating: press Keep again in a moment.";

/// The hint while the Cut slider hides the provisional tier (the mesh then holds only the
/// first tiers' planes).
pub const SLICE_CUT_SLIDER_HINT: &str =
    "The Cut To slider is hiding the new facet: move it to the end to see and adjust it.";

/// The hint while the pointer asks for a value the design refuses: the hint of the value the
/// design holds, then the reason.
#[must_use]
pub fn drag_refused_hint(live: &str, reason: &str) -> String {
    format!("{live}. {reason}")
}

/// The toast when a cancelled drag could not be undone.
#[must_use]
pub fn drag_cancel_failed_toast(error: &str) -> String {
    format!("Could not cancel the drag: {error}")
}

/// `value` with at most `max_decimals` decimals, trailing zeros trimmed but one decimal
/// kept: `41.3`, `41.0`, `0.6734`.
///
/// A value that rounds to zero prints without a sign: never `-0.0`.
fn trimmed(value: f64, max_decimals: usize) -> String {
    let text = format!("{value:.max_decimals$}");
    let text = if text.contains('.') {
        text.trim_end_matches('0').to_string()
    } else {
        text
    };
    let text = if text.ends_with('.') {
        format!("{text}0")
    } else {
        text
    };
    match text.strip_prefix('-') {
        Some(digits) if digits.chars().all(|c| c == '0' || c == '.') => digits.to_string(),
        _ => text,
    }
}

/// `label` with its first character uppercased, for a label that starts a sentence:
/// `"tier 5"` reads `"Tier 5"`; a named tier keeps its name.
fn sentence_start(label: &str) -> String {
    let mut chars = label.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// "1 facet" / "3 facets".
fn facets(count: usize) -> String {
    if count == 1 {
        "1 facet".to_string()
    } else {
        format!("{count} facets")
    }
}

/// "1 tooth" / "3 teeth".
fn teeth(count: u64) -> String {
    if count == 1 {
        "1 tooth".to_string()
    } else {
        format!("{count} teeth")
    }
}

/// "3 teeth forward" / "2 teeth back" (`k` is the signed number of teeth).
fn teeth_phrase(k: i64) -> String {
    if k >= 0 {
        format!("{} forward", teeth(k.unsigned_abs()))
    } else {
        format!("{} back", teeth(k.unsigned_abs()))
    }
}

/// What the current snapping does to `kind`'s value, as a short sentence.
///
/// Only a pointer input can hold Shift for the fine step; a touch input snaps to the
/// coarse step.
const fn snap_clause(kind: HandleKind, snap: SnapMode, input: InputStyle) -> &'static str {
    match (kind, snap, input) {
        (HandleKind::Index, _, _) => "Moves in whole teeth.",
        (HandleKind::Angle, SnapMode::Coarse, InputStyle::Pointer) => {
            "Snaps to 0.1 deg; hold Shift for 0.01."
        }
        (HandleKind::Angle, SnapMode::Coarse, InputStyle::Touch) => "Snaps to 0.1 deg.",
        (HandleKind::Angle, SnapMode::Fine, _) => "Snaps to 0.01 deg.",
        (HandleKind::Depth, SnapMode::Coarse, InputStyle::Pointer) => {
            "Snaps to 0.01; hold Shift for 0.001."
        }
        (HandleKind::Depth, SnapMode::Coarse, InputStyle::Touch) => "Snaps to 0.01.",
        (HandleKind::Depth, SnapMode::Fine, _) => "Snaps to 0.001.",
        (HandleKind::Angle, SnapMode::Off, _) => "Snapping is off. Angle holds to 0.01 deg.",
        (HandleKind::Depth, SnapMode::Off, _) => "Snapping is off.",
    }
}

/// The hint line while the pointer rests on `kind`'s handle of `tier_label`, before any
/// drag, worded for `input`.
///
/// It says what dragging does, how it snaps, and how many tiers meet this tier by name
/// (and so will follow it).
#[must_use]
pub fn handle_hover_hint(
    kind: HandleKind,
    tier_label: &str,
    meeting_count: usize,
    snap: SnapMode,
    input: InputStyle,
) -> String {
    let action = match kind {
        HandleKind::Angle => format!("Drag to tilt {tier_label} (every facet of the tier)."),
        HandleKind::Depth => format!("Drag to move {tier_label} in or out (its mast)."),
        HandleKind::Index => format!("Drag to turn {tier_label} around the index wheel."),
    };
    let follow = match meeting_count {
        0 => String::new(),
        1 => " 1 tier meets it by name and follows.".to_string(),
        n => format!(" {n} tiers meet it by name and follow."),
    };
    format!("{action} {}{follow}", snap_clause(kind, snap, input))
}

/// The hint line right after `tier_label`'s facet is selected, for screens with no hover.
///
/// Meant for touch and pen: it says which of the three handles does what, by the letters
/// the handles carry on screen (A angle, D depth, I index). `tier_label` opens the
/// sentence, so an unnamed tier reads `"Tier 5"`.
#[must_use]
pub fn handle_select_hint(tier_label: &str) -> String {
    handle_select_hint_for(tier_label, HandleAvailability::ALL)
}

/// [`handle_select_hint`] naming only the handles `shown`.
///
/// A missing depth handle gets a sentence of its own: it is the one the view takes away
/// (the facet is looked at head on).
#[must_use]
pub fn handle_select_hint_for(tier_label: &str, shown: HandleAvailability) -> String {
    let clauses: Vec<&str> = [
        (shown.angle, "A to tilt it"),
        (shown.depth, "D to move it in or out"),
        (shown.index, "I to turn it around the index wheel"),
    ]
    .into_iter()
    .filter_map(|(on, clause)| on.then_some(clause))
    .collect();
    let drag = match clauses.as_slice() {
        [] => String::new(),
        [one] => format!(" Drag {one}."),
        [first, second] => format!(" Drag {first} or {second}."),
        [first, second, third, ..] => format!(" Drag {first}, {second}, or {third}."),
    };
    let (space, hidden_depth) = if shown.depth {
        ("", "")
    } else {
        (" ", DEPTH_HIDDEN_SENTENCE)
    };
    format!(
        "{} selected.{drag}{space}{hidden_depth}",
        sentence_start(tier_label)
    )
}

/// The hint line while a tier whose angle follows a relation is selected.
///
/// It says why the tier has no angle handle and what to do instead. `relation` is the
/// relation as a cutter reads it (`"P1 - 2"`). `tier_label` opens the sentence, so an
/// unnamed tier reads `"Tier 5"`.
#[must_use]
pub fn angle_follows_relation_hint(tier_label: &str, relation: &str) -> String {
    format!(
        "{} follows a relation ({tier_label} = {relation}), so it has no angle handle. \
         Tilt the tier it follows, or edit the relation in the Tier form.",
        sentence_start(tier_label)
    )
}

/// The hint line while a drag is in progress: what the tier will become, and how many
/// other tiers follow it, e.g. `"P1 -> 41.3 deg, 3 other tiers follow"`.
///
/// `tier_label` opens the line, so an unnamed tier reads `"Tier 5"`; a mast prints with
/// four decimals trimmed, the precision a free drag holds. A `kind` and `value` that do
/// not belong together (a caller bug) render as the bare tier label.
#[must_use]
pub fn drag_live_hint(
    kind: HandleKind,
    tier_label: &str,
    value: &DragValue,
    followers: usize,
) -> String {
    let label = sentence_start(tier_label);
    let head = match (kind, value) {
        (HandleKind::Angle, DragValue::AngleDeg(deg)) => {
            // The angle a person reads is a magnitude; the side of the girdle is the tier's.
            format!("{label} -> {} deg", trimmed(deg.abs(), 3))
        }
        (HandleKind::Depth, DragValue::Mast(mast)) => {
            format!("{label} -> mast {}", trimmed(*mast, 4))
        }
        (HandleKind::Index, DragValue::IndexTeeth(k)) => {
            format!("{label} -> {}", teeth_phrase(*k))
        }
        _ => label,
    };
    match followers {
        0 => head,
        1 => format!("{head}, 1 other tier follows"),
        n => format!("{head}, {n} other tiers follow"),
    }
}

fn target_description(target: TierTarget) -> String {
    match target {
        TierTarget::DepthMm(mm) => format!("cut to depth {mm:.2} mm"),
        TierTarget::GirdleThicknessMm(mm) => format!("girdle thickness {mm:.2} mm"),
        TierTarget::TableWidthMm(mm) => format!("table width {mm:.2} mm"),
        TierTarget::GirdleThicknessRatio(ratio) => {
            format!("girdle thickness {:.2}%", ratio * 100.0)
        }
        TierTarget::TableWidthRatio(ratio) => format!("table width {:.2}%", ratio * 100.0),
        TierTarget::CenterPoint => "center point".to_string(),
    }
}

/// Feedback for [`crate::EditorSession::pin_tier`], using the name shown in the tier table.
#[must_use]
pub fn pin_toast(design: &Design, tier: usize, mast: f64, replaced: Option<&DepthRule>) -> String {
    let label = shown_tier_name(design, tier);
    let done = format!("Pinned {label} at {mast:.4}");
    let previous = match replaced {
        Some(DepthRule::Target(target)) => target_description(*target),
        Some(DepthRule::Pick) => "picked corner".to_string(),
        Some(DepthRule::Meet(MeetConstraint::MeetNamed(names))) if !names.is_empty() => {
            format!("meets {}", names.join(", "))
        }
        Some(DepthRule::Meet(MeetConstraint::ScaleReference(m))) => format!("mast {m:.4}"),
        Some(DepthRule::Meet(_)) => "unspecified vertex".to_string(),
        None => return done,
    };
    format!("{done} (was: {previous})")
}

/// What a depth drag displaced, as a sentence for the toast.
///
/// The displaced rule is a target, a picked corner or a meet. A pin does not displace a
/// plain scale reference, so a meet it names is always one the design named or the
/// vertex the solver found.
fn replaced_clause(replaced: &DepthRule) -> String {
    match replaced {
        DepthRule::Target(target) => {
            format!(" The previous rule was {}.", target_description(*target))
        }
        DepthRule::Pick => " It met a picked corner before.".to_string(),
        DepthRule::Meet(MeetConstraint::MeetNamed(names)) if !names.is_empty() => {
            format!(" It met {} before; Undo restores that.", names.join(", "))
        }
        DepthRule::Meet(_) => {
            " It met the vertex the solver found before; Undo restores that.".to_string()
        }
    }
}

/// The toast after a drag gesture ends: what was set, and that Undo restores it.
///
/// `value` carries the handle kind. A [`DragValue::Mast`] also names what the pin
/// displaced (`replaced`); the angle and index handles never replace a depth rule. The
/// function is called only for a real change: a gesture that comes back to its start
/// value is reverted without a toast, so zero teeth and the unchanged start values are
/// not reported. A mast prints with four decimals trimmed, the precision a free drag
/// holds.
#[must_use]
pub fn drag_done_toast(
    tier_label: &str,
    value: &DragValue,
    replaced: Option<&DepthRule>,
) -> String {
    match value {
        DragValue::AngleDeg(deg) => format!(
            "Set {tier_label} to {} deg. Undo restores the old angle.",
            trimmed(deg.abs(), 3)
        ),
        DragValue::Mast(mast) => {
            let done = format!(
                "Pinned {tier_label} at mast {}. Undo restores the old depth.",
                trimmed(*mast, 4)
            );
            match replaced {
                Some(rule) => format!("{done}{}", replaced_clause(rule)),
                None => done,
            }
        }
        DragValue::IndexTeeth(k) => format!(
            "Turned {tier_label} {}. Undo turns it back.",
            teeth_phrase(*k)
        ),
    }
}

/// The hint line while the Slice tool waits for a drag, worded for `input`.
///
/// How to leave Slice names the Esc key for a pointer and the Slice chip for touch.
#[must_use]
pub fn slice_mode_hint(symmetric: bool, input: InputStyle) -> String {
    let orbit = if symmetric {
        "The new facet is repeated around the whole symmetric set."
    } else {
        "The new facet is a single index."
    };
    let leave = match input {
        InputStyle::Pointer => "Esc leaves Slice.",
        InputStyle::Touch => "Tap Slice again to leave it.",
    };
    format!(
        "Slice: drag a line across the stone; the part to the right of your drag is cut away. {orbit} {leave}"
    )
}

/// The hint line while a provisional slice tier is on screen: what it is, and how to
/// keep or drop it, worded for `input`.
///
/// A pointer hint names the keys, a touch hint the Keep and Discard buttons. `index` is
/// the tier's index-wheel position, `None` for a tier with no index positions (a table
/// or culet slice at angle 0), which leaves out the `, index N` clause.
#[must_use]
pub fn slice_provisional_hint(
    tier_label: &str,
    facet_count: usize,
    angle_deg: f64,
    index: Option<f64>,
    input: InputStyle,
) -> String {
    let index_clause = index.map_or_else(String::new, |index| {
        format!(", index {}", trimmed(index, 2))
    });
    let finish = match input {
        InputStyle::Pointer => "Enter keeps it, Esc discards it.",
        InputStyle::Touch => "Tap Keep to keep it or Discard to drop it.",
    };
    format!(
        "New tier {tier_label}: {} at {} deg{index_clause}. Drag its handles to adjust; {finish}",
        facets(facet_count),
        trimmed(angle_deg.abs(), 3),
    )
}

/// The toast after Keep commits a provisional slice tier as one undo step.
#[must_use]
pub fn slice_kept_toast(tier_label: &str, facet_count: usize, angle_deg: f64) -> String {
    format!(
        "Kept {tier_label}: {} at {} deg. Undo removes it.",
        facets(facet_count),
        trimmed(angle_deg.abs(), 3)
    )
}

/// The toast after Discard drops a provisional slice tier.
#[must_use]
pub fn slice_discarded_toast(tier_label: &str) -> String {
    format!("Discarded {tier_label}. Nothing was changed.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_relation_hint_names_the_tier_its_relation_and_the_way_out() {
        let hint = angle_follows_relation_hint("P2", "P1 - 2");
        assert_eq!(
            hint,
            "P2 follows a relation (P2 = P1 - 2), so it has no angle handle. \
             Tilt the tier it follows, or edit the relation in the Tier form."
        );
    }

    #[test]
    fn a_table_slice_hint_leaves_out_the_index() {
        assert_eq!(
            slice_provisional_hint("T", 1, 0.0, None, InputStyle::Pointer),
            "New tier T: 1 facet at 0.0 deg. Drag its handles to adjust; Enter keeps it, Esc discards it."
        );
        assert_eq!(
            slice_provisional_hint("T", 1, 0.0, Some(6.0), InputStyle::Pointer),
            "New tier T: 1 facet at 0.0 deg, index 6.0. Drag its handles to adjust; Enter keeps it, Esc discards it."
        );
    }

    // --- wording shared by the front ends ------------------------------------------------

    #[test]
    fn the_live_hint_reads_like_the_spec_example() {
        let hint = drag_live_hint(HandleKind::Angle, "P1", &DragValue::AngleDeg(41.3), 3);
        assert_eq!(hint, "P1 -> 41.3 deg, 3 other tiers follow");
        let one = drag_live_hint(HandleKind::Angle, "P1", &DragValue::AngleDeg(-41.0), 1);
        // A pavilion tier is dragged at -41 but the hint reads the plain number.
        assert_eq!(one, "P1 -> 41.0 deg, 1 other tier follows");
        let alone = drag_live_hint(HandleKind::Depth, "P1", &DragValue::Mast(0.673), 0);
        assert_eq!(alone, "P1 -> mast 0.673");
        let turned = drag_live_hint(HandleKind::Index, "P1", &DragValue::IndexTeeth(-2), 0);
        assert_eq!(turned, "P1 -> 2 teeth back");
    }

    #[test]
    fn the_refused_hint_joins_both_sentences() {
        assert_eq!(
            drag_refused_hint("Step1 -> 81.9 deg", "Step3 would come out at 90.40\u{b0}."),
            "Step1 -> 81.9 deg. Step3 would come out at 90.40\u{b0}."
        );
    }

    #[test]
    fn hover_hints_count_the_tiers_that_meet_by_name() {
        let none = handle_hover_hint(
            HandleKind::Depth,
            "P1",
            0,
            SnapMode::Coarse,
            InputStyle::Pointer,
        );
        assert!(!none.contains("meet"), "{none}");
        let two = handle_hover_hint(
            HandleKind::Depth,
            "P1",
            2,
            SnapMode::Coarse,
            InputStyle::Pointer,
        );
        assert!(two.contains("2 tiers meet it by name"), "{two}");
        let off = handle_hover_hint(
            HandleKind::Angle,
            "P1",
            0,
            SnapMode::Off,
            InputStyle::Pointer,
        );
        assert!(off.contains("Snapping is off"), "{off}");
    }

    #[test]
    fn the_selection_hint_names_the_tier_and_all_three_handles() {
        let hint = handle_select_hint("P1");
        assert!(hint.starts_with("P1 selected."), "{hint}");
        for letter in ["Drag A to tilt", "D to move", "I to turn"] {
            assert!(hint.contains(letter), "{hint}");
        }
    }

    #[test]
    fn every_toast_mentions_undo_and_a_replaced_meet_is_named() {
        let angle = drag_done_toast("P1", &DragValue::AngleDeg(41.3), None);
        assert!(angle.contains("Undo") && angle.contains("41.3"), "{angle}");
        let named = DepthRule::Meet(MeetConstraint::MeetNamed(vec!["P2".to_string()]));
        let depth = drag_done_toast("P1", &DragValue::Mast(0.7), Some(&named));
        assert!(
            depth.contains("Undo") && depth.contains("met P2"),
            "{depth}"
        );
        let index = drag_done_toast("P1", &DragValue::IndexTeeth(3), None);
        assert!(
            index.contains("Undo") && index.contains("3 teeth forward"),
            "{index}"
        );
        let kept = slice_kept_toast("C3", 8, 41.0);
        assert!(kept.contains("Undo") && kept.contains("8 facets"), "{kept}");
        // A pavilion slice (stored at -42.5) reads as 42.5 in the toast and in the live hint.
        let pavilion_toast = drag_done_toast("P2", &DragValue::AngleDeg(-42.5), None);
        assert!(pavilion_toast.contains("to 42.5 deg"), "{pavilion_toast}");
        let pavilion_kept = slice_kept_toast("P2", 8, -42.5);
        assert!(pavilion_kept.contains("at 42.5 deg"), "{pavilion_kept}");
        let pavilion_hint = slice_provisional_hint("P2", 1, -42.5, Some(6.0), InputStyle::Pointer);
        assert!(
            pavilion_hint.contains("1 facet at 42.5 deg, index 6.0"),
            "{pavilion_hint}"
        );
        assert!(slice_mode_hint(true, InputStyle::Pointer).contains("whole symmetric set"));
        assert!(slice_mode_hint(false, InputStyle::Pointer).contains("single index"));
        let provisional = slice_provisional_hint("C3", 1, 41.0, Some(6.0), InputStyle::Pointer);
        assert!(
            provisional.contains("1 facet at 41.0 deg, index 6.0"),
            "{provisional}"
        );
    }

    #[test]
    fn touch_hints_name_no_keys_and_pointer_hints_name_the_keys() {
        let touch = [
            handle_hover_hint(
                HandleKind::Angle,
                "P1",
                0,
                SnapMode::Coarse,
                InputStyle::Touch,
            ),
            handle_hover_hint(
                HandleKind::Depth,
                "P1",
                0,
                SnapMode::Coarse,
                InputStyle::Touch,
            ),
            handle_hover_hint(
                HandleKind::Angle,
                "P1",
                0,
                SnapMode::Fine,
                InputStyle::Touch,
            ),
            handle_hover_hint(
                HandleKind::Depth,
                "P1",
                0,
                SnapMode::Fine,
                InputStyle::Touch,
            ),
            slice_mode_hint(true, InputStyle::Touch),
            slice_mode_hint(false, InputStyle::Touch),
            slice_provisional_hint("C3", 1, 41.0, Some(6.0), InputStyle::Touch),
            slice_provisional_hint("T", 1, 0.0, None, InputStyle::Touch),
        ];
        for hint in touch {
            assert!(
                !hint.contains("Esc") && !hint.contains("Enter") && !hint.contains("Shift"),
                "a touch hint names a key: {hint}"
            );
        }
        let pointer = [
            (
                "Shift",
                handle_hover_hint(
                    HandleKind::Angle,
                    "P1",
                    0,
                    SnapMode::Coarse,
                    InputStyle::Pointer,
                ),
            ),
            (
                "Shift",
                handle_hover_hint(
                    HandleKind::Depth,
                    "P1",
                    0,
                    SnapMode::Coarse,
                    InputStyle::Pointer,
                ),
            ),
            ("Esc", slice_mode_hint(true, InputStyle::Pointer)),
            (
                "Enter",
                slice_provisional_hint("C3", 1, 41.0, Some(6.0), InputStyle::Pointer),
            ),
        ];
        for (key, hint) in pointer {
            assert!(hint.contains(key), "a pointer hint names no {key}: {hint}");
        }
        assert!(!DRAG_CANCEL_SKIPPED_TOAST.contains("Esc"));
        assert!(!DRAG_CANCEL_SKIPPED_TOAST.contains("Escape"));
    }

    #[test]
    fn an_unnamed_tier_starts_a_sentence_with_a_capital() {
        let hint = handle_select_hint("tier 5");
        assert!(hint.starts_with("Tier 5 selected."), "{hint}");
        let relation = angle_follows_relation_hint("tier 5", "P1 - 2");
        assert!(
            relation.starts_with("Tier 5 follows a relation (tier 5 = P1 - 2)"),
            "{relation}"
        );
        let live = drag_live_hint(HandleKind::Angle, "tier 5", &DragValue::AngleDeg(41.3), 0);
        assert_eq!(live, "Tier 5 -> 41.3 deg");
        assert!(handle_select_hint("P2").starts_with("P2 selected."));
    }

    #[test]
    fn a_mast_prints_at_its_stored_precision_and_never_as_minus_zero() {
        let toast = drag_done_toast("P1", &DragValue::Mast(0.6234), None);
        assert_eq!(
            toast,
            "Pinned P1 at mast 0.6234. Undo restores the old depth."
        );
        let tiny = drag_done_toast("P1", &DragValue::Mast(-0.00001), None);
        assert!(tiny.contains("mast 0.0."), "{tiny}");
        assert!(!tiny.contains('-'), "{tiny}");
        let live = drag_live_hint(HandleKind::Depth, "P1", &DragValue::Mast(0.6234), 0);
        assert_eq!(live, "P1 -> mast 0.6234");
        let live_tiny = drag_live_hint(HandleKind::Depth, "P1", &DragValue::Mast(-0.00001), 0);
        assert_eq!(live_tiny, "P1 -> mast 0.0");
    }

    #[test]
    fn the_slice_toasts_are_sentences() {
        assert_eq!(SLICE_CHANGED_TOAST, "Slice discarded: the design changed.");
        assert_eq!(
            SLICE_SELECTION_TOAST,
            "Slice discarded: another tier was selected."
        );
        assert_eq!(SLICE_PREVIEW_TOAST, "Slice discarded: a preview was started.");
        assert_eq!(
            SLICE_NO_DEPTH_HINT,
            "Drag the depth handle inward first: the facet does not touch the stone yet."
        );
    }

    #[test]
    fn a_replaced_clause_is_only_added_to_a_depth_toast() {
        let meet = DepthRule::Meet(MeetConstraint::MeetNamed(vec!["P2".to_string()]));
        let angle = drag_done_toast("P1", &DragValue::AngleDeg(41.3), Some(&meet));
        assert_eq!(angle, "Set P1 to 41.3 deg. Undo restores the old angle.");
        assert!(!angle.contains("met"), "{angle}");
        let index = drag_done_toast("P1", &DragValue::IndexTeeth(2), Some(&meet));
        assert!(!index.contains("met"), "{index}");
        let depth = drag_done_toast("P1", &DragValue::Mast(0.7), Some(&meet));
        assert_eq!(
            depth,
            "Pinned P1 at mast 0.7. Undo restores the old depth. It met P2 before; Undo restores that."
        );
    }
}
