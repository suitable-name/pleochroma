//! Re-solve after an edit, as cheaply as the edit allows.
//!
//! [`resolve_after_edit`] answers one question for every [`Edit`]: does the edit leave the
//! solved masts as they were (then the previous ones are returned without solving), or
//! does the design have to be solved again? A solve ranges from well under a millisecond to
//! seconds on a large catalogue design. Cost tracks how badly `meet_solver`'s refinement
//! sweeps thrash, not the tier count, so the editor offers an explicit "Solve" action
//! instead of solving on every edit.
//!
//! # No subgraph solve
//!
//! `solve_meet_points` takes every tier and returns every tier; there is no
//! subgraph-only entry point, and this module does not add one. A per-tier dependency
//! graph (`MeetNamed`/`MeetExisting` depend only on the tiers they name or precede) would
//! be wrong: `meet_solver::solve`'s phase 3 rebuilds the whole plane arrangement from every
//! non-anchor tier's current mast on every sweep, ignoring file order and named
//! references, so any non-anchor tier can move any other. On real fixtures, editing a
//! design's last tier moved earlier tiers' masts by up to 3.8x10<sup>-2</sup> relative,
//! including edits across crown and pavilion. Filtering by a tier's `SolveStrategy` does
//! not help either: phase 3 still moves tiers whose strategy is `DependencyOrder`.
//!
//! A `MeetConstraint::ScaleReference` tier's mast is never written by anything but its
//! own authored value, so on an all-`ScaleReference` design (a freshly imported one) an
//! edit to one tier could only move that tier. A solver that exploited this would still
//! have to solve the edited tier, and a design with one non-`ScaleReference` tier anywhere
//! has no such saving. [`Design::resolve_dirty`](crate::design::Design::resolve_dirty)
//! therefore solves the whole design, at the cost of [`Design::solve`]; the edits that
//! need it are only told apart from the ones that need nothing.
//!
//! Phase 1 of the solver (finding each anchor's own candidate vertex) runs in strict file
//! order, so permuting a design's tiers changes its solved masts:
//! [`Edit::MoveTier`](crate::edit::Edit::MoveTier) is a full solve like any edit that
//! renumbers tiers.

use crate::{
    design::{Design, DesignSolveError},
    edit::Edit,
};
use pleochroma::geometry::meet_solver::{MeetConstraint, SolvedTier};
use std::collections::BTreeSet;

/// What an [`Edit`] does to the solved masts, from least to most. The order is the order in
/// which a batch takes the strongest effect of its sub-edits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum MastEffect {
    /// A finish, a note, the header lines and footnotes, the crystal-axis plan, the
    /// RI-range choice or tier-id bookkeeping: no mast, whatever the design authors.
    Finish,
    /// Concave tiers have no mast, meet constraint or target, and the flat solve never
    /// reads them, so none of these can move a flat mast.
    Inert,
    /// The preform, its offset, the girdle width or the index offset: no mast moves,
    /// unless a `TierTarget` is authored. A target's mast can depend on all
    /// of these, and a resolved target looks like an ordinary anchor.
    TargetInput,
    /// Replaces exactly one tier's fields in place: every other tier keeps its index, so
    /// `previous` stays aligned. `SetTierRelation` changes no mast itself, but it decides
    /// what the driven tier's angle is (the session sets the angle in the same step), so
    /// the driven tier counts as edited exactly like an angle edit of it.
    Dirty,
    /// Shifts every later tier's index against `previous`, which is keyed by position, or
    /// feeds the solver itself (gear, symmetry, mirror), or can rewrite every tier's
    /// indices at once, or changes one tier's mast source (a target), or moves a pick to
    /// another corner, which can move any non-anchor tier.
    Full,
}

impl Edit {
    /// Whether this edit leaves every solved mast, and the cut geometry, exactly as they were:
    /// it only changes a finish (render effects, material, frosting, surface), a note, the
    /// header lines and footnotes, the crystal-axis plan, the RI-range choice or tier-id
    /// bookkeeping.
    ///
    /// [`resolve_after_edit`] uses it to keep `previous`, and the editor uses it to keep a
    /// solved design solved after such an edit, so the two cannot drift apart. A batch keeps
    /// the masts only when every sub-edit does. The answer depends on the edit alone, whatever
    /// the design authors: the edits that a `TierTarget` makes move masts are not finish-only.
    #[must_use]
    pub fn keeps_masts(&self) -> bool {
        self.mast_effect() == MastEffect::Finish
    }

    /// Whether this edit changes neither the geometry nor the look: the RI range choice, or an
    /// empty batch (the step of a change to the printed proportions).
    #[must_use]
    pub const fn changes_no_look(&self) -> bool {
        match self {
            Self::SetRiRangeChoice { .. } => true,
            Self::Batch(edits) => edits.is_empty(),
            _ => false,
        }
    }

    /// The effect of this edit on the masts: the one classification of every [`Edit`]
    /// variant. A batch has the strongest effect of its sub-edits.
    fn mast_effect(&self) -> MastEffect {
        match self {
            Self::SetMaterial { .. }
            | Self::SetRenderEffects { .. }
            | Self::SetCrystalAxisPlan { .. }
            | Self::SetRiRangeChoice { .. }
            | Self::SetTierFrosting { .. }
            | Self::SetTierSurface { .. }
            | Self::SetTierNote { .. }
            | Self::SetDesignText { .. }
            | Self::RestoreTierId { .. } => MastEffect::Finish,
            Self::AddConcaveTier { .. }
            | Self::InsertConcaveTier { .. }
            | Self::RemoveConcaveTier { .. }
            | Self::ModifyConcaveTier { .. }
            | Self::MoveConcaveTier { .. }
            | Self::RestoreConcaveTierId { .. }
            | Self::RestoreConcaveIndices { .. } => MastEffect::Inert,
            // The index offset rotates the planes, not the masts:
            // `Design::planes_from_solved` reads it fresh on every call.
            Self::SetPreform { .. }
            | Self::SetPreformYOffset { .. }
            | Self::SetGirdleDiameterMm { .. }
            | Self::SetGearIndexOffset { .. } => MastEffect::TargetInput,
            // A cheater offset turns the tier's index positions the solver reads
            // (`Design::meet_tier_inputs`), so it can move any non-anchor tier's mast.
            Self::SetCheaterOffset { .. }
            | Self::ModifyTier { .. }
            | Self::SetConstraint { .. }
            | Self::SetIndices { .. }
            | Self::SetTierRelation { .. }
            | Self::RetargetAngles { .. } => MastEffect::Dirty,
            Self::SetTierTarget { .. }
            | Self::AddTier { .. }
            | Self::InsertTier { .. }
            | Self::RemoveTier { .. }
            | Self::MoveTier { .. }
            | Self::SetSchedule { .. }
            | Self::RemapIndices { .. }
            | Self::RestoreIndices { .. }
            | Self::SetTierMeetPick { .. }
            | Self::ReplaceSchedule(_) => MastEffect::Full,
            Self::Batch(edits) => edits
                .iter()
                .map(Self::mast_effect)
                .max()
                .unwrap_or(MastEffect::Finish),
        }
    }
}

impl Design {
    /// The positions of the tiers whose masts an edit of the stone's size (girdle width,
    /// preform, preform offset) can move: none while no [`TierTarget`] is authored (the
    /// condition of [`resolve_after_edit`]), else every tier with a target and every tier that
    /// is not held by a fixed depth of its own ([`MeetConstraint::ScaleReference`]).
    ///
    /// The second group belongs to it because the solver rebuilds all planes, so a moved
    /// target can move any tier whose mast is solved (see the module docs). Targets given as
    /// a share of the width count too. A new index offset feeds the targets in the same way,
    /// so it moves the same tiers.
    ///
    /// [`TierTarget`]: crate::design::TierTarget
    #[must_use]
    pub fn tiers_moved_by_size(&self) -> BTreeSet<usize> {
        if self.tier_targets.is_empty() {
            return BTreeSet::new();
        }
        self.tiers
            .iter()
            .enumerate()
            .filter(|(index, tier)| {
                self.tier_target(*index).is_some()
                    || !matches!(tier.constraint, MeetConstraint::ScaleReference(_))
            })
            .map(|(index, _)| index)
            .collect()
    }
}

/// Re-solves a design after `edit` was applied to it, as cheaply as the edit
/// allows.
///
/// The editor does not call this function; its `auto_solve` module runs cancellable
/// background solves of the whole design. This is the library-level incremental entry
/// point, exercised by the crate's tests and PGO training example.
///
/// `design` is the design *after* `edit` was applied (via
/// [`crate::edit::History::apply`], or replayed by
/// [`crate::edit::History::undo`]/[`crate::edit::History::redo`] -- this
/// function does not care which, only that `edit` is the exact value that was
/// just applied to reach `design`'s current state). `previous` must be the
/// design's own last valid solve, from immediately before `edit`, aligned with the
/// design's tiers for an edit that replaces one tier's fields in place (see
/// [`Design::resolve_dirty`]'s "Panics" section).
///
/// # Errors
///
/// Propagates [`Design::solve`]'s/[`Design::resolve_dirty`]'s
/// [`DesignSolveError`].
pub fn resolve_after_edit(
    design: &Design,
    previous: &[SolvedTier],
    edit: &Edit,
) -> Result<Vec<SolvedTier>, DesignSolveError> {
    // The finish-only edits (see `Edit::keeps_masts`) keep `previous`, whatever else the
    // design authors: none of them is a `TierTarget` input.
    match edit.mast_effect() {
        MastEffect::Finish | MastEffect::Inert => Ok(previous.to_vec()),
        // With any `TierTarget` authored, a target's mast can depend on the girdle
        // width, the preform, the cheater offsets or another target (see
        // `crate::design::targets`), so the edits that feed those need a solve.
        MastEffect::TargetInput if design.tier_targets.is_empty() => Ok(previous.to_vec()),
        MastEffect::TargetInput | MastEffect::Full => design.solve(),
        // The solve does not depend on which tiers the edit touched (see the module docs).
        MastEffect::Dirty => design.resolve_dirty(previous, &BTreeSet::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The round brilliant at width 6.5 with tier 3 constrained by `third` and, when given,
    /// a target on one tier.
    fn sized_brilliant(
        third: MeetConstraint,
        target: Option<(usize, crate::design::TierTarget)>,
    ) -> Design {
        use crate::{
            design::{ConstraintTier, ScheduleMeta},
            preform::PreformSpec,
        };

        let mut design = Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        );
        design.girdle_diameter_mm = Some(6.5);
        design.tiers[3].constraint = third;
        if let Some((index, target)) = target {
            let id = design.tier_id_at(index).expect("tier must exist");
            design.tier_targets.insert(id, target);
        }
        design
    }

    #[test]
    fn a_size_edit_moves_the_targets_and_every_tier_without_a_fixed_depth() {
        use crate::{design::TierTarget, preform::PreformSpec};
        /// The third tier's constraint, the target set on one tier and the tiers that move.
        type Row = (
            MeetConstraint,
            Option<(usize, TierTarget)>,
            &'static [usize],
        );

        let fixed = || MeetConstraint::ScaleReference(0.67);
        let depth = Some((5, TierTarget::DepthMm(2.8)));
        let named = MeetConstraint::MeetNamed(vec!["Girdle".into()]);
        let ratio = Some((4, TierTarget::GirdleThicknessRatio(0.03)));
        let rows: [Row; 6] = [
            (fixed(), None, &[]),
            (MeetConstraint::MeetExisting, None, &[]),
            (fixed(), depth, &[5]),
            (MeetConstraint::MeetExisting, depth, &[3, 5]),
            (named, depth, &[3, 5]),
            (fixed(), ratio, &[4]),
        ];
        for (third, target, expected) in rows {
            let case = format!("{third:?} {target:?}");
            let moved = sized_brilliant(third, target).tiers_moved_by_size();
            let expected: BTreeSet<usize> = expected.iter().copied().collect();
            assert_eq!(moved, expected, "{case}");
        }
        let empty = Design::fresh(PreformSpec::block(1.0, 1.0, 2.0), 96, 4, 1.62);
        assert_eq!(empty.tiers_moved_by_size(), BTreeSet::new());
    }

    #[test]
    fn every_mast_a_new_width_moves_is_in_the_named_set() {
        use crate::design::TierTarget;

        let mut design = sized_brilliant(
            MeetConstraint::MeetExisting,
            Some((5, TierTarget::DepthMm(2.8))),
        );
        let before = design.solve().expect("must solve");
        design.girdle_diameter_mm = Some(8.0);
        let after = design.solve().expect("must solve");
        let moved: BTreeSet<usize> = before
            .iter()
            .zip(&after)
            .enumerate()
            .filter(|(_, (old, new))| old.mast.to_bits() != new.mast.to_bits())
            .map(|(index, _)| index)
            .collect();
        assert!(moved.contains(&5), "{moved:?}");
        assert!(
            moved.is_subset(&design.tiers_moved_by_size()),
            "{moved:?}"
        );
    }

    /// Setting a target on a tier, and undoing it, always re-solves: the tier's mast source
    /// changes, whether or not another target is authored. The undo of the first target
    /// leaves the target map empty, and must still give the authored mast back.
    #[test]
    fn set_tier_target_is_a_full_solve_also_when_it_leaves_no_target() {
        use crate::{
            design::{ConstraintTier, Design, TierTarget},
            edit::History,
            preform::PreformSpec,
        };

        let mut design = Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            crate::design::ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        );
        design.girdle_diameter_mm = Some(6.5);
        let pavilion_main = 5;
        let baseline = design.solve().expect("every tier is pinned");

        let mut history = History::new();
        let set = Edit::SetTierTarget {
            index: pavilion_main,
            target: Some(TierTarget::DepthMm(2.8)),
        };
        history
            .apply(&mut design, set.clone())
            .expect("apply must succeed");
        assert!(!design.tier_targets.is_empty());
        let with_target = resolve_after_edit(&design, &baseline, &set).expect("must resolve");
        assert_eq!(with_target.len(), baseline.len());
        assert!(
            (with_target[pavilion_main].mast - baseline[pavilion_main].mast).abs() > 1e-3,
            "the depth target must have moved Pavilion Main"
        );

        let undo = history.peek_undo().cloned().expect("the edit is undoable");
        assert!(history.undo(&mut design).unwrap(), "undo must succeed");
        assert!(
            design.tier_targets.is_empty(),
            "the undo cleared the target"
        );
        let restored = resolve_after_edit(&design, &with_target, &undo).expect("must resolve");
        for (r, b) in restored.iter().zip(&baseline) {
            assert_eq!(
                r.mast.to_bits(),
                b.mast.to_bits(),
                "the authored mast comes back, not the resolved target's"
            );
        }
    }

    /// The girdle width is a target input and nothing else: with a target authored,
    /// `resolve_after_edit` solves again and the depth target's mast follows the new diameter;
    /// with none, it returns the masts it was given. Both answers come from the one
    /// classification of the edit.
    #[test]
    fn a_girdle_diameter_edit_re_solves_exactly_when_a_target_is_authored() {
        use crate::{
            design::{ConstraintTier, Design, ScheduleMeta, TierTarget},
            edit::History,
            preform::PreformSpec,
        };

        let pavilion_main = 5;
        for authored in [true, false] {
            let mut design = Design::new(
                PreformSpec::block(2.0, 1.0, 2.0),
                ScheduleMeta::standard_round_brilliant(),
                ConstraintTier::standard_round_brilliant(),
            );
            design.girdle_diameter_mm = Some(6.5);
            if authored {
                let id = design.tier_id_at(pavilion_main).expect("tier must exist");
                design.tier_targets.insert(id, TierTarget::DepthMm(2.8));
            }
            let baseline = design.solve().expect("must solve");
            let edit = Edit::SetGirdleDiameterMm {
                girdle_diameter_mm: Some(8.0),
            };
            History::new()
                .apply(&mut design, edit.clone())
                .expect("apply must succeed");
            let resolved = resolve_after_edit(&design, &baseline, &edit).expect("must resolve");
            let expected = if authored {
                design.solve().expect("must solve")
            } else {
                baseline.clone()
            };
            for (r, e) in resolved.iter().zip(&expected) {
                assert_eq!(r.mast.to_bits(), e.mast.to_bits(), "authored {authored}");
            }
            let moved = (resolved[pavilion_main].mast - baseline[pavilion_main].mast).abs() > 1e-3;
            assert_eq!(moved, authored, "the depth target follows the diameter");
        }
    }

    /// `Edit::keeps_masts` and `resolve_after_edit` agree: every finish-only edit (and a batch of
    /// only those) gets `previous` back unchanged, with and without authored targets, and an edit
    /// that does move masts is not classified as keeping them.
    #[test]
    fn keeps_masts_agrees_with_resolve_after_edit() {
        use crate::{design::Design, preform::PreformSpec};

        let mut design = Design::fresh(PreformSpec::block(1.0, 1.0, 2.0), 96, 4, 1.62);
        design.tiers.push(crate::design::ConstraintTier {
            angle_deg: 30.0,
            name: "A".to_string(),
            indices: vec![0.0, 24.0, 48.0, 72.0],
            constraint: MeetConstraint::ScaleReference(0.5),
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        });
        let previous = design.solve().expect("must solve");
        let finish_only = [
            Edit::SetMaterial {
                material: Box::default(),
            },
            Edit::SetRenderEffects {
                effects: crate::design::StoneRenderEffects::default(),
            },
            Edit::SetCrystalAxisPlan { plan: None },
            Edit::SetTierFrosting {
                index: 0,
                frosting: None,
            },
            Edit::SetTierSurface {
                index: 0,
                surface: None,
            },
            Edit::SetTierNote {
                index: 0,
                note: None,
            },
            Edit::SetDesignText {
                headers: vec!["New Title".into()],
                footnotes: vec!["F".into()],
            },
        ];
        for edit in &finish_only {
            assert!(edit.keeps_masts(), "{edit:?}");
            let batch = Edit::Batch(vec![edit.clone(), edit.clone()]);
            assert!(batch.keeps_masts(), "a batch of {edit:?}");
            for candidate in [edit, &batch] {
                let resolved =
                    resolve_after_edit(&design, &previous, candidate).expect("must resolve");
                assert_eq!(resolved.len(), previous.len());
                for (r, p) in resolved.iter().zip(&previous) {
                    assert_eq!(r.mast.to_bits(), p.mast.to_bits(), "{candidate:?}");
                }
            }
        }
        let moving = Edit::SetConstraint {
            index: 0,
            constraint: MeetConstraint::ScaleReference(0.7),
        };
        assert!(!moving.keeps_masts());
        assert!(!Edit::Batch(vec![finish_only[0].clone(), moving]).keeps_masts());
        let turned = Edit::SetGearIndexOffset { teeth: 1.0 };
        assert!(!turned.keeps_masts());
        let text = Edit::SetDesignText {
            headers: Vec::new(),
            footnotes: Vec::new(),
        };
        assert!(!Edit::Batch(vec![text, turned]).keeps_masts());
        assert!(!Edit::RemoveTier { index: 0 }.keeps_masts());
    }

    #[test]
    fn an_edit_without_a_look_is_the_range_or_an_empty_batch() {
        let range = Edit::SetRiRangeChoice {
            choice: crate::native::RiRangeChoice::Estimate,
        };
        let cases = [
            (range.clone(), true),
            (Edit::Batch(Vec::new()), true),
            (Edit::Batch(vec![range]), false),
            (
                Edit::SetTierNote {
                    index: 0,
                    note: None,
                },
                false,
            ),
            (
                Edit::RetargetAngles {
                    changes: vec![(0, 40.0, 41.0)],
                },
                false,
            ),
        ];
        for (edit, expected) in cases {
            assert_eq!(edit.changes_no_look(), expected, "{edit:?}");
            assert!(!expected || edit.keeps_masts(), "{edit:?}");
        }
    }

    /// Undo, composed with [`resolve_after_edit`], must restore byte-identical
    /// geometry AND byte-identical re-derived masts -- the exact `SolvedTier`s
    /// [`crate::edit::History::apply`]/[`crate::edit::History::undo`] compose to,
    /// not merely numbers `Design::solve()` happens to reproduce. Uses
    /// [`crate::edit::History::peek_undo`] to learn which `Edit` an upcoming
    /// `undo()` will replay, the real caller pattern.
    #[test]
    fn undo_composed_with_resolve_after_edit_restores_the_original_masts_and_design_exactly() {
        use crate::{
            design::{ConstraintTier, Design},
            edit::History,
            preform::PreformSpec,
        };

        let mut design = Design::fresh(PreformSpec::block(1.0, 1.0, 2.0), 96, 4, 1.62);
        design.tiers.push(ConstraintTier {
            angle_deg: 30.0,
            name: "A".to_string(),
            indices: vec![0.0, 24.0, 48.0, 72.0],
            constraint: MeetConstraint::ScaleReference(0.5),
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        });
        design.tiers.push(ConstraintTier {
            angle_deg: 45.0,
            name: "B".to_string(),
            indices: vec![0.0, 24.0, 48.0, 72.0],
            constraint: MeetConstraint::MeetNamed(vec!["A".to_string()]),
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        });
        let original = design.clone();
        let baseline = design.solve().expect("must solve");

        let mut history = History::new();
        let edit = Edit::SetConstraint {
            index: 0,
            constraint: MeetConstraint::ScaleReference(0.7),
        };
        history
            .apply(&mut design, edit.clone())
            .expect("apply must succeed");
        let after_edit = resolve_after_edit(&design, &baseline, &edit).expect("resolve after edit");
        assert_ne!(
            design, original,
            "the edit must have actually changed something"
        );

        let undo_edit = history
            .peek_undo()
            .cloned()
            .expect("the edit above must be undoable");
        assert!(history.undo(&mut design).unwrap(), "undo must succeed");
        let restored =
            resolve_after_edit(&design, &after_edit, &undo_edit).expect("resolve after undo");

        assert_eq!(
            design, original,
            "undo must restore byte-identical geometry"
        );
        assert_eq!(restored.len(), baseline.len());
        for (r, b) in restored.iter().zip(&baseline) {
            assert_eq!(
                r.mast.to_bits(),
                b.mast.to_bits(),
                "undo must restore byte-identical masts too, not just design state"
            );
        }
    }
}
