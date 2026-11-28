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
use pleochroma::geometry::meet_solver::SolvedTier;
use std::collections::BTreeSet;

/// What an [`Edit`] does to the solved masts, from least to most. The order is the order in
/// which a batch takes the strongest effect of its sub-edits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum MastEffect {
    /// A finish, a note, the crystal-axis plan, the RI-range choice or tier-id
    /// bookkeeping: no mast, whatever the design authors.
    Finish,
    /// Concave tiers have no mast, meet constraint or target, and the flat solve never
    /// reads them, so none of these can move a flat mast.
    Inert,
    /// The preform, its offset, the girdle diameter or the schedule meta: no mast moves,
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
    /// crystal-axis plan, the RI-range choice or tier-id bookkeeping.
    ///
    /// [`resolve_after_edit`] uses it to keep `previous`, and the editor uses it to keep a
    /// solved design solved after such an edit, so the two cannot drift apart. A batch keeps
    /// the masts only when every sub-edit does. `_design` is the design after the edit; no
    /// variant reads it today, and it stays in the signature so one that must (like the five
    /// target-dependent edits of [`resolve_after_edit`]) needs no new one.
    #[must_use]
    pub fn keeps_masts(&self, _design: &Design) -> bool {
        self.mast_effect() == MastEffect::Finish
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
            | Self::RestoreTierId { .. } => MastEffect::Finish,
            Self::AddConcaveTier { .. }
            | Self::InsertConcaveTier { .. }
            | Self::RemoveConcaveTier { .. }
            | Self::ModifyConcaveTier { .. }
            | Self::MoveConcaveTier { .. }
            | Self::RestoreConcaveTierId { .. }
            | Self::RestoreConcaveIndices { .. } => MastEffect::Inert,
            // `SetMeta`'s `gear_reference_angle` rotates the planes, not the masts:
            // `Design::planes_from_solved` reads it fresh on every call.
            Self::SetPreform { .. }
            | Self::SetPreformYOffset { .. }
            | Self::SetGirdleDiameterMm { .. }
            | Self::SetMeta { .. } => MastEffect::TargetInput,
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
    if edit.keeps_masts(design) {
        return Ok(previous.to_vec());
    }
    match edit.mast_effect() {
        MastEffect::Finish | MastEffect::Inert => Ok(previous.to_vec()),
        // With any `TierTarget` authored, a target's mast can depend on the girdle
        // diameter, the preform, the cheater offsets or another target (see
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
    use pleochroma::geometry::meet_solver::MeetConstraint;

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
        ];
        for edit in &finish_only {
            assert!(edit.keeps_masts(&design), "{edit:?}");
            let batch = Edit::Batch(vec![edit.clone(), edit.clone()]);
            assert!(batch.keeps_masts(&design), "a batch of {edit:?}");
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
        assert!(!moving.keeps_masts(&design));
        assert!(!Edit::Batch(vec![finish_only[0].clone(), moving]).keeps_masts(&design));
        assert!(!Edit::RemoveTier { index: 0 }.keeps_masts(&design));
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
