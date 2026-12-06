//! The tier inspector's Save/Add Tier: which `Edit` a parsed tier form becomes.
//!
//! Shared by the desktop and the web inspector, so both save a tier the same way: a new tier
//! inserts right after the selected row, an existing tier modifies itself in place, and a
//! depth / girdle-thickness / table-width target is written (or cleared) in the same undo
//! step. A picked meet corner is cleared in that step too when the save changes the tier's
//! Meets constraint.
//!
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
//! ([`tier_save_edit`]).

use crate::manipulate::{dependents::rename_dependant_edits, tiers_meeting};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{
    ConstraintTier, Design, Edit, TierLabelInfo, TierTarget, compute_tier_labels,
    design::ConcaveTier, is_legacy_123_abc,
};

/// Every name a tier other than the one at `excluded_index` goes by.
///
/// The names are every other tier's own name tokens (`ConstraintTier::names()`, split on `/`),
/// and the code the tier table shows for every other tier that has no name or an old-style
/// label ([`tier_shown_as`]): a new name that repeated such a code would put two rows of the
/// same reading into the table. Feeds `TierFormFields::other_tier_names`, so `parse_tier_form`
/// can reject a clash and a new tier left unnamed gets a free name. `excluded_index < 0` (a
/// brand-new tier) excludes nothing, since there is no existing row to exempt.
///
/// Concave tier names are always included: a flat tier may not share a name with a
/// concave one (`Design::validate_concave_tiers` rejects it on every load).
#[must_use]
pub fn other_tier_names_excluding(design: &Design, excluded_index: i32) -> Vec<String> {
    let excluded = usize::try_from(excluded_index).ok();
    let shown_codes = design
        .tiers
        .iter()
        .zip(compute_tier_labels(&design.tiers))
        .enumerate()
        .filter(|&(i, (tier, _))| excluded != Some(i) && shown_by_code(tier))
        .map(|(_, (_, label))| label.code);
    design
        .tiers
        .iter()
        .enumerate()
        .filter(|&(i, _)| excluded != Some(i))
        .flat_map(|(_, tier)| tier.names().into_iter().map(str::to_string))
        .chain(
            design
                .concave_tiers
                .iter()
                .filter(|tier| !tier.name.is_empty())
                .map(|tier| tier.name.clone()),
        )
        .chain(shown_codes)
        .collect()
}

/// Why saving `new_name` on the existing tier `index` must be refused: the tier is
/// being left unnamed while other tiers still meet it by name.
///
/// [`tier_save_edit`] follows a rename by rewriting those tiers' `MeetNamed` lists, but
/// an unnamed tier cannot be a meet target, so there is no name to rewrite them to and
/// their references would dangle. A caller shows this message instead of saving.
/// `None` when the save is safe: a new tier (`index < 0`), a name that is not blank, or
/// a tier nobody meets by name.
#[must_use]
pub fn unnaming_blocked_message(design: &Design, index: i32, new_name: &str) -> Option<String> {
    let index = usize::try_from(index).ok()?;
    if !new_name.trim().is_empty() {
        return None;
    }
    let old = design.tiers.get(index)?;
    let dependants = tiers_meeting(design, index);
    if dependants.is_empty() {
        return None;
    }
    let labels: Vec<String> = dependants
        .iter()
        .filter_map(|&i| {
            design
                .tiers
                .get(i)
                .map(|tier| crate::session::tier_nudge_label(tier, i))
        })
        .collect();
    Some(format!(
        "Cannot clear the name '{}': {} meet it by name. Change those tiers first.",
        old.name,
        labels.join(", ")
    ))
}

/// Whether the tier table shows `tier` by its code and not by a name of its own: it has no
/// name, or an old-style label (`1`, `A`). The rule of the table's NAME column
/// (`crate::view_model`).
fn shown_by_code(tier: &ConstraintTier) -> bool {
    let name = tier.name.trim();
    name.is_empty() || is_legacy_123_abc(name)
}

/// The first tier bearing `name`, exactly or else without regard to case: the tier the
/// solver's name resolver reads a plain name as.
fn first_tier_named(design: &Design, name: &str) -> Option<usize> {
    design
        .tiers
        .iter()
        .position(|tier| tier.names().contains(&name))
        .or_else(|| {
            design.tiers.iter().position(|tier| {
                tier.names()
                    .iter()
                    .any(|own| own.eq_ignore_ascii_case(name))
            })
        })
}

/// The tier with the code `entry` among `codes` (one per flat tier of `design`) that the table
/// shows by its code. `None` when a tier, flat or concave, bears `entry` as a name of its own.
fn shown_as_in(design: &Design, codes: &[TierLabelInfo], entry: &str) -> Option<usize> {
    let entry = entry.trim();
    if entry.is_empty() {
        return None;
    }
    let is_a_name = design
        .tiers
        .iter()
        .flat_map(ConstraintTier::names)
        .chain(design.concave_tiers.iter().map(|tier| tier.name.as_str()))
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
    shown_as_in(design, &compute_tier_labels(&design.tiers), entry)
}

/// The name of its own under which the solver finds tier `at`. `None` for a tier without a
/// name, and for one whose name an earlier tier bears as well.
fn own_name(design: &Design, at: usize) -> Option<&str> {
    let name = design.tiers.get(at)?.name.trim();
    (!name.is_empty() && first_tier_named(design, name) == Some(at)).then_some(name)
}

/// A Meets constraint as typed, read the way the tier table shows the tiers.
///
/// The solver reads names, and a code is no name. On a design whose file numbers the girdle
/// among the pavilion tiers (`1`, the girdle `2`, `3`, `4`) the solver reads `P3` as the
/// pavilion tier named `3`, which the table shows as `P2`. So an entry that is the code the
/// table shows a tier by ([`tier_shown_as`]) becomes that tier's own name. An entry for a tier
/// that no name reaches stays as typed; [`tier_save_edit`] gives that tier the code as its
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
    let codes = compute_tier_labels(&design.tiers);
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
    let label = usize::try_from(index).ok().and_then(|at| {
        let current = design.tiers.get(at)?;
        let label = current.name.trim();
        let code = compute_tier_labels(&design.tiers).into_iter().nth(at)?.code;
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
/// when typing the code leads back to exactly that name. `None` when the constraint is shown
/// as it is stored.
#[must_use]
pub fn meets_as_shown(design: &Design, constraint: &MeetConstraint) -> Option<MeetConstraint> {
    let MeetConstraint::MeetNamed(names) = constraint else {
        return None;
    };
    // For each name, the tier it is the own name of, when the table shows that tier by its
    // code.
    let own_tiers: Vec<Option<usize>> = names
        .iter()
        .map(|name| {
            first_tier_named(design, name).filter(|&at| {
                design.tiers.get(at).is_some_and(shown_by_code)
                    && own_name(design, at) == Some(name.as_str())
            })
        })
        .collect();
    if own_tiers.iter().all(Option::is_none) {
        return None;
    }
    let codes = compute_tier_labels(&design.tiers);
    let mut shown: Vec<String> = Vec::with_capacity(names.len());
    let mut changed = false;
    for (name, at) in names.iter().zip(own_tiers) {
        let code = at
            .and_then(|at| codes.get(at).map(|label| (at, label.code.as_str())))
            .filter(|&(at, code)| shown_as_in(design, &codes, code) == Some(at))
            .map(|(_, code)| code);
        changed |= code.is_some();
        shown.push(code.map_or_else(|| name.clone(), str::to_owned));
    }
    changed.then_some(MeetConstraint::MeetNamed(shown))
}

/// The tiers that `tier`'s Meets list reaches only under the code the table shows them by
/// ([`tier_shown_as`]), each with that code: it becomes the tier's name, so the solver can
/// find it. `saved` is the row being saved (none for a new tier); a tier does not name itself.
fn tiers_to_name(
    design: &Design,
    saved: Option<usize>,
    tier: &ConstraintTier,
) -> Vec<(usize, String)> {
    let MeetConstraint::MeetNamed(entries) = &tier.constraint else {
        return Vec::new();
    };
    let codes = compute_tier_labels(&design.tiers);
    let mut targets: Vec<(usize, String)> = Vec::new();
    for entry in entries {
        if let Some(at) = shown_as_in(design, &codes, entry)
            && Some(at) != saved
            && targets.iter().all(|&(seen, _)| seen != at)
            && let Some(label) = codes.get(at)
        {
            targets.push((at, label.code.clone()));
        }
    }
    targets
}

/// Gives each tier of `targets` its code as its name, within `steps`: the edits of one save
/// that adds and removes no tier, so every position is the design's.
///
/// A tier that a step already rewrites is named in that step, so neither change undoes the
/// other; any other tier gets a step of its own.
fn name_tiers(design: &Design, steps: &mut Vec<Edit>, targets: Vec<(usize, String)>) {
    for (at, code) in targets {
        let rewritten = steps
            .iter()
            .rposition(|step| matches!(step, Edit::ModifyTier { index, .. } if *index == at));
        if let Some(position) = rewritten {
            if let Some(Edit::ModifyTier { tier, .. }) = steps.get_mut(position) {
                tier.name = code;
            }
        } else if let Some(current) = design.tiers.get(at) {
            let mut named = current.clone();
            named.name = code;
            steps.push(Edit::ModifyTier {
                index: at,
                tier: named,
            });
        }
    }
}

/// A tier save's edit and the index the saved tier ends up at.
///
/// A new tier (`index < 0`) inserts right after `selected` (the currently selected row)
/// instead of always appending -- an out-of-range or absent selection falls back to
/// appending at the end -- while an existing tier (`index >= 0`) simply modifies itself in
/// place.
///
/// The tier is read the way the tier table shows the tiers ([`as_stored`]): its Meets list,
/// and a Name field that only holds the code the tier is shown by. A tier that the list
/// reaches only under the code it is shown by gets that code as its name in the same
/// `Edit::Batch`, before a new tier is added, so one undo reverts all of it.
///
/// Renaming an existing tier also rewrites the `MeetNamed` lists of the tiers that meet
/// it by name ([`rename_dependant_edits`]), in the same `Edit::Batch` so one undo reverts
/// both; a save that keeps the name, or that nobody meets, stays a plain
/// `Edit::ModifyTier`. Saving a tier unnamed is the one rename this cannot follow -- see
/// [`unnaming_blocked_message`].
///
/// A tier that has a picked meet corner ([`Design::tier_meet_pick`]) and is saved with a
/// different Meets constraint (another kind, other names, another order of the names) gets
/// `Edit::SetTierMeetPick { pick: None }` appended to the same batch: the pick belongs to the
/// constraint it was made with, so one undo brings both back. A save that keeps the constraint
/// keeps the pick.
#[must_use]
pub fn tier_save_edit(
    design: &Design,
    index: i32,
    tier: ConstraintTier,
    selected: Option<usize>,
) -> (usize, Edit) {
    let tier = as_stored(design, index, tier);
    let to_name = tiers_to_name(design, usize::try_from(index).ok(), &tier);
    if index < 0 {
        let append_index = design.tiers.len();
        let insert_after_selected = selected
            .filter(|&i| i < append_index)
            .map_or(append_index, |i| i + 1);
        let add = Edit::AddTier {
            index: insert_after_selected,
            tier,
        };
        if to_name.is_empty() {
            return (insert_after_selected, add);
        }
        // The tiers are named first, while their positions are still the design's.
        let mut steps = Vec::with_capacity(to_name.len() + 1);
        name_tiers(design, &mut steps, to_name);
        steps.push(add);
        (insert_after_selected, Edit::Batch(steps))
    } else {
        let index = index.cast_unsigned() as usize;
        let clears_pick = design.tier_meet_pick(index).is_some()
            && design
                .tiers
                .get(index)
                .is_some_and(|current| current.constraint != tier.constraint);
        let dependant_rewrites = rename_dependant_edits(design, index, &tier.name);
        let modify = Edit::ModifyTier { index, tier };
        if dependant_rewrites.is_empty() && !clears_pick && to_name.is_empty() {
            (index, modify)
        } else {
            let mut steps = vec![modify];
            steps.extend(dependant_rewrites);
            name_tiers(design, &mut steps, to_name);
            if clears_pick {
                steps.push(Edit::SetTierMeetPick { index, pick: None });
            }
            (index, Edit::Batch(steps))
        }
    }
}

/// [`tier_save_edit`], extended for depth / girdle-thickness / table-width targets.
///
/// Wraps its edit in an [`Edit::Batch`] with [`Edit::SetTierTarget`] whenever `target`
/// is `Some`, or whenever the tier CURRENTLY at `index` already carries one -- which
/// must then be explicitly cleared (`Edit::SetTierTarget { target: None }`) the moment
/// the cutter saves with a plain Meets kind (0/1/2), or it would silently keep
/// resolving against a target the form no longer shows. A brand-new tier (`index < 0`)
/// never has one to clear.
#[must_use]
pub fn tier_save_edit_with_target(
    design: &Design,
    index: i32,
    tier: ConstraintTier,
    target: Option<TierTarget>,
    selected: Option<usize>,
) -> (usize, Edit) {
    let had_target = usize::try_from(index)
        .ok()
        .and_then(|i| design.tier_target(i))
        .is_some();
    let (dirty_index, edit) = tier_save_edit(design, index, tier, selected);
    let edit = if target.is_some() || had_target {
        Edit::Batch(vec![
            edit,
            Edit::SetTierTarget {
                index: dirty_index,
                target,
            },
        ])
    } else {
        edit
    };
    (dirty_index, edit)
}

/// The edit that saves a concave tier form: `Edit::AddConcaveTier` appending the tier
/// when `index` is `None` (a new tier), `Edit::ModifyConcaveTier` replacing the tier at
/// `index` otherwise.
///
/// A new concave tier appends rather than inserting after a selection: concave tiers
/// are cut in storage order within their section, so the author places one by
/// moving it afterwards. There is no rename rewrite as for flat tiers (nothing meets a
/// concave tier by name) and no target to carry. Lives here, in the GUI-free crate, so
/// the desktop and the web app save a concave tier identically.
#[must_use]
pub const fn concave_tier_save_edit(
    design: &Design,
    index: Option<usize>,
    tier: ConcaveTier,
) -> Edit {
    match index {
        None => Edit::AddConcaveTier {
            index: design.concave_tiers.len(),
            tier,
        },
        Some(index) => Edit::ModifyConcaveTier { index, tier },
    }
}

/// Why the concave form must refuse `name` for the concave tier at `existing`.
///
/// `existing` is `None` for a new tier. The reason is that another tier, flat or concave,
/// already holds the name; the result is `None` when the name is free or blank (an unnamed
/// tier is exempt, as for flat tiers).
///
/// The cutting sheet, the `.asc` footnotes and the cutting-mode pages tell tiers apart by
/// name, so two tiers sharing one would read as one step printed twice. The comparison
/// ignores case, like the flat form's own rule ([`other_tier_names_excluding`]). The message
/// starts like the flat form's, so `tier_form_error_field` puts the red border on the name.
/// Not an `Edit` rule: an edit that refused a repeat would also refuse replays of data that
/// already holds one (a saved variant, the undo of a rename).
#[must_use]
pub fn concave_name_clash_message(
    design: &Design,
    existing: Option<usize>,
    name: &str,
) -> Option<String> {
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    let flat = design.tiers.iter().flat_map(ConstraintTier::names);
    let concave = design
        .concave_tiers
        .iter()
        .enumerate()
        .filter(|&(index, _)| Some(index) != existing)
        .map(|(_, tier)| tier.name.as_str());
    let other = flat
        .chain(concave)
        .find(|other| other.eq_ignore_ascii_case(name))?;
    Some(format!(
        "Another tier is already named '{other}' -- facet names must be unique so the cutting \
         sheet and cutting mode can tell the tiers apart."
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::EditorSession;

    fn tier(name: &str) -> ConstraintTier {
        ConstraintTier {
            angle_deg: -40.0,
            name: name.to_string(),
            indices: vec![0.0],
            constraint: pleochroma::geometry::meet_solver::MeetConstraint::MeetExisting,
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        }
    }

    #[test]
    fn other_tier_names_skips_only_the_excluded_row() {
        let mut design = EditorSession::fresh().design;
        design.tiers = vec![tier("P1"), tier("P2/P3"), tier("C1")];
        assert_eq!(
            other_tier_names_excluding(&design, 1),
            vec!["P1".to_string(), "C1".to_string()]
        );
        assert_eq!(other_tier_names_excluding(&design, -1).len(), 4);
    }

    #[test]
    fn concave_names_are_reserved_in_the_flat_form() {
        let design = pleochroma_cut_core::Design::concave_fixture();
        let names = other_tier_names_excluding(&design, 0);
        assert!(names.iter().any(|i| i == "Groove"));
        assert!(names.iter().any(|i| i == "Dimple"));
        // A flat tier renamed to a concave tier's name is refused at the edit level too.
        let mut session = EditorSession::fresh();
        session.design = design;
        let mut renamed = session.design.tiers[0].clone();
        renamed.name = "Groove".to_string();
        let (_, edit) = tier_save_edit(&session.design, 0, renamed, None);
        assert!(session.apply(edit).is_err());
    }

    #[test]
    fn a_new_tier_goes_after_the_selection_or_at_the_end() {
        let mut design = EditorSession::fresh().design;
        design.tiers = vec![tier("P1"), tier("P2"), tier("C1")];
        let (at, _) = tier_save_edit(&design, -1, tier("N"), Some(0));
        assert_eq!(at, 1);
        let (at, _) = tier_save_edit(&design, -1, tier("N"), None);
        assert_eq!(at, 3);
        let (at, _) = tier_save_edit(&design, -1, tier("N"), Some(9));
        assert_eq!(at, 3);
        let (at, edit) = tier_save_edit(&design, 2, tier("N"), Some(0));
        assert_eq!(at, 2);
        assert!(matches!(edit, Edit::ModifyTier { index: 2, .. }));
    }

    /// P1 pinned at 0.5, P2 meeting it by a differently-cased name, C1 meeting nothing.
    fn session_with_a_dependant() -> EditorSession {
        use pleochroma::geometry::meet_solver::MeetConstraint;
        let mut session = EditorSession::fresh();
        let mut p1 = tier("P1");
        p1.constraint = MeetConstraint::ScaleReference(0.5);
        let mut p2 = tier("P2");
        p2.constraint = MeetConstraint::MeetNamed(vec!["p1".to_string()]);
        for (index, t) in [p1, p2, tier("C1")].into_iter().enumerate() {
            session.apply(Edit::AddTier { index, tier: t }).unwrap();
        }
        session
    }

    #[test]
    fn renaming_a_tier_rewrites_the_tiers_meeting_it_in_one_undo_step() {
        use pleochroma::geometry::meet_solver::MeetConstraint;
        let mut session = session_with_a_dependant();
        let mut renamed = session.design.tiers[0].clone();
        renamed.name = "Main".to_string();
        let (at, edit) = tier_save_edit(&session.design, 0, renamed, None);
        assert_eq!(at, 0);
        assert!(matches!(&edit, Edit::Batch(steps) if steps.len() == 2));
        session.apply(edit).unwrap();
        assert_eq!(session.design.tiers[0].name, "Main");
        assert_eq!(
            session.design.tiers[1].constraint,
            MeetConstraint::MeetNamed(vec!["Main".to_string()])
        );
        session.undo().unwrap();
        assert_eq!(session.design.tiers[0].name, "P1");
        assert_eq!(
            session.design.tiers[1].constraint,
            MeetConstraint::MeetNamed(vec!["p1".to_string()])
        );
    }

    #[test]
    fn a_save_that_keeps_the_name_stays_a_plain_modify() {
        let session = session_with_a_dependant();
        let mut steeper = session.design.tiers[0].clone();
        steeper.angle_deg = -41.0;
        let (_, edit) = tier_save_edit(&session.design, 0, steeper, None);
        assert!(matches!(edit, Edit::ModifyTier { index: 0, .. }));
        // Renaming a tier nobody meets is plain too.
        let mut other = session.design.tiers[2].clone();
        other.name = "Q".to_string();
        let (_, edit) = tier_save_edit(&session.design, 2, other, None);
        assert!(matches!(edit, Edit::ModifyTier { index: 2, .. }));
    }

    #[test]
    fn leaving_a_met_tier_unnamed_is_blocked_with_the_dependants_named() {
        let session = session_with_a_dependant();
        let message = unnaming_blocked_message(&session.design, 0, "  ").expect("P2 meets P1");
        assert!(message.contains("tier 2 (P2)"), "{message}");
        assert!(unnaming_blocked_message(&session.design, 0, "Main").is_none());
        assert!(unnaming_blocked_message(&session.design, 1, "").is_none());
        assert!(unnaming_blocked_message(&session.design, -1, "").is_none());
        assert!(unnaming_blocked_message(&session.design, 9, "").is_none());
    }

    #[test]
    fn a_target_wraps_the_edit_in_a_batch_and_a_plain_save_leaves_it_alone() {
        let mut design = EditorSession::fresh().design;
        design.tiers = vec![tier("P1")];
        let (_, plain) = tier_save_edit_with_target(&design, 0, tier("P1"), None, None);
        assert!(matches!(plain, Edit::ModifyTier { .. }));
        let (_, with) = tier_save_edit_with_target(
            &design,
            0,
            tier("P1"),
            Some(TierTarget::DepthMm(2.0)),
            None,
        );
        assert!(matches!(with, Edit::Batch(edits) if edits.len() == 2));
    }

    #[test]
    fn a_concave_name_another_tier_holds_is_refused_in_any_case() {
        let design = pleochroma_cut_core::Design::concave_fixture();
        // A new tier cannot take a concave name, in any case ...
        let message = concave_name_clash_message(&design, None, " groove ").expect("Groove exists");
        assert!(
            message.starts_with("Another tier is already named 'Groove'"),
            "{message}"
        );
        assert_eq!(crate::loading::tier_form_error_field(&message), "name");
        // ... nor a flat one (the fixture's flat tiers are unnamed, so name one).
        let mut named = design.clone();
        named.tiers[1].name = "P1".to_owned();
        assert!(concave_name_clash_message(&named, None, "p1").is_some());
        // The tier being edited may keep its own name; the other tier's name is taken.
        assert_eq!(concave_name_clash_message(&design, Some(0), "Groove"), None);
        assert!(concave_name_clash_message(&design, Some(0), "Dimple").is_some());
        // A free name and a blank one are fine.
        assert_eq!(concave_name_clash_message(&design, None, "Fresh"), None);
        assert_eq!(concave_name_clash_message(&design, None, "  "), None);
    }

    /// The standard round brilliant with its lower girdle (tier 6) cut to the corner of the
    /// girdle and the pavilion mains.
    fn picked_session() -> EditorSession {
        use pleochroma_cut_core::{History, PreformSpec, ScheduleMeta};
        let mut session = EditorSession::with_history(
            Design::new(
                PreformSpec::block(2.0, 1.0, 4.0),
                ScheduleMeta::standard_round_brilliant(),
                ConstraintTier::standard_round_brilliant(),
            ),
            History::with_coalesce_window(crate::session::ANGLE_NUDGE_COALESCE_WINDOW),
        );
        let solved = session.design.solve().expect("every tier is pinned");
        let corner = session
            .design
            .pick_corners(&solved, 6)
            .expect("the stone closes")
            .into_iter()
            .find(|corner| corner.tiers == [4, 5])
            .expect("the girdle and the mains form a corner");
        session
            .pick_meet_corner(6, &corner)
            .expect("the corner can be picked");
        session
    }

    #[test]
    fn a_save_that_changes_the_meets_clears_the_pick_in_the_same_undo_step() {
        use pleochroma::geometry::meet_solver::MeetConstraint;
        let mut session = picked_session();
        let named = session.design.tiers[6].constraint.clone();
        let mut changed = session.design.tiers[6].clone();
        changed.constraint = MeetConstraint::MeetNamed(vec!["Girdle".to_string()]);

        let (at, edit) = tier_save_edit(&session.design, 6, changed, None);
        assert_eq!(at, 6);
        assert!(
            matches!(
                &edit,
                Edit::Batch(steps)
                    if matches!(steps.last(), Some(Edit::SetTierMeetPick { index: 6, pick: None }))
            ),
            "{edit:?}"
        );
        session.apply(edit).unwrap();
        assert!(session.design.tier_meet_pick(6).is_none());
        assert_eq!(
            session.design.tiers[6].constraint,
            MeetConstraint::MeetNamed(vec!["Girdle".to_string()])
        );

        session.undo().unwrap();
        assert!(session.design.tier_meet_pick(6).is_some());
        assert_eq!(session.design.tiers[6].constraint, named);
    }

    #[test]
    fn a_save_that_keeps_the_meets_keeps_the_pick() {
        let mut session = picked_session();
        let mut steeper = session.design.tiers[6].clone();
        steeper.angle_deg += 0.1;
        let (_, edit) = tier_save_edit(&session.design, 6, steeper, None);
        assert!(
            matches!(edit, Edit::ModifyTier { index: 6, .. }),
            "{edit:?}"
        );
        session.apply(edit).unwrap();
        assert!(session.design.tier_meet_pick(6).is_some());

        // A tier without a pick saves plain whatever it changes.
        let mut other = session.design.tiers[5].clone();
        other.constraint = pleochroma::geometry::meet_solver::MeetConstraint::MeetExisting;
        let (_, edit) = tier_save_edit(&session.design, 5, other, None);
        assert!(
            matches!(edit, Edit::ModifyTier { index: 5, .. }),
            "{edit:?}"
        );
    }

    #[test]
    fn a_concave_save_appends_when_new_and_modifies_in_place_otherwise() {
        let design = pleochroma_cut_core::Design::concave_fixture();
        let tier = design.concave_tiers[0].clone();
        assert!(matches!(
            concave_tier_save_edit(&design, None, tier.clone()),
            Edit::AddConcaveTier { index: 2, .. }
        ));
        assert!(matches!(
            concave_tier_save_edit(&design, Some(1), tier),
            Edit::ModifyConcaveTier { index: 1, .. }
        ));
    }

    /// The Large Texas Star as the library opens it. Its file names the tiers 1, 2 (the
    /// girdle), 3, 4, A and T, so the tier table shows P1, G1, P2, P3, C1 and T.
    /// The file comes from the design library (`pleochroma_vault::test_designs`); `None` when it
    /// is missing, and the test skips.
    fn texas_star() -> Option<Design> {
        let asc = pleochroma_vault::test_designs::asc(
            pleochroma_vault::test_designs::TestDesign::LargeTexasStar,
        )?;
        Some(
            crate::loading::design_from_asc_text("texasstar.asc", &asc, None)
                .expect("the fixture parses")
                .design,
        )
    }

    /// A pavilion tier, a girdle, a crown tier and a table, none of them named: the tier table
    /// shows P1, G1, C1 and T.
    fn unnamed_design() -> Design {
        let asc = "GemCad 5.0\ng 96 0.0\ny 8 y\nI 1.54\n\
                   a -41.000000 0.67000000 96 12 24 36 48 60 72 84\n\
                   a -90.000000 1.00000000 96 12 24 36 48 60 72 84\n\
                   a 35.000000 0.60000000 96 12 24 36 48 60 72 84\n\
                   a 0.000000 0.35000000 96\n";
        crate::loading::design_from_asc_text("unnamed.asc", asc, None)
            .expect("the text parses")
            .design
    }

    fn named(names: &[&str]) -> MeetConstraint {
        MeetConstraint::MeetNamed(names.iter().map(|name| (*name).to_owned()).collect())
    }

    /// A crown tier called `name` that meets `meets`, as the tier form hands it over.
    fn crown_tier_meeting(name: &str, meets: &[&str]) -> ConstraintTier {
        let mut new = tier(name);
        new.angle_deg = 25.0;
        new.constraint = named(meets);
        new
    }

    #[test]
    fn the_texas_star_is_shown_by_codes_that_differ_from_its_file_names() {
        let Some(design) = texas_star() else {
            return;
        };
        let names: Vec<&str> = design.tiers.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["1", "2", "3", "4", "A", "T"]);
        let codes: Vec<String> = compute_tier_labels(&design.tiers)
            .into_iter()
            .map(|label| label.code)
            .collect();
        assert_eq!(codes, ["P1", "G1", "P2", "P3", "C1", "T"]);
    }

    /// The defect: the solver's resolver alone reads `P3` as the pavilion tier named `3`, which
    /// the table shows as P2, and knows no `P2` and no `C1` at all.
    #[test]
    fn a_meets_entry_names_the_tier_the_table_shows_under_it() {
        let Some(design) = texas_star() else {
            return;
        };
        assert_eq!(tier_shown_as(&design, "P1"), Some(0));
        assert_eq!(tier_shown_as(&design, "G1"), Some(1));
        assert_eq!(tier_shown_as(&design, "P2"), Some(2));
        assert_eq!(tier_shown_as(&design, "p3"), Some(3));
        assert_eq!(tier_shown_as(&design, "C1"), Some(4));
        assert_eq!(
            tier_shown_as(&design, "T"),
            None,
            "T is the table's own name"
        );
        assert_eq!(
            tier_shown_as(&design, "3"),
            None,
            "a name of its own always wins"
        );
        assert_eq!(tier_shown_as(&design, "P9"), None);
        assert_eq!(tier_shown_as(&design, " "), None);

        let typed = named(&["P2", "p3", "G1", "C1", "T", "PCP", "3"]);
        assert_eq!(
            meets_as_stored(&design, typed),
            named(&["3", "4", "2", "A", "T", "PCP"]),
            "each code becomes the tier's own name, and the repeat of 3 is dropped"
        );
        let stored = named(&["3", "4"]);
        assert_eq!(meets_as_stored(&design, stored.clone()), stored);
        assert_eq!(
            meets_as_stored(&design, MeetConstraint::MeetExisting),
            MeetConstraint::MeetExisting
        );
    }

    #[test]
    fn a_saved_meets_list_reaches_the_tiers_the_table_shows() {
        let Some(design) = texas_star() else {
            return;
        };
        let mut session = EditorSession::fresh();
        session.design = design;
        let typed = vec!["P2".to_owned(), "P3".to_owned()];
        assert_eq!(
            crate::view_model::row_format::first_unresolved_meet_name(&session.design, &typed),
            None,
            "a code the table shows is no unknown facet"
        );
        let (at, edit) = tier_save_edit(
            &session.design,
            -1,
            crown_tier_meeting("Star", &["P2", "P3"]),
            None,
        );
        assert!(
            matches!(edit, Edit::AddTier { .. }),
            "every tier named has a name of its own, so nothing else changes: {edit:?}"
        );
        session.apply(edit).expect("the save applies");
        assert_eq!(at, 6);
        let saved = &session.design.tiers[at];
        assert_eq!(saved.constraint, named(&["3", "4"]));
        assert_eq!(
            saved.meet_target_indices(&session.design.tiers),
            [2, 3],
            "the tiers the table shows as P2 and P3"
        );
        // The file's own names are untouched, so its notes keep their meaning.
        let names: Vec<&str> = session.design.tiers[..6]
            .iter()
            .map(|t| t.name.as_str())
            .collect();
        assert_eq!(names, ["1", "2", "3", "4", "A", "T"]);
    }

    #[test]
    fn the_meets_field_shows_a_stored_list_as_the_table_shows_the_tiers() {
        let Some(mut design) = texas_star() else {
            return;
        };
        assert_eq!(
            meets_as_shown(&design, &named(&["3", "4", "T", "1-3", "PCP"])),
            Some(named(&["P2", "P3", "T", "1-3", "PCP"])),
            "T is shown as it is named, and a compound entry stays as the file wrote it"
        );
        assert_eq!(meets_as_shown(&design, &named(&["T", "PCP"])), None);
        assert_eq!(
            meets_as_shown(&design, &MeetConstraint::ScaleReference(0.5)),
            None
        );
        // What the field shows reads back as what is stored.
        let stored = named(&["3", "4", "2", "A"]);
        let shown = meets_as_shown(&design, &stored).expect("four codes");
        assert_eq!(shown, named(&["P2", "P3", "G1", "C1"]));
        assert_eq!(meets_as_stored(&design, shown), stored);

        // The tier table's own row carries the shown list.
        design.tiers[4].constraint = named(&["3", "4"]);
        let rows = crate::view_model::rows::tier_items_stale(&design, 1.61);
        assert_eq!(rows[4].constraint_kind, 1);
        assert_eq!(rows[4].constraint_text, "P2, P3");
    }

    #[test]
    fn a_tier_reached_only_by_its_code_is_named_by_the_save() {
        let mut session = EditorSession::fresh();
        session.design = unnamed_design();
        assert_eq!(tier_shown_as(&session.design, "C1"), Some(2));
        let typed = vec!["C1".to_owned(), "G1".to_owned(), "Nope".to_owned()];
        assert_eq!(
            crate::view_model::row_format::first_unresolved_meet_name(&session.design, &typed),
            Some("Nope".to_owned()),
            "a name that is neither a facet nor a shown code is still refused"
        );
        let (at, edit) = tier_save_edit(
            &session.design,
            -1,
            crown_tier_meeting("Star", &["C1", "G1"]),
            None,
        );
        assert!(
            matches!(&edit, Edit::Batch(steps) if steps.len() == 3),
            "{edit:?}"
        );
        session.apply(edit).expect("the save applies");
        assert_eq!(at, 4);
        let names: Vec<&str> = session
            .design
            .tiers
            .iter()
            .map(|t| t.name.as_str())
            .collect();
        assert_eq!(names, ["", "G1", "C1", "", "Star"]);
        assert_eq!(
            session.design.tiers[at].meet_target_indices(&session.design.tiers),
            [1, 2]
        );
        // One undo takes the new tier and both names back.
        session
            .undo()
            .expect("the undo applies")
            .expect("there was a step to undo");
        assert_eq!(session.design.tiers.len(), 4);
        assert!(session.design.tiers.iter().all(|t| t.name.is_empty()));
    }

    #[test]
    fn a_name_field_that_shows_the_tiers_code_is_no_rename() {
        let Some(design) = texas_star() else {
            return;
        };
        let mut session = EditorSession::fresh();
        session.design = design;
        // The form of the tier labelled 3 shows P2 in its Name field; only the angle changed.
        let mut steeper = session.design.tiers[2].clone();
        steeper.name = "P2".to_owned();
        steeper.angle_deg = -68.0;
        let read = as_stored(&session.design, 2, steeper.clone());
        assert_eq!(read.name, "3");
        assert_eq!(as_stored(&session.design, 2, read.clone()), read);
        let (at, edit) = tier_save_edit(&session.design, 2, steeper, None);
        assert!(
            matches!(edit, Edit::ModifyTier { index: 2, .. }),
            "{edit:?}"
        );
        session.apply(edit).expect("the save applies");
        assert_eq!(at, 2);
        let saved = &session.design.tiers[2];
        assert_eq!(saved.name, "3", "the label of the file stays");
        assert!((saved.angle_deg + 68.0).abs() < 1e-12);

        // Any other name is a rename, as before.
        let mut renamed = session.design.tiers[2].clone();
        renamed.name = "Star Point".to_owned();
        let (_, edit) = tier_save_edit(&session.design, 2, renamed, None);
        session.apply(edit).expect("the rename applies");
        assert_eq!(session.design.tiers[2].name, "Star Point");

        // A tier without a name takes the code its form shows: a name lets others meet it.
        let unnamed = unnamed_design();
        let mut first = unnamed.tiers[0].clone();
        first.name = "P1".to_owned();
        assert_eq!(as_stored(&unnamed, 0, first).name, "P1");
        // A new tier is never read against a row.
        assert_eq!(as_stored(&unnamed, -1, tier("P1")).name, "P1");
    }

    #[test]
    fn a_code_the_table_shows_is_taken_like_a_name() {
        let Some(design) = texas_star() else {
            return;
        };
        let all = other_tier_names_excluding(&design, -1);
        for taken in ["1", "2", "3", "4", "A", "T", "P1", "G1", "P2", "P3", "C1"] {
            assert!(all.iter().any(|name| name == taken), "{taken} in {all:?}");
        }
        // The row's own name and code are free for the row itself.
        let others = other_tier_names_excluding(&design, 2);
        assert!(
            !others.iter().any(|name| name == "3" || name == "P2"),
            "{others:?}"
        );
        assert!(others.iter().any(|name| name == "P3"));
    }
}
