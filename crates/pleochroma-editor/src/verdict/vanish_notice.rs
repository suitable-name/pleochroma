//! The vanished-facet notice: what an edit cut away, compared across two verdicts.
//!
//! [`vanish_snapshot`] reads the vanished facets off a design's verdict inputs, one
//! [`VanishEntry`] per tier that has any, and lists every tier the design has in
//! [`VanishSnapshot::present`]. [`vanish_notice`] compares the snapshot from before an edit
//! with the one after it, by [`TierId`] (a tier keeps its id when it moves in the schedule, so
//! a reorder is not mistaken for a new loss), and words what grew. Both are pure, so a desktop
//! or web caller keeps the baseline snapshot and decides when to compare.

use super::{VerdictInputs, label_of};
use pleochroma_cut_core::{Design, ManufacturabilityWarning, TierId};
use std::collections::BTreeSet;

/// The vanished facets of one verdict, per tier, and the tiers the design had.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VanishSnapshot {
    /// The tiers that have at least one vanished facet, in schedule order.
    pub tiers: Vec<VanishEntry>,
    /// The ids of every tier the design had when the snapshot was taken. A tier missing here
    /// was added by the edit and is never said to have been cut away. The default (empty) is
    /// read as a snapshot of a design whose tiers were all present.
    pub present: BTreeSet<TierId>,
}

/// One tier's vanished facets in a [`VanishSnapshot`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VanishEntry {
    /// The tier's stable id, the key the before/after comparison matches on.
    pub id: TierId,
    /// The tier's position in `design.tiers` when the snapshot was taken.
    pub index: usize,
    /// What a person reads for the tier: its display name, its own name, or `tier N`.
    pub label: String,
    /// How many of the tier's facets do not reach the stone's surface.
    pub vanished: usize,
    /// How many facets the tier has.
    pub total: usize,
}

/// The notice for newly vanished facets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VanishNotice {
    /// The sentence the banner shows.
    pub text: String,
    /// The position of the first affected tier, for "Select".
    pub select_tier: usize,
    /// That tier's label, the `{tier}` of the button text `Select {tier}`.
    pub select_label: String,
}

/// The vanished facets of `design` as `inputs` report them
/// ([`ManufacturabilityWarning::VanishingFacet`]).
///
/// The entry's id is the design's id for the tier's position, falling back to the id the finding
/// carries; its label follows the verdict's naming ([`VerdictInputs::tier_names`]), with an
/// unnamed tier reading `tier N`. Entries are in schedule order. `present` holds the id of every
/// tier in `design.tiers`.
#[must_use]
pub fn vanish_snapshot(design: &Design, inputs: &VerdictInputs) -> VanishSnapshot {
    let mut tiers: Vec<VanishEntry> = inputs
        .warnings
        .iter()
        .filter_map(|warning| {
            let ManufacturabilityWarning::VanishingFacet {
                tier_index,
                tier_id,
                tier_name,
                vanished,
                total,
            } = warning
            else {
                return None;
            };
            if *vanished == 0 {
                return None;
            }
            let shown = inputs
                .tier_names
                .get(*tier_index)
                .filter(|shown| !shown.trim().is_empty());
            let label = shown.map_or_else(
                || {
                    if tier_name.trim().is_empty() {
                        // `label_of` gives "tier N"; the notice reads mid-sentence.
                        label_of(tier_name, *tier_index).to_lowercase()
                    } else {
                        tier_name.clone()
                    }
                },
                Clone::clone,
            );
            Some(VanishEntry {
                id: design.tier_id_at(*tier_index).unwrap_or(*tier_id),
                index: *tier_index,
                label,
                vanished: *vanished,
                total: *total,
            })
        })
        .collect();
    tiers.sort_by_key(|entry| entry.index);
    let present = (0..design.tiers.len())
        .filter_map(|index| design.tier_id_at(index))
        .collect();
    VanishSnapshot { tiers, present }
}

/// The notice for what vanished between `before` and `after` across an edit.
///
/// It covers the tiers whose `vanished` count grew, matched by id, for the tiers the design
/// had before the edit ([`VanishSnapshot::present`]; an empty `present` is read as every tier
/// present).
///
/// `None` when nothing new vanished: no tier grew, because the set is unchanged, shrank, or only
/// lost tiers that were removed.
///
/// The wording counts what this edit cut away, `after.vanished - before.vanished` per tier, and
/// never says a tier the edit added was cut away:
///
/// - one tier, every facet gone, none gone before: `This cut away P2.` (one facet) or
///   `This cut away P2: all 8 of its facets.`;
/// - one tier, every facet gone, some gone before: `This cut away the last 6 of the 8 facets of
///   P2.`;
/// - one tier, some facets: `This cut away 2 of the 8 facets of P2.`;
/// - two or three tiers: `This cut away P2, P3 and P4.`;
/// - more: `This cut away P2, P3 and 3 more tiers.`
///
/// A tier that was not in the design before the edit is never said to be cut away: it reads
/// `P9 does not reach the stone's surface yet.` (or `P9 and P10 do not reach ...`), after the
/// cut sentence when the edit cut away facets too and alone otherwise. `select_tier` is the
/// first cut tier, or the first added tier when the edit cut nothing away.
#[must_use]
pub fn vanish_notice(before: &VanishSnapshot, after: &VanishSnapshot) -> Option<VanishNotice> {
    let (cut, added) = growth(before, after);
    let mut sentences: Vec<String> = Vec::new();
    if !cut.is_empty() {
        sentences.push(cut_sentence(&cut));
    }
    if !added.is_empty() {
        sentences.push(reach_sentence(&added));
    }
    let select = cut
        .first()
        .map(|growth| growth.entry)
        .or_else(|| added.first().copied())?;
    Some(VanishNotice {
        text: sentences.join(" "),
        select_tier: select.index,
        select_label: select.label.clone(),
    })
}

/// One tier that lost facets in this edit: the entry, how many it lost now (`gain`) and how
/// many were gone before (`was`).
struct Growth<'a> {
    entry: &'a VanishEntry,
    gain: usize,
    was: usize,
}

/// The entries that grew between `before` and `after`, split into the tiers the edit cut away
/// (present before) and the tiers the edit added (not in `before.present`).
fn growth<'a>(
    before: &VanishSnapshot,
    after: &'a VanishSnapshot,
) -> (Vec<Growth<'a>>, Vec<&'a VanishEntry>) {
    let was_present = |id: TierId| before.present.is_empty() || before.present.contains(&id);
    let mut cut = Vec::new();
    let mut added = Vec::new();
    for entry in &after.tiers {
        let was = before
            .tiers
            .iter()
            .find(|old| old.id == entry.id)
            .map_or(0, |old| old.vanished);
        let Some(gain) = entry.vanished.checked_sub(was).filter(|gain| *gain > 0) else {
            continue;
        };
        if was_present(entry.id) {
            cut.push(Growth { entry, gain, was });
        } else {
            added.push(entry);
        }
    }
    (cut, added)
}

/// The sentence for the tiers this edit cut away.
fn cut_sentence(cut: &[Growth<'_>]) -> String {
    if let [only] = cut {
        one_tier_text(only.entry, only.gain, only.was)
    } else {
        let names: Vec<&str> = cut
            .iter()
            .map(|growth| growth.entry.label.as_str())
            .collect();
        format!("This cut away {}.", names_list(&names))
    }
}

/// The sentence for one tier that lost `gain` facets in this edit, `was` of them gone before.
fn one_tier_text(entry: &VanishEntry, gain: usize, was: usize) -> String {
    let label = &entry.label;
    if entry.vanished >= entry.total {
        if was > 0 {
            format!(
                "This cut away the last {gain} of the {} facets of {label}.",
                entry.total
            )
        } else if entry.total <= 1 {
            format!("This cut away {label}.")
        } else {
            format!("This cut away {label}: all {} of its facets.", entry.total)
        }
    } else {
        format!(
            "This cut away {gain} of the {} facets of {label}.",
            entry.total
        )
    }
}

/// The sentence for the tiers the edit added whose facets do not reach the stone.
fn reach_sentence(added: &[&VanishEntry]) -> String {
    let names: Vec<&str> = added.iter().map(|entry| entry.label.as_str()).collect();
    let verb = if names.len() == 1 { "does" } else { "do" };
    format!(
        "{} {verb} not reach the stone's surface yet.",
        names_list(&names)
    )
}

/// The labels of `names` as a list: `A`, `A and B`, `A, B and C`, or `A, B and 3 more tiers`.
fn names_list(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [only] => (*only).to_string(),
        [a, b] => format!("{a} and {b}"),
        [a, b, c] => format!("{a}, {b} and {c}"),
        [a, b, rest @ ..] => format!("{a}, {b} and {} more tiers", rest.len()),
    }
}
