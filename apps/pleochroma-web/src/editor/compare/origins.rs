//! The browser's compare origins: the two sides each entry opens on, the "Compare Against"
//! picker's state for Optimize, and the guard "Keep After" runs before handing over to the
//! originating feature's own Apply handler.
//!
//! Optimize opens inline in the main view area from the Optimize tab's "Compare...";
//! Retarget embeds the compare view in its dialog; snapshots and Design Paths cards open
//! the compare dialog view only. Nothing here can apply an edit: [`KeepGuard`] holds data
//! only, and the compare surface's keep handler calls the originating feature's Apply.

use std::rc::Rc;

use pleochroma::{geometry::meet_solver::SolvedTier, optics::materials::GemMaterial};
use pleochroma_cut_core::OptimizeOutcome;
use pleochroma_editor::{
    compare_view::{
        origins::{
            CURRENT_DESIGN_LABEL, NO_OPTIMIZE_RESULT, OPTIMIZE_RESULT_STALE, Reference,
            ReferenceOffer, optimize_candidate_label, optimize_keep_matches, pick_before,
        },
        session::CompareOrigin,
    },
    optimize_view::build_optimize_preview_design,
};

use super::CompareSide;
use crate::{
    app::Ctx,
    editor::{baseline, optimize, retarget},
};

/// What "Keep After" would commit, captured when the comparison opened. Compared against
/// the originating feature's current pending change by [`guard_still_matches`] before Keep
/// hands over to that feature's own Apply.
#[derive(Clone, PartialEq)]
pub enum KeepGuard {
    /// Optimize's held outcome and the design generation it ran against.
    Optimize {
        outcome: Box<OptimizeOutcome>,
        generation: u64,
    },
    /// Retarget's held proposal, its generation, its masts and the target material the
    /// dialog's picker names.
    Retarget(Box<retarget::RetargetGuard>),
    /// A snapshot or Design Paths comparison -- nothing to keep.
    ViewOnly,
}

/// Everything the compare surface needs to open a session.
pub struct OpenRequest {
    pub(super) origin: CompareOrigin,
    pub(super) guard: KeepGuard,
    pub(super) before: CompareSide,
    pub(super) after: CompareSide,
    pub(super) reference: ReferenceOffer,
    /// What the sides bring and the page's catalog does not hold.
    pub(super) materials: Vec<GemMaterial>,
}

/// Optimize: before is the live design, or the Baseline when it was set after a Retarget
/// and the picker chose "Original"; after is the candidate the Optimize preview would show
/// (`build_optimize_preview_design` of the held outcome).
///
/// # Errors
///
/// When no outcome is held, the design moved on since the search ran, or the outcome no
/// longer fits the design.
pub(super) fn optimize_request(ctx: &Ctx, wanted: Reference) -> Result<OpenRequest, String> {
    let (generation, outcome) =
        optimize::pending_for_compare().ok_or_else(|| NO_OPTIMIZE_RESULT.to_string())?;
    let (design, solved) = {
        let app = ctx.state.borrow();
        let Some(state) = app.design.as_ref() else {
            return Err("No design loaded.".to_string());
        };
        if state.session.current_generation() != generation {
            return Err(OPTIMIZE_RESULT_STALE.to_string());
        }
        (
            state.session.design.clone(),
            app.current_solved().map(<[SolvedTier]>::to_vec),
        )
    };
    let candidate = build_optimize_preview_design(&design, &outcome)?;
    let original = baseline::original_for_compare();
    let (before_design, before_label, reference) = pick_before(
        &design,
        original
            .as_ref()
            .map(|snapshot| (snapshot.design.clone(), snapshot.label.clone())),
        wanted,
    );
    let before_solved = match (&original, wanted) {
        (Some(snapshot), Reference::Original) => snapshot.solved.clone(),
        _ => solved,
    };
    Ok(OpenRequest {
        origin: CompareOrigin::Optimize,
        guard: KeepGuard::Optimize {
            outcome: Box::new(outcome),
            generation,
        },
        before: CompareSide {
            label: before_label,
            design: Rc::new(before_design),
            solved: before_solved,
        },
        after: CompareSide {
            label: optimize_candidate_label(None),
            design: Rc::new(candidate),
            solved: None,
        },
        reference,
        materials: Vec::new(),
    })
}

/// Retarget: before is the live design, after is the candidate the Retarget dialog's Apply
/// would leave behind (its angles, the re-anchored masts and the target material).
///
/// # Errors
///
/// When no proposal is held, it went stale, its target picker names an unusable material
/// or its edit no longer applies to the live design.
pub(super) fn retarget_request(ctx: &Ctx) -> Result<OpenRequest, String> {
    let sides: retarget::RetargetSides = retarget::request(ctx)?;
    let (design, solved) = {
        let app = ctx.state.borrow();
        let Some(state) = app.design.as_ref() else {
            return Err("No design loaded.".to_string());
        };
        (
            state.session.design.clone(),
            app.current_solved().map(<[SolvedTier]>::to_vec),
        )
    };
    Ok(OpenRequest {
        origin: CompareOrigin::Retarget,
        guard: KeepGuard::Retarget(Box::new(sides.guard)),
        before: CompareSide {
            label: CURRENT_DESIGN_LABEL.to_owned(),
            design: Rc::new(design),
            solved,
        },
        after: CompareSide {
            label: sides.after_label,
            design: Rc::new(sides.candidate),
            solved: None,
        },
        reference: ReferenceOffer::default(),
        materials: Vec::new(),
    })
}

/// Whether the originating feature's Apply would still commit exactly what the comparison
/// showed -- `false` once the pending outcome or proposal was rebuilt, consumed, dropped or
/// went stale while the comparison was open, and always for a view-only comparison.
pub(super) fn guard_still_matches(ctx: &Ctx, guard: &KeepGuard) -> bool {
    match guard {
        KeepGuard::Optimize {
            outcome,
            generation,
        } => {
            let pending = optimize::pending_for_compare();
            optimize_keep_matches(
                outcome,
                *generation,
                pending.as_ref().map(|(at, held)| (held, *at)),
                ctx.state.borrow().generation(),
            )
        }
        KeepGuard::Retarget(expected) => {
            retarget::current_guard(ctx).is_some_and(|now| now == **expected)
        }
        KeepGuard::ViewOnly => false,
    }
}
