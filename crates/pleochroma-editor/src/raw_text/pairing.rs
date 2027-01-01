//! Pairing the tiers of an edited text with the tiers of the text the design produced, and
//! refusing what the design cannot hold.

use super::{ParsedText, TextProblem, list, same, same_all};
use crate::loading::naming::name_tokens;
use pleochroma_cut_core::Design;
use pleochroma_formats::asc::AscTier;

/// The first index not yet taken for which `matches` holds.
fn first_free(taken: &[bool], matches: impl Fn(usize) -> bool) -> Option<usize> {
    (0..taken.len()).find(|&index| !taken[index] && matches(index))
}

/// Whether two tier lines are equal in every field the text shows: name, angle, indices,
/// mast and notes.
fn same_line(a: &AscTier, b: &AscTier) -> bool {
    a.name() == b.name()
        && same(a.angle_deg, b.angle_deg)
        && same_all(&a.indices, &b.indices)
        && same(a.mast, b.mast)
        && a.notes == b.notes
}

/// For each tier of the edited text, the position of the tier it continues in the text the
/// design produced, or `None` for a tier the text adds.
///
/// Four passes, each only over what the earlier ones left: a line equal in every field, in
/// order; the first unmatched tier of the same non-empty name, preferring one with the same
/// angle and indices (an empty name is no evidence of identity, so unnamed tiers never pair
/// by name); a renamed line with the same angle and indices; and, when the tier count did
/// not change, the tier in the same position (a line edited in more than one place).
pub(super) fn pair_tiers(base: &[AscTier], edited: &[AscTier]) -> Vec<Option<usize>> {
    let mut taken = vec![false; base.len()];
    let mut pairs: Vec<Option<usize>> = vec![None; edited.len()];
    for (pair, tier) in pairs.iter_mut().zip(edited) {
        *pair = first_free(&taken, |i| same_line(&base[i], tier));
        if let Some(index) = *pair {
            taken[index] = true;
        }
    }
    for (pair, tier) in pairs.iter_mut().zip(edited) {
        if pair.is_some() || tier.name().is_empty() {
            continue;
        }
        *pair = first_free(&taken, |i| {
            base[i].name() == tier.name()
                && same(base[i].angle_deg, tier.angle_deg)
                && same_all(&base[i].indices, &tier.indices)
        });
        if pair.is_none() {
            *pair = first_free(&taken, |i| base[i].name() == tier.name());
        }
        if let Some(index) = *pair {
            taken[index] = true;
        }
    }
    for (pair, tier) in pairs.iter_mut().zip(edited) {
        if pair.is_some() {
            continue;
        }
        *pair = first_free(&taken, |i| {
            same(base[i].angle_deg, tier.angle_deg) && same_all(&base[i].indices, &tier.indices)
        });
        if let Some(index) = *pair {
            taken[index] = true;
        }
    }
    if base.len() == edited.len() {
        for (position, pair) in pairs.iter_mut().enumerate() {
            if pair.is_none() && !taken[position] {
                taken[position] = true;
                *pair = Some(position);
            }
        }
    }
    pairs
}

// --- checking the edited text ------------------------------------------------------------

/// How a refusal names the concave tiers of `design`: "the concave tier Groove", or "the
/// concave tiers Groove, Dimple" for several. A tier without a name is "number N" (its place
/// among the concave tiers).
fn concave_tiers_phrase(design: &Design) -> String {
    let names: Vec<String> = design
        .concave_tiers
        .iter()
        .enumerate()
        .map(|(position, concave)| {
            if concave.name.is_empty() {
                format!("number {}", position + 1)
            } else {
                concave.name.clone()
            }
        })
        .collect();
    let noun = if names.len() == 1 { "tier" } else { "tiers" };
    format!("the concave {noun} {}", list(&names))
}

/// Refuses a gear change, at the gear line, while the design has concave tiers.
///
/// Concave tiers are footnotes, not text, so the text cannot move their tooth numbers. A tooth
/// number is a different angle on a different gear (index 24 is 90 degrees on 96 teeth and 45
/// on 192), so a new gear would leave them misplaced or off the wheel. The design settings
/// remap them together with the flat tiers, so the refusal points there.
fn check_concave_gear(
    design: &Design,
    base: &ParsedText,
    edited: &ParsedText,
) -> Result<(), TextProblem> {
    let gear = edited.schedule.gear_teeth_abs();
    let was = base.schedule.gear_teeth_abs();
    if gear == was || design.concave_tiers.is_empty() {
        return Ok(());
    }
    Err(TextProblem::at(
        edited.gear_line,
        format!(
            "The gear cannot change in the text while the design has {}. Concave tooth numbers \
             are not in the text, so they cannot follow a new gear: on the {gear}-tooth gear \
             they would keep the same numbers and sit at a different angle. Change the gear in \
             the design settings instead (that moves them too), or keep {was} teeth.",
            concave_tiers_phrase(design)
        ),
    ))
}

/// Refuses what the parser accepts but the design cannot hold, with the tier's line: an
/// angle outside -90 to 90 degrees, an index off the gear, a name a concave tier already
/// has, and (at the gear line) any change of the gear while the design has concave tiers.
/// A value the text did not change is not checked (a catalogue design may carry values
/// outside these ranges): the angle and the name are checked only when the text changed
/// or added them. Indices are checked when the text changed them, and again on every line
/// when the gear changed, except the placeholder index the writer puts on a tier without
/// indices (the culet): a line whose index list is still the base line's keeps its
/// design tier's empty list and is not refused for being off a smaller gear.
pub(super) fn check_edited(
    design: &Design,
    base: &ParsedText,
    edited: &ParsedText,
    pairs: &[Option<usize>],
) -> Result<(), TextProblem> {
    check_concave_gear(design, base, edited)?;
    let gear = edited.schedule.gear_teeth_abs();
    let gear_changed = gear != base.schedule.gear_teeth_abs();
    for (position, (tier, pair)) in edited.schedule.tiers.iter().zip(pairs).enumerate() {
        let line = edited.tier_line(position);
        let before = pair.map(|index| &base.schedule.tiers[index]);
        let angle_is_new = before.is_none_or(|b| !same(b.angle_deg, tier.angle_deg));
        if angle_is_new && !(-90.0..=90.0).contains(&tier.angle_deg) {
            return Err(TextProblem::at(
                line,
                format!(
                    "The angle {} is outside the range -90 to 90 degrees.",
                    tier.angle_deg
                ),
            ));
        }
        // The writer writes the gear's tooth count as the index of a tier without indices
        // (a culet). That number is a placeholder, not a value of the design: a line whose
        // index list is still the base line's is skipped while the design tier has none.
        let placeholder = pair.is_some_and(|index| {
            design.tiers[index].indices.is_empty()
                && same_all(&base.schedule.tiers[index].indices, &tier.indices)
        });
        let indices_are_new =
            gear_changed || before.is_none_or(|b| !same_all(&b.indices, &tier.indices));
        if indices_are_new
            && !placeholder
            && let Some(bad) = tier
                .indices
                .iter()
                .find(|index| !(0.0..=f64::from(gear)).contains(*index))
        {
            return Err(TextProblem::at(
                line,
                format!(
                    "The index {bad} is not on the {gear}-tooth gear. Indices run from 0 to {gear}."
                ),
            ));
        }
        let names_are_new = before.is_none_or(|b| b.names() != tier.names());
        if names_are_new
            && let Some(clash) = design
                .concave_tiers
                .iter()
                .map(|concave| concave.name.trim())
                .find(|&wanted| {
                    name_tokens(tier.name()).any(|name| name.eq_ignore_ascii_case(wanted))
                })
        {
            return Err(TextProblem::at(
                line,
                format!("The name {clash} belongs to a concave tier. Pick another name."),
            ));
        }
    }
    Ok(())
}
