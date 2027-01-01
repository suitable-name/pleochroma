//! "Open variant", Restore Trial and Design Paths share one undoable replacement.
//!
//! The flat tiers, their annotations and the schedule header travel together. Settings outside
//! the schedule have their own edits, and a concave tier enters with its saved identity. The
//! checked editor session evaluates relations before recording a step. Only offer the step if
//! that session delivers exactly the saved design.
//!
//! The Variants view's toolkit-free parts live beside it, so every front end shows the same
//! words over its own store:
//!
//! - [`rows`]: the list rows, names, ages, compare-box entries and the cleaning of names and
//!   notes.
//! - [`form`]: the save, rename, note and delete forms.
//! - [`diff`]: the cutting instructions compared as text ("Compare Text").
//! - [`branch`]: which saved variant the open design came from ("Working From").
//! - [`capture`]: the design at a history step, the rule for what a save keeps, and a stored
//!   variant's text written and read back.
//! - [`landing`]: what the answer of a library action does to the page.
//! - [`texts`]: the sentences the view shows and the labels of its compared pictures.
//! - [`origin`]: where a library action started, and whether its late answer may still apply.

pub mod branch;
pub mod capture;
pub mod diff;
pub mod form;
pub mod landing;
pub mod origin;
mod outside;
mod refusal;
pub mod rows;
pub mod texts;

#[cfg(test)]
mod tests;

use crate::EditorSession;
use outside::OutsideSchedule;
pub use refusal::{ReplacementRefusal, ReplacementSource};
use pleochroma_cut_core::{Design, Edit, History, ScheduleState};
use std::collections::BTreeSet;

fn exact_authoring(design: &Design) -> Result<String, ReplacementRefusal> {
    pleochroma_cut_core::native::design_to_string(
        design,
        None,
        &pleochroma_cut_core::native::DesignExtras::default(),
    )
    .map_err(|error| ReplacementRefusal::Refused(error.to_string()))
}

/// Flat and concave tiers share one id space. Never hand out an id that could reappear on
/// undo, even if an incoming list carries a stale counter.
fn safe_counter(design: &Design) -> Result<u64, ReplacementRefusal> {
    if design.tier_ids.len() != design.tiers.len()
        || design.concave_tier_ids.len() != design.concave_tiers.len()
    {
        return Err(ReplacementRefusal::IdentityMissing);
    }
    let mut held = BTreeSet::new();
    let mut next = design.next_tier_id;
    for &id in design.tier_ids.iter().chain(&design.concave_tier_ids) {
        if !held.insert(id) {
            return Err(ReplacementRefusal::IdentityShared);
        }
        let after = id
            .0
            .checked_add(1)
            .ok_or(ReplacementRefusal::IdentitiesExhausted)?;
        next = next.max(after);
    }
    // A fresh insert has to advance the counter after handing out this id.
    if next == u64::MAX {
        return Err(ReplacementRefusal::IdentitiesExhausted);
    }
    Ok(next)
}

/// Native text and design equality each omit bookkeeping. Also check the driven angles at
/// full precision, so even a small correction made by the session is visible.
fn same_design(a: &Design, b: &Design) -> bool {
    a == b
        && a.tier_ids == b.tier_ids
        && a.tier_relations == b.tier_relations
        && a.tier_targets == b.tier_targets
        && a.tier_notes == b.tier_notes
        && a.cheater_offsets_deg == b.cheater_offsets_deg
        && a.tier_frosting == b.tier_frosting
        && a.tier_surfaces == b.tier_surfaces
        && a.tier_meet_picks == b.tier_meet_picks
        && OutsideSchedule::from(a) == OutsideSchedule::from(b)
        && a.tiers
            .iter()
            .zip(&b.tiers)
            .all(|(left, right)| left.angle_deg.to_bits() == right.angle_deg.to_bits())
}

fn schedule_edit(
    current: &Design,
    current_text: &str,
    variant: &Design,
    next: u64,
) -> Result<Option<Edit>, ReplacementRefusal> {
    // Raising the counter needs a schedule edit even for a concave-only change. The insert
    // holds its own id and does not have to allocate one.
    if next == current.next_tier_id && current.tier_ids == variant.tier_ids {
        let mut probe = variant.clone();
        OutsideSchedule::from(current).copy_to(&mut probe);
        probe.next_tier_id = current.next_tier_id;
        if same_design(current, &probe) && exact_authoring(&probe)? == current_text {
            return Ok(None);
        }
    }
    let mut state = ScheduleState::of(variant);
    state.next_tier_id = next;
    Ok(Some(Edit::ReplaceSchedule(Box::new(state))))
}

/// The words the history shows for opening the variant called `name` (`Open variant "Steeper
/// crown"`), instead of the words of the edit it is made of ("Edit instructions as text").
#[must_use]
pub fn open_label(name: &str) -> String {
    format!("Open variant \"{}\"", name.trim())
}

/// The single edit that restores a saved design and its tier identities.
///
/// `None` if the open design already matches. The id counter stays above every restored id and never
/// decreases, even on undo. A counter difference alone is not an authored change.
///
/// # Errors
///
/// Refuses invalid identities, a different concave frame, designs the native writer cannot
/// save, and any edit that the editor would refuse or apply inexactly. All checks use copies.
/// [`ReplacementRefusal::sentence`] words the reason for the action that asked.
pub fn replacement_edit(
    current: &Design,
    variant: &Design,
) -> Result<Option<Edit>, ReplacementRefusal> {
    let open = OutsideSchedule::from(current);
    let saved = OutsideSchedule::from(variant);
    open.check_frame(&saved)?;
    let prior = safe_counter(current)?;
    let next = prior.max(safe_counter(variant)?);
    let current_text = exact_authoring(current)?;
    let variant_text = exact_authoring(variant)?;
    if current_text == variant_text && same_design(current, variant) {
        if prior != current.next_tier_id {
            return Err(ReplacementRefusal::UnsafeCounter);
        }
        return Ok(None);
    }

    let schedule = schedule_edit(current, &current_text, variant, next)?;
    let mut edits = open.edits_to(&saved, schedule);
    let edit = match edits.len() {
        0 => return Err(ReplacementRefusal::Inexact),
        1 => edits.remove(0),
        _ => Edit::Batch(edits),
    };
    let delivered = checked_design(current, &edit, variant, next)?;
    if exact_authoring(&delivered)? != variant_text {
        return Err(ReplacementRefusal::Inexact);
    }
    Ok(Some(edit))
}

/// The history sees the edit after relation evaluation. Check the actual result separately
/// from serialization, which can omit identities and can reject a broken relation itself.
fn checked_design(
    current: &Design,
    edit: &Edit,
    variant: &Design,
    next: u64,
) -> Result<Design, ReplacementRefusal> {
    let mut scratch = EditorSession::with_history(current.clone(), History::new());
    scratch
        .try_apply_mapped(edit.clone(), None)
        .map_err(|error| ReplacementRefusal::Refused(error.to_string()))?;
    if !same_design(&scratch.design, variant) || scratch.design.next_tier_id != next {
        return Err(ReplacementRefusal::Inexact);
    }
    Ok(scratch.design)
}
