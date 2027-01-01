//! Live followers of a drag and checked edits to named meets. A pinned tier can
//! keep its imported meet dormant until Adopt restores it. A stale imported name
//! could then send the cut to a different tier.

mod bindings;
mod plan;

use bindings::{Bindings, Inputs};
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::Design;

pub(crate) use bindings::{check_generated_insertion, meet_references};
pub use plan::{MeetPlanError, clear_dependant_edits, remove_tiers_edit, rename_dependant_edits};
pub(crate) use plan::{TierSave, save_tier_steps};

/// The tiers whose `MeetNamed` constraint names one of `design.tiers[tier]`'s names.
///
/// Names resolve the way `ConstraintTier::meet_target_indices` does (the solver's own name
/// resolver). Ascending; never contains `tier` itself. `MeetExisting`
/// and `ScaleReference` tiers name nothing, so they never appear. Empty when `tier` does
/// not exist. An unnamed girdle can still be reached by a synonym.
#[must_use]
pub fn tiers_meeting(design: &Design, tier: usize) -> Vec<usize> {
    if design.tiers.get(tier).is_none() {
        return Vec::new();
    }
    design
        .tiers
        .iter()
        .enumerate()
        .filter(|&(index, other)| {
            index != tier && other.meet_target_indices(&design.tiers).contains(&tier)
        })
        .map(|(index, _)| index)
        .collect()
}

/// The tiers, other than `exclude`, whose solved mast moved by more than `tol`.
///
/// `exclude` is the dragged tier; the masts are compared between `before` and `after`.
/// Ascending. Empty when the two lists are not the same length (the tier list changed
/// under the drag, so nothing is comparable).
#[must_use]
pub fn moved_tiers(
    before: &[SolvedTier],
    after: &[SolvedTier],
    exclude: usize,
    tol: f64,
) -> Vec<usize> {
    if before.len() != after.len() {
        return Vec::new();
    }
    before
        .iter()
        .zip(after)
        .enumerate()
        .filter(|&(index, (old, new))| index != exclude && (new.mast - old.mast).abs() > tol)
        .map(|(index, _)| index)
        .collect()
}

/// Other rows naming this tier in a live or dormant meet, in schedule order.
/// Use [`tiers_meeting`] instead for drag feedback.
#[must_use]
pub fn tiers_naming(design: &Design, tier: usize) -> Vec<usize> {
    if tier >= design.tiers.len() {
        return Vec::new();
    }
    let inputs = Inputs::new(design);
    let bindings = Bindings::new(&inputs, &design.tier_ids);
    let names_tier = |constraint| bindings.names(constraint, tier);
    design
        .tiers
        .iter()
        .enumerate()
        .filter(|&(i, other)| {
            i != tier
                && (names_tier(&other.constraint)
                    || other.imported_meet.as_ref().is_some_and(names_tier))
        })
        .map(|(i, _)| i)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        manipulate::test_support::{design_of, solved},
        test_support::{imported, named, tier_with_indices},
    };
    use pleochroma::geometry::meet_solver::{MeetConstraint, MeetNameResolver, TokenResolution};
    use pleochroma_cut_core::{ConstraintTier, Edit, PickedFacet, TierMeetPick};

    fn tier(name: &str, constraint: MeetConstraint) -> ConstraintTier {
        tier_with_indices(name, -40.0, &[0.0], constraint)
    }

    fn apply_all(design: &mut Design, edits: Vec<Edit>) {
        for edit in edits {
            design.apply_edit(edit).expect("a dependant edit applies");
        }
    }

    #[test]
    fn a_rename_rewrites_every_name_pointing_at_the_tier() {
        let mut design = design_of(vec![
            tier("P1", MeetConstraint::ScaleReference(0.5)),
            tier("P2", named(&["p1", "C9"])),
            tier("C1", named(&["P1", "P2"])),
            tier("X", MeetConstraint::MeetExisting),
        ]);
        let edits = rename_dependant_edits(&design, 0, "Main").unwrap();
        assert_eq!(edits.len(), 2, "only the two tiers that name P1");
        apply_all(&mut design, edits);
        assert_eq!(design.tiers[1].constraint, named(&["Main", "C9"]));
        assert_eq!(design.tiers[2].constraint, named(&["Main", "P2"]));
        assert_eq!(design.tiers[3].constraint, MeetConstraint::MeetExisting);
    }

    /// A token the solver reads as the renamed tier through a synonym, a
    /// plural or a compound spec is rewritten too.
    #[test]
    fn a_rename_rewrites_synonym_plural_and_compound_tokens_the_solver_resolves() {
        let build = || {
            design_of(vec![
                tier("Star", MeetConstraint::ScaleReference(0.5)),
                tier("B", named(&["Stars"])),
                tier("C", named(&["Star-B"])),
                tier("D", named(&["Other"])),
            ])
        };
        let design = build();
        assert_eq!(tiers_meeting(&design, 0), vec![1, 2]);
        let mut renamed = build();
        let edits = rename_dependant_edits(&design, 0, "Rim").unwrap();
        assert_eq!(edits.len(), 2, "the plural and the compound dependants");
        apply_all(&mut renamed, edits);
        assert_eq!(renamed.tiers[1].constraint, named(&["Rim"]));
        assert_eq!(renamed.tiers[2].constraint, named(&["Rim-B"]));
        assert_eq!(renamed.tiers[3].constraint, named(&["Other"]));
        // The real rename flow renames the tier itself in the same batch; mirror that, so the
        // rewritten tokens resolve to it.
        renamed.tiers[0].name = "Rim".to_string();
        assert_eq!(tiers_meeting(&renamed, 0), vec![1, 2]);

        // Removing the tier drops the plural and the compound's own part, no more.
        let mut cleared = build();
        let edits = clear_dependant_edits(&design, 0).unwrap();
        apply_all(&mut cleared, edits);
        assert_eq!(cleared.tiers[1].constraint, MeetConstraint::MeetExisting);
        assert_eq!(cleared.tiers[2].constraint, named(&["B"]));
    }

    /// A token that reaches the renamed tier only through the solver's
    /// girdle synonyms (`girdle`, `G1`) is rewritten to the new name too.
    #[test]
    fn a_rename_rewrites_the_girdle_synonym_tokens_of_the_solver() {
        let mut wall = tier("Rim", MeetConstraint::ScaleReference(1.0));
        wall.angle_deg = 90.0;
        let mut design = design_of(vec![
            wall,
            tier("B", named(&["girdle"])),
            tier("C", named(&["G1", "B"])),
            tier("D", named(&["B"])),
        ]);
        assert_eq!(
            tiers_meeting(&design, 0),
            vec![1, 2],
            "the synonyms resolve"
        );
        let edits = rename_dependant_edits(&design, 0, "Wall").unwrap();
        assert_eq!(edits.len(), 2);
        apply_all(&mut design, edits);
        assert_eq!(design.tiers[1].constraint, named(&["Wall"]));
        assert_eq!(design.tiers[2].constraint, named(&["Wall", "B"]));
        assert_eq!(design.tiers[3].constraint, named(&["B"]));
    }

    #[test]
    fn a_rename_keeps_the_position_of_a_multi_name_token() {
        let mut design = design_of(vec![
            tier("P2/P3", MeetConstraint::ScaleReference(0.5)),
            tier("B", named(&["P3"])),
        ]);
        let edits = rename_dependant_edits(&design, 0, "Q/R").unwrap();
        apply_all(&mut design, edits);
        assert_eq!(design.tiers[1].constraint, named(&["R"]));

        // Fewer new names than old ones: a reference falls back to the first.
        let mut design = design_of(vec![
            tier("P2/P3", MeetConstraint::ScaleReference(0.5)),
            tier("B", named(&["P3"])),
        ]);
        let edits = rename_dependant_edits(&design, 0, "Q").unwrap();
        apply_all(&mut design, edits);
        assert_eq!(design.tiers[1].constraint, named(&["Q"]));
    }

    #[test]
    fn a_rename_that_changes_nothing_or_names_nothing_rewrites_nothing() {
        let design = design_of(vec![
            tier("P1", MeetConstraint::ScaleReference(0.5)),
            tier("P2", named(&["P1"])),
        ]);
        assert_eq!(
            rename_dependant_edits(&design, 0, "P1").unwrap(),
            [] as [Edit; 0]
        );
        assert_eq!(
            rename_dependant_edits(&design, 1, "Q").unwrap(),
            [] as [Edit; 0]
        );
        assert_eq!(
            rename_dependant_edits(&design, 1, "").unwrap(),
            [] as [Edit; 0]
        );
    }

    #[test]
    fn a_rename_refuses_to_strand_a_dependant_or_name_a_missing_row() {
        let design = design_of(vec![pinned("P1"), tier("P2", named(&["P1"]))]);
        for blank in ["", "  ", " / / "] {
            assert_eq!(
                rename_dependant_edits(&design, 0, blank),
                Err(MeetPlanError::Unnamed {
                    index: 0,
                    dependant: 1
                })
            );
        }
        assert!(matches!(
            rename_dependant_edits(&design, 9, "Q"),
            Err(MeetPlanError::Edit(_))
        ));
    }

    #[test]
    fn clearing_drops_the_names_and_falls_back_to_meet_existing() {
        let mut design = design_of(vec![
            tier("P1", MeetConstraint::ScaleReference(0.5)),
            tier("P2", named(&["P1"])),
            tier("C1", named(&["P1", "X"])),
            tier("X", MeetConstraint::ScaleReference(0.9)),
        ]);
        design.tiers[2].imported_meet = Some(named(&["P1"]));
        let edits = clear_dependant_edits(&design, 0).unwrap();
        apply_all(&mut design, edits);
        assert_eq!(design.tiers[1].constraint, MeetConstraint::MeetExisting);
        assert_eq!(design.tiers[2].constraint, named(&["X"]));
        assert_eq!(
            design.tiers[2].imported_meet,
            Some(MeetConstraint::MeetExisting)
        );
        assert_eq!(tiers_meeting(&design, 0), Vec::<usize>::new());
    }

    fn crown(name: &str, names: &[&str]) -> ConstraintTier {
        tier_with_indices(name, 35.0, &[0.0], named(names))
    }

    fn pinned(name: &str) -> ConstraintTier {
        tier(name, MeetConstraint::ScaleReference(0.5))
    }

    fn resolve(design: &Design, token: &str) -> TokenResolution {
        MeetNameResolver::new(&design.meet_tier_inputs()).resolve_token(token)
    }

    #[test]
    fn a_rename_rewrites_a_name_kept_in_an_imported_meet() {
        let mut design = design_of(vec![
            pinned("3"),
            pinned("4"),
            imported(
                tier("X", MeetConstraint::ScaleReference(0.7)),
                named(&["3", "4"]),
            ),
        ]);
        assert_eq!(tiers_naming(&design, 0), [2]);
        assert_eq!(tiers_meeting(&design, 0), [] as [usize; 0]);
        let edits = rename_dependant_edits(&design, 0, "Star").unwrap();
        apply_all(&mut design, edits);
        assert_eq!(
            design.tiers[2].constraint,
            MeetConstraint::ScaleReference(0.7)
        );
        assert_eq!(design.tiers[2].imported_meet, Some(named(&["Star", "4"])));
    }

    fn with_side_prefix() -> Design {
        design_of(vec![pinned("1"), pinned("3"), crown("C", &["P1", "1-3"])])
    }

    #[test]
    fn a_rename_rewrites_a_compound_and_a_side_prefixed_entry() {
        let mut design = with_side_prefix();
        let edits = rename_dependant_edits(&design, 0, "Main").unwrap();
        apply_all(&mut design, edits);
        assert_eq!(design.tiers[2].constraint, named(&["Main", "Main-3"]));
    }

    #[test]
    fn clearing_drops_every_entry_that_reaches_the_tier() {
        let mut design = with_side_prefix();
        let edits = clear_dependant_edits(&design, 0).unwrap();
        apply_all(&mut design, edits);
        assert_eq!(design.tiers[2].constraint, named(&["3"]));
    }

    #[test]
    fn a_removal_drops_girdle_synonyms_and_compound_components() {
        let mut design = design_of(vec![
            tier_with_indices("", 90.0, &[0.0], MeetConstraint::ScaleReference(1.0)),
            pinned("1"),
            tier_with_indices("2", -42.0, &[0.0], MeetConstraint::ScaleReference(0.6)),
            crown("C1", &["G1"]),
            crown("X", &["1-2-G1"]),
        ]);
        assert_eq!(tiers_naming(&design, 0), [3, 4]);
        let edits = clear_dependant_edits(&design, 0).unwrap();
        apply_all(&mut design, edits);
        assert_eq!(design.tiers[3].constraint, MeetConstraint::MeetExisting);
        assert_eq!(design.tiers[4].constraint, named(&["1-2"]));
    }

    #[test]
    fn a_rename_rewrites_side_prefix_plural_and_compound_references() {
        let design = design_of(vec![
            pinned("1"),
            pinned("2"),
            tier_with_indices("Star", 36.0, &[0.0], MeetConstraint::ScaleReference(0.5)),
            crown("A", &["P2", "Stars", "1-2"]),
        ]);
        let mut renamed = design.clone();
        apply_all(
            &mut renamed,
            rename_dependant_edits(&design, 1, "Main").unwrap(),
        );
        assert_eq!(
            renamed.tiers[3].constraint,
            named(&["Main", "Stars", "1-Main"])
        );
        let mut renamed = design.clone();
        apply_all(
            &mut renamed,
            rename_dependant_edits(&design, 2, "Kite").unwrap(),
        );
        assert_eq!(renamed.tiers[3].constraint, named(&["P2", "Kite", "1-2"]));
    }

    #[test]
    fn resolve_parts_splits_only_a_token_that_is_no_name() {
        let design = design_of(vec![
            pinned("1"),
            pinned("c4"),
            pinned("m"),
            pinned("c4-m"),
            imported(crown("X", &["c4-m", "1-Z9"]), named(&["1-Z9", "c4-m"])),
        ]);
        assert_eq!(resolve(&design, "c4-m"), TokenResolution::Tiers(vec![3]));
        assert_eq!(resolve(&design, "1-Z9"), TokenResolution::Partial(vec![0]));
        assert_eq!(tiers_naming(&design, 0), [4]);
        assert_eq!(tiers_naming(&design, 1), [] as [usize; 0]);
        let mut renamed = design.clone();
        apply_all(
            &mut renamed,
            rename_dependant_edits(&design, 3, "Wall").unwrap(),
        );
        assert_eq!(renamed.tiers[4].constraint, named(&["Wall", "1-Z9"]));
        let mut partial = design.clone();
        apply_all(
            &mut partial,
            rename_dependant_edits(&design, 0, "Low").unwrap(),
        );
        assert_eq!(partial.tiers[4].constraint, named(&["c4-m", "Low-Z9"]));
        assert_eq!(
            partial.tiers[4].imported_meet,
            Some(named(&["Low-Z9", "c4-m"]))
        );
        let mut cleared = design.clone();
        cleared
            .apply_edit(remove_tiers_edit(&design, &[0]).unwrap())
            .unwrap();
        assert_eq!(cleared.tiers[3].constraint, named(&["c4-m", "Z9"]));
        assert_eq!(cleared.tiers[3].imported_meet, Some(named(&["Z9", "c4-m"])));
    }

    #[test]
    fn padded_aliases_keep_their_slots_and_repeats_collapse_per_field() {
        let mut design = design_of(vec![
            pinned(" 1  / / Star / "),
            pinned(" Other / "),
            imported(
                crown("X", &["star", "1", "Star", "P1", "star-1"]),
                named(&["Stars", "Other", "P1", "Star-Other"]),
            ),
        ]);
        let edits = rename_dependant_edits(&design, 0, " Main / / Kite / ").unwrap();
        assert_eq!(edits.len(), 1);
        apply_all(&mut design, edits);
        assert_eq!(
            design.tiers[2].constraint,
            named(&["Kite", "Main", "Kite-Main"])
        );
        assert_eq!(
            design.tiers[2].imported_meet,
            Some(named(&["Main", "Other", "Kite-Other"]))
        );
        assert_eq!(design.tiers[0].name, " 1  / / Star / ");
        assert_eq!(design.tiers[1].name, " Other / ");
    }

    #[test]
    fn repeated_parts_of_a_compound_follow_their_own_slots() {
        let design = design_of(vec![
            pinned("Rim/Wall"),
            imported(crown("X", &["Rim-Wall"]), named(&["Wall-Rim", "Wall-Rim"])),
        ]);
        let mut renamed = design.clone();
        let edits = rename_dependant_edits(&design, 0, "Main/Star").unwrap();
        apply_all(&mut renamed, edits);
        assert_eq!(renamed.tiers[1].constraint, named(&["Main-Star"]));
        assert_eq!(renamed.tiers[1].imported_meet, Some(named(&["Star-Main"])));
        let mut cleared = design.clone();
        apply_all(&mut cleared, clear_dependant_edits(&design, 0).unwrap());
        assert_eq!(cleared.tiers[1].constraint, MeetConstraint::MeetExisting);
        assert_eq!(
            cleared.tiers[1].imported_meet,
            Some(MeetConstraint::MeetExisting)
        );
    }

    #[test]
    fn a_rename_cannot_capture_an_untouched_compound_or_partial_reference() {
        let design = design_of(vec![
            pinned("A"),
            pinned("B"),
            pinned("Free"),
            imported(crown("X", &["A-B"]), named(&["A-Z9"])),
        ]);
        for name in ["A-B", "Z9", "A-Z9"] {
            assert!(matches!(
                rename_dependant_edits(&design, 2, name),
                Err(MeetPlanError::Binding { index: 3, .. })
            ));
        }
        let duplicate = design_of(vec![pinned("A"), crown("X", &["A", "Future"])]);
        assert!(matches!(
            rename_dependant_edits(&duplicate, 0, "Future"),
            Err(MeetPlanError::Binding { index: 1, .. })
        ));
    }

    #[test]
    fn a_rewritten_compound_cannot_turn_into_an_unrelated_whole_name() {
        let design = design_of(vec![
            pinned("A"),
            pinned("B"),
            pinned("Main-B"),
            imported(pinned("X"), named(&["A-B"])),
        ]);
        assert_eq!(resolve(&design, "A-B"), TokenResolution::Tiers(vec![0, 1]));
        let before = design.clone();
        assert_eq!(
            rename_dependant_edits(&design, 0, "Main"),
            Err(MeetPlanError::Binding {
                index: 3,
                token: "Main-B".to_string()
            })
        );
        assert_eq!(design, before);
    }

    #[test]
    fn a_cascade_resolves_the_entire_selection_before_testing_the_final_name() {
        let mut design = design_of(vec![
            pinned("A"),
            pinned("B"),
            pinned("C"),
            tier_with_indices("A-B", -42.0, &[12.0], MeetConstraint::ScaleReference(0.6)),
            imported(crown("X", &["A-B-C", "A-B"]), named(&["A-B-C"])),
            crown("Selected", &["A", "C"]),
            tier_with_indices("Top", 25.0, &[24.0], MeetConstraint::ScaleReference(0.7)),
            crown("Picked", &["B", "A-B", "Top"]),
        ]);
        assert_eq!(
            resolve(&design, "A-B-C"),
            TokenResolution::Tiers(vec![0, 1, 2])
        );
        assert_eq!(resolve(&design, "A-B"), TokenResolution::Tiers(vec![3]));
        let facet = |i: usize| PickedFacet {
            tier: design.tier_ids[i],
            index: design.tiers[i].indices[0],
        };
        let pick = TierMeetPick {
            facets: [facet(1), facet(3), facet(6)],
        };
        design.tier_meet_picks.insert(design.tier_ids[7], pick);
        let before = design.clone();
        assert_eq!(
            remove_tiers_edit(&design, &[2]),
            Err(MeetPlanError::Binding {
                index: 4,
                token: "A-B".to_string()
            })
        );
        assert_eq!(design, before);
        assert_eq!(design.tier_ids, before.tier_ids);
        let mut pair = design.clone();
        pair.apply_edit(remove_tiers_edit(&design, &[2, 0]).unwrap())
            .unwrap();
        assert_eq!(pair.tiers[2].constraint, named(&["B", "A-B"]));
        assert_eq!(pair.tiers[2].imported_meet, Some(named(&["B"])));
        assert_eq!(pair.tiers[3].constraint, MeetConstraint::MeetExisting);
        let edit = remove_tiers_edit(&design, &[2, 0, 5]).unwrap();
        assert_eq!(edit, remove_tiers_edit(&design, &[5, 0, 2]).unwrap());
        let Edit::Batch(steps) = &edit else {
            panic!("expected a batch")
        };
        assert!(matches!(
            steps.as_slice(),
            [
                Edit::ModifyTier { index: 4, .. },
                Edit::RemoveTier { index: 5 },
                Edit::RemoveTier { index: 2 },
                Edit::RemoveTier { index: 0 },
            ]
        ));
        design.apply_edit(edit).unwrap();
        assert_eq!(
            design.tier_ids,
            [
                before.tier_ids[1],
                before.tier_ids[3],
                before.tier_ids[4],
                before.tier_ids[6],
                before.tier_ids[7]
            ]
        );
        assert_eq!(design.tiers[2].constraint, named(&["B", "A-B"]));
        assert_eq!(design.tiers[2].imported_meet, Some(named(&["B"])));
        assert_eq!(resolve(&design, "B"), TokenResolution::Tiers(vec![0]));
        assert_eq!(resolve(&design, "A-B"), TokenResolution::Tiers(vec![1]));
        assert_eq!(design.tier_meet_picks, before.tier_meet_picks);
    }

    #[test]
    fn padded_aliases_cannot_hide_a_different_solver_binding() {
        let design = design_of(vec![
            pinned(" A / Q "),
            pinned("A"),
            imported(pinned("X"), named(&["A"])),
        ]);
        assert_eq!(resolve(&design, "A"), TokenResolution::Tiers(vec![1]));
        assert_eq!(tiers_naming(&design, 0), [2]);
        assert_eq!(tiers_naming(&design, 1), [2]);
        let before = design.clone();
        for index in [0, 1] {
            assert!(matches!(
                rename_dependant_edits(&design, index, "Wall"),
                Err(MeetPlanError::Binding { index: 2, .. })
            ));
            assert!(matches!(
                remove_tiers_edit(&design, &[index]),
                Err(MeetPlanError::Binding { index: 2, .. })
            ));
        }
        assert_eq!(design, before);
        assert_eq!(design.tier_ids, before.tier_ids);
    }

    #[test]
    fn a_real_binding_must_still_resolve_with_the_delivered_name() {
        let design = design_of(vec![pinned("Rim"), crown("X", &["Rim"])]);
        assert_eq!(resolve(&design, "Rim"), TokenResolution::Tiers(vec![0]));
        assert!(matches!(
            rename_dependant_edits(&design, 0, " Side / Wall "),
            Err(MeetPlanError::Binding { index: 1, .. })
        ));
        let padded = design_of(vec![pinned(" Rim / Q "), crown("X", &["Rim"])]);
        let steps = rename_dependant_edits(&padded, 0, "Side/Wall").unwrap();
        let mut renamed = padded.clone();
        apply_all(&mut renamed, steps);
        assert_eq!(renamed.tiers[1].constraint, named(&["Side"]));
        assert_eq!(padded.tiers[0].name, " Rim / Q ");
    }

    #[test]
    fn a_save_checks_insertions_and_automatic_names_against_dormant_meets() {
        let design = design_of(vec![pinned(""), imported(pinned("X"), named(&["Future"]))]);
        assert!(matches!(
            save_tier_steps(&design, TierSave::Add(0), pinned("Future"), vec![]),
            Err(MeetPlanError::Binding { index: 1, .. })
        ));
        assert!(matches!(
            save_tier_steps(
                &design,
                TierSave::Add(1),
                pinned("Safe"),
                vec![(0, "Future".into())]
            ),
            Err(MeetPlanError::Binding { index: 1, .. })
        ));
        let mut altered = pinned("Wall");
        altered.angle_deg = 90.0;
        let design = design_of(vec![pinned("Wall"), crown("X", &["G1"])]);
        assert!(matches!(
            save_tier_steps(&design, TierSave::Modify(0), altered, vec![]),
            Err(MeetPlanError::Binding { index: 1, .. })
        ));
    }

    #[test]
    fn a_bad_identity_cannot_mask_a_redirect_or_overflow_on_insertion() {
        let mut design = design_of(vec![pinned("A"), pinned("B"), crown("X", &["B"])]);
        design.tier_ids[1] = design.tier_ids[0];
        assert_eq!(
            remove_tiers_edit(&design, &[0]),
            Err(MeetPlanError::InvalidIdentities)
        );
        design.tier_ids.clear();
        design.next_tier_id = u64::MAX;
        assert_eq!(
            save_tier_steps(&design, TierSave::Add(0), pinned("New"), vec![]),
            Err(MeetPlanError::InvalidIdentities)
        );
    }

    #[test]
    fn a_safe_removal_stays_bare_and_a_bad_selection_is_refused() {
        let design = design_of(vec![pinned("A"), pinned("B"), crown("X", &["B"])]);
        assert_eq!(
            remove_tiers_edit(&design, &[0]),
            Ok(Edit::RemoveTier { index: 0 })
        );
        assert!(matches!(
            remove_tiers_edit(&design, &[0, 9]),
            Err(MeetPlanError::Edit(_))
        ));
        assert_eq!(
            remove_tiers_edit(&design, &[]),
            Err(MeetPlanError::EmptySelection)
        );
    }

    #[test]
    fn tiers_meeting_finds_named_meets_and_ignores_meet_existing() {
        let design = design_of(vec![
            tier("P1", MeetConstraint::ScaleReference(0.5)),
            tier("P2", MeetConstraint::MeetNamed(vec!["p1".to_string()])),
            tier("P3", MeetConstraint::MeetExisting),
            tier("C1", MeetConstraint::MeetNamed(vec!["Z9".to_string()])),
            tier(
                "C2",
                MeetConstraint::MeetNamed(vec!["P1".to_string(), "P3".to_string()]),
            ),
        ]);
        assert_eq!(tiers_meeting(&design, 0), vec![1, 4]);
        assert_eq!(tiers_meeting(&design, 2), vec![4]);
        assert_eq!(tiers_meeting(&design, 3), Vec::<usize>::new());
        assert_eq!(tiers_meeting(&design, 99), Vec::<usize>::new());
    }

    #[test]
    fn moved_tiers_reports_only_real_movers_and_excludes_the_dragged_tier() {
        let before = [solved(0.5), solved(0.6), solved(0.7), solved(0.8)];
        let after = [solved(0.9), solved(0.6), solved(0.71), solved(0.800_000_1)];
        assert_eq!(moved_tiers(&before, &after, 0, 1e-3), vec![2]);
        assert_eq!(moved_tiers(&before, &after, 2, 1e-3), vec![0]);
        assert_eq!(
            moved_tiers(&before, &after[..3], 0, 1e-3),
            Vec::<usize>::new()
        );
    }
}
