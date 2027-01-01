//! What the rest of the editor calls to empty the list, to hold and record a trial, to give a
//! trial its pattern figures and to hand the window's keys the library.

use super::{Catalogue, Hub, TrialOrigin, own_edit_recorded, record, refresh_with, with_hub};
use crate::{
    MainWindow,
    gui::editor::{baseline, state::EditorState},
};
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::Design;
use pleochroma_editor::trials::{HeldTrial, TrialPattern};
use pleochroma_vault::db::sqlite::Database;
use std::sync::{Arc, Mutex};

/// Empties the list: another design opened (`EditorState::replace_wholesale`).
pub(in crate::gui::editor) fn clear() {
    let _ = with_hub(Hub::clear_for_new_design);
}

/// Records `held` as a trial and shows the list; the trial's number.
pub(in crate::gui::editor) fn record_held(
    ui: &MainWindow,
    state: &EditorState,
    held: HeldTrial,
) -> Option<u32> {
    let (number, snap) = with_hub(|hub| {
        let number = hub.push(held);
        let materials = hub.catalogue.held_revision();
        (number, hub.snap_now(state, materials))
    })?;
    refresh_with(ui, Some(&snap));
    Some(number)
}

/// This window's catalogue of the library's custom materials (an empty one when the hub is in
/// use, which cannot happen on one thread unless a callback of ours pumped the event loop).
pub(in crate::gui::editor) fn window_catalogue() -> Catalogue {
    with_hub(|hub| hub.catalogue.clone()).unwrap_or_default()
}

/// The design `state` holds now, as a trial of `origin` that has no number yet (see
/// [`record::hold`]).
#[must_use]
pub(in crate::gui::editor) fn hold(
    state: &EditorState,
    origin: TrialOrigin,
    label: Option<String>,
) -> HeldTrial {
    record::hold(&window_catalogue(), state, origin, label)
}

/// Another design of the open document as a trial of `origin` that has no number yet (see
/// [`record::hold_design`]).
#[must_use]
fn hold_design(
    state: &EditorState,
    design: Design,
    solved: Option<Vec<SolvedTier>>,
    origin: TrialOrigin,
    label: Option<String>,
) -> HeldTrial {
    record::hold_design(&window_catalogue(), state, design, solved, origin, label)
}

/// Gives the window's keys the library (the Trials keys name a custom material's stored default
/// axis and its optics, read from it) and the Baseline strip the same catalogue.
pub(in crate::gui::editor) fn register_vault(db: &Arc<Mutex<Database>>) {
    let catalogue = Catalogue::new(db);
    let _ = with_hub(|hub| hub.catalogue = catalogue.clone());
    baseline::set_catalogue(catalogue);
}

/// Whether a trial can be recorded at this moment: the hub is free.
#[must_use]
pub(in crate::gui::editor) fn can_record() -> bool {
    with_hub(|_hub| ()).is_some()
}

/// Records the design `state` holds now as a trial of `origin`; `label` replaces the
/// automatic one from the tier diff.
pub(in crate::gui::editor) fn record_trial(
    ui: &MainWindow,
    state: &EditorState,
    origin: TrialOrigin,
    label: Option<String>,
) -> Option<u32> {
    record_held(ui, state, hold(state, origin, label))
}

/// Records the design `state` holds now, after a change that was applied to it (Use This
/// Angle, Use These Angles), as a trial of `origin`.
///
/// Whether the trial was recorded is ignored, because the edit is applied already. A caller
/// that promises a trial uses [`record_trial`].
pub(in crate::gui::editor) fn record_after_apply(
    ui: &MainWindow,
    state: &EditorState,
    origin: TrialOrigin,
) {
    record_trial(ui, state, origin, None);
    own_edit_recorded(state);
}

/// Records another design of the open document as a trial of `origin` (the design before a
/// Retarget Apply). Its figures are not known: "Re-score Trials" scores them.
pub(in crate::gui::editor) fn record_design(
    ui: &MainWindow,
    state: &EditorState,
    design: Design,
    solved: Option<Vec<SolvedTier>>,
    origin: TrialOrigin,
    label: Option<String>,
) -> Option<u32> {
    record_held(ui, state, hold_design(state, design, solved, origin, label))
}

/// Gives trial `number` the pattern figures a Paths run measured (the Paths lane calls this after
/// it recorded the trial). The view shows them at the next tick.
pub(in crate::gui::editor) fn set_pattern(number: u32, pattern: TrialPattern) {
    let _ = with_hub(|hub| {
        hub.book.set_pattern(number, pattern);
        hub.book_changed = true;
    });
}
