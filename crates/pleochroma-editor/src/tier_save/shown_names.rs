//! # The names a Meets list is typed in
//!
//! The tier table shows a tier that has no name, or an old-style label (`1`, `A`), by its code
//! (`P1`, `C1`), and a cutter types what the table shows. The solver reads names, and a code
//! is no name. So a save reads the typed list the way the table shows the tiers
//! ([`meets_as_stored`]), and the Meets field shows a stored list the same way
//! ([`meets_as_shown`]). The Name field of such a tier holds its code as well, and the code
//! coming back is no new name ([`as_stored`]). So a save renames no tier that nobody renamed,
//! and the notes of the design's file go on finding the tiers by the labels the file gave
//! them. Only a tier that no name reaches gets one: the code it is shown by
//! ([`super::tier_save_edit`]).

use crate::{loading::naming::name_tokens, tier_label::flat_labels};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{ConstraintTier, Design, TierLabelInfo, is_legacy_123_abc};

/// Whether the tier table shows `tier` by its code and not by a name of its own: its trimmed
/// name is empty or an old-style label (`1`, `A`). The rule of the table's NAME column
/// (`crate::tier_label`).
pub(super) fn shown_by_code(tier: &ConstraintTier) -> bool {
    crate::tier_label::shows_code(tier)
}

/// The first tier bearing the editor's trimmed token, preferring exact case.
fn first_tier_named(design: &Design, name: &str) -> Option<usize> {
    design
        .tiers
        .iter()
        .position(|tier| name_tokens(&tier.name).any(|own| own == name))
        .or_else(|| {
            design
                .tiers
                .iter()
                .position(|tier| name_tokens(&tier.name).any(|own| own.eq_ignore_ascii_case(name)))
        })
}

/// The tier with the code `entry` among `codes` (one per flat tier of `design`) that the table
/// shows by its code. `None` when a tier, flat or concave, bears `entry` as a name of its own.
pub(super) fn shown_as_in(design: &Design, codes: &[TierLabelInfo], entry: &str) -> Option<usize> {
    let entry = entry.trim();
    if entry.is_empty() {
        return None;
    }
    let is_a_name = design
        .tiers
        .iter()
        .flat_map(|tier| name_tokens(&tier.name))
        .chain(design.concave_tiers.iter().map(|tier| tier.name.trim()))
        .any(|name| name.eq_ignore_ascii_case(entry));
    if is_a_name {
        return None;
    }
    codes
        .iter()
        .zip(&design.tiers)
        .position(|(label, tier)| shown_by_code(tier) && label.code.eq_ignore_ascii_case(entry))
}

/// The tier that the tier table shows as `entry`.
///
/// That is a tier the table shows by its code (one without a name, or with an old-style label)
/// whose code is `entry`; case does not matter. `None` when a tier, flat or concave, bears
/// `entry` as a name of its own, because a name always wins, as it does in the solver's name
/// resolver; and when no tier is shown under that code.
#[must_use]
pub fn tier_shown_as(design: &Design, entry: &str) -> Option<usize> {
    shown_as_in(design, &flat_labels(&design.tiers), entry)
}

/// The name of its own under which the solver finds tier `at`. `None` for a tier without a
/// name, and for one whose name an earlier tier bears as well.
fn own_name(design: &Design, at: usize) -> Option<&str> {
    // The form compares trimmed aliases, but the solver binds the stored spelling.
    let stored = design.tiers.get(at)?.name.as_str();
    let token = stored.trim();
    (!token.is_empty() && first_tier_named(design, token) == Some(at)).then_some(stored)
}

/// A Meets constraint as typed, read the way the tier table shows the tiers.
///
/// The solver reads names, and a code is no name. On a design whose file numbers the girdle
/// among the pavilion tiers (`1`, the girdle `2`, `3`, `4`) the solver reads `P3` as the
/// pavilion tier named `3`, which the table shows as `P2`. So an entry that is the code the
/// table shows a tier by ([`tier_shown_as`]) becomes that tier's own name. An entry for a tier
/// that no name reaches stays as typed; [`super::tier_save_edit`] gives that tier the code as its
/// name in the same undo step. Every other entry stays as it is, and a repeat is dropped.
///
/// Reading a constraint twice changes nothing more, so a caller may read one before it
/// compares it with the stored one.
#[must_use]
pub fn meets_as_stored(design: &Design, constraint: MeetConstraint) -> MeetConstraint {
    let entries = match constraint {
        MeetConstraint::MeetNamed(entries) => entries,
        other => return other,
    };
    let codes = flat_labels(&design.tiers);
    let mut names: Vec<String> = Vec::with_capacity(entries.len());
    for entry in entries {
        let name = shown_as_in(design, &codes, &entry)
            .and_then(|at| own_name(design, at))
            .map_or(entry, str::to_owned);
        if !names.contains(&name) {
            names.push(name);
        }
    }
    MeetConstraint::MeetNamed(names)
}

/// A tier as the form hands it over, with what the form shows read back as what the design
/// stores.
///
/// The Meets list is read by [`meets_as_stored`]. The Name field of a tier that the table
/// shows by its code is seeded with that code, so the code coming back for the tier at `index`
/// is no new name: the tier keeps the label its file gave it, and the notes of the file that
/// use the label go on finding it. A tier without a name does take the code (a name is what
/// lets other tiers meet it), and so does a new tier (`index < 0`).
///
/// Reading a tier twice changes nothing more, so a caller may read one before it compares it
/// with the stored one.
#[must_use]
pub fn as_stored(design: &Design, index: i32, mut tier: ConstraintTier) -> ConstraintTier {
    tier.constraint = meets_as_stored(design, tier.constraint);
    restore_label(design, index, tier)
}

/// Read just the name when a target overrides a dormant Meets list.
pub(super) fn restore_label(
    design: &Design,
    index: i32,
    mut tier: ConstraintTier,
) -> ConstraintTier {
    let label = usize::try_from(index).ok().and_then(|at| {
        let current = design.tiers.get(at)?;
        let label = current.name.trim();
        let code = flat_labels(&design.tiers).into_iter().nth(at)?.code;
        (!label.is_empty()
            && is_legacy_123_abc(label)
            && tier.name.trim().eq_ignore_ascii_case(&code))
        .then(|| current.name.clone())
    });
    if let Some(label) = label {
        tier.name = label;
    }
    tier
}

/// A stored Meets constraint as the tier form shows it: the reverse of [`meets_as_stored`].
///
/// A name that is the own name of a tier the table shows by its code is shown as that code,
/// when typing the code leads back to exactly that name and no tier bears it as a real name.
/// `None` when the constraint is shown as it is stored. Computes the codes once for the call;
/// a bulk caller passes its own list to [`meets_as_shown_with`].
#[must_use]
pub fn meets_as_shown(design: &Design, constraint: &MeetConstraint) -> Option<MeetConstraint> {
    meets_as_shown_with(design, &flat_labels(&design.tiers), constraint)
}

/// [`meets_as_shown`] with the tier table's code list `codes` (from
/// the tier label module's `flat_labels`) already computed.
pub fn meets_as_shown_with(
    design: &Design,
    codes: &[TierLabelInfo],
    constraint: &MeetConstraint,
) -> Option<MeetConstraint> {
    let MeetConstraint::MeetNamed(names) = constraint else {
        return None;
    };
    // For each name, the tier it is the own name of, when the table shows that tier by its
    // code.
    let own_tiers: Vec<Option<usize>> = names
        .iter()
        .map(|name| {
            first_tier_named(design, name.trim()).filter(|&at| {
                design.tiers.get(at).is_some_and(shown_by_code)
                    && own_name(design, at) == Some(name.as_str())
            })
        })
        .collect();
    if own_tiers.iter().all(Option::is_none) {
        return None;
    }
    let mut shown: Vec<String> = Vec::with_capacity(names.len());
    let mut changed = false;
    for (name, at) in names.iter().zip(own_tiers) {
        let code = at
            .and_then(|at| codes.get(at).map(|label| (at, label.code.as_str())))
            .filter(|&(at, code)| shown_as_in(design, codes, code) == Some(at))
            .map(|(_, code)| code);
        changed |= code.is_some();
        shown.push(code.map_or_else(|| name.clone(), str::to_owned));
    }
    changed.then_some(MeetConstraint::MeetNamed(shown))
}

#[cfg(test)]
mod tests;
