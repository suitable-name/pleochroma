//! What the desktop knows about a design when a trial is recorded: the library's facts about a
//! custom material (the trial key) and what the Baseline strip has scored and solved. The trial
//! itself and its rules are `pleochroma_editor::trials`; a trial held before it has a number is
//! built from the editor state at the moment the cutter's change lands.

use super::default_axis::Catalogue;
use crate::gui::editor::{baseline, state::EditorState};
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::Design;
use pleochroma_editor::trials::{HeldTrial, StripState, TrialOrigin, hold_now, hold_other};
use std::sync::atomic::Ordering;

/// The trial key of `design` as it is: its material, effects and optics, and the index it is
/// scored at when it names no material.
#[must_use]
pub(super) fn key_of_design(catalogue: &Catalogue, design: &Design) -> String {
    catalogue.key_of(
        &design.material,
        &design.render_effects,
        design.meta.refractive_index,
    )
}

/// The design `state` holds now, as a trial of `origin`: its masts and figures when the strip
/// has them for this generation, otherwise figures to fill in when they arrive.
#[must_use]
pub(super) fn hold(
    catalogue: &Catalogue,
    state: &EditorState,
    origin: TrialOrigin,
    label: Option<String>,
) -> HeldTrial {
    let generation = state.current_generation();
    let strip = StripState {
        figures: baseline::design_figures(generation),
        solved: baseline::solved_masts(generation),
    };
    hold_now(
        &state.design,
        state.design_epoch.load(Ordering::Relaxed),
        generation,
        strip,
        &|design| key_of_design(catalogue, design),
        origin,
        label,
    )
}

/// Another design of the open document (the one before a Retarget Apply) as a trial of
/// `origin`. Its figures are not known: "Re-score Trials" scores them on demand.
#[must_use]
pub(super) fn hold_design(
    catalogue: &Catalogue,
    state: &EditorState,
    design: Design,
    solved: Option<Vec<SolvedTier>>,
    origin: TrialOrigin,
    label: Option<String>,
) -> HeldTrial {
    hold_other(
        design,
        solved,
        state.design_epoch.load(Ordering::Relaxed),
        &|design| key_of_design(catalogue, design),
        origin,
        label,
    )
}
