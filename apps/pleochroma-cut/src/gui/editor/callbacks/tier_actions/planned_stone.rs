//! A stone the Rough Planner hands to the editor: the design is loaded through the normal
//! Load Selected path (unsaved-changes guard included) and, once it is on the bench, the planned
//! piece, the real width and the adopted color are applied as ONE undoable edit.
//!
//! # The flow
//!
//! 1. [`open`] remembers the request, selects the design in the library and waits for the
//!    library detail to commit. The detail load is asynchronous, so the library only marks the
//!    entry as requested synchronously; [`detail_committed`] is called when the detail lands.
//! 2. When the detail commits, [`detail_committed`] moves the request to [`PENDING`] and invokes
//!    `EditorModel.load_selected`, exactly what the Load Selected button does. The editor's
//!    unsaved-changes guard may ask first; its Cancel drops the request ([`clear`]).
//! 3. When the design lands on the bench, `lifecycle::apply_loaded_design` asks
//!    [`take_for`] for the request of that very design (any other load drops it) and calls
//!    [`apply_pending`].
//! 4. A stone with a color is first written to the library by a job of the vault desk, which
//!    reads the own materials back ([`write_adoption`]); [`land_adoption`] takes the answer.
//!    The material, the stone's real girdle width and the preform are applied
//!    with [`apply_explicit_edits`]: one history entry, so one Undo takes the whole stone back.
//!    Once the design took it, the material list is published and the render points at the
//!    color material. A stone the design refuses, or one whose design has become another
//!    meanwhile, is taken out of the library again by a second job.
//!
//! The planner's two actions share this path, so a stone's color lands on the design it was
//! computed for and not on whatever design happened to be open.

use crate::gui::messages::MessageKind;
use super::materials_symmetry::{ExplicitChoice, apply_explicit_edits};
use crate::{
    EditorModel, LibraryModel, MainWindow, ViewportModel,
    bridge::render_thread::RenderContext,
    gui::{
        background::Lost,
        editor::{
            BUSY_EDIT_TEXT, drain_queued_edits, native_io::embedded_material_aliases,
            state::EditorState, view::SolidLastSolved,
        },
        library::detail::target::local_revision,
        main_window::custom_catalog::{
            CustomCatalog, publish_custom_catalog, read_custom_catalog,
        },
        render::{
            crystal_axis_ui,
            material::{ExplicitApply, with_view_follows},
        },
        rough_colour::{
            adopt_link::{self, RenderTarget},
            store::{CommittedAdoption, StagedAdoption, refusal_text},
        },
        show_toast,
        solid_preview::preview_state::SolidPreviewState,
        startup_settings::show_traced_material,
        vault_desk,
    },
};
use pleochroma_editor::{
    HistoryDesignId,
    rough_planner::hand_off::{PlannedStone, opened_text},
};
use pleochroma_vault::db::sqlite::Database;
use slint::ComponentHandle;
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex},
};

/// A planned stone to open in the editor.
pub(in crate::gui) struct PlannedStoneRequest {
    /// The planned stone: its design, preform, width, axis and rule record.
    pub stone: PlannedStone,
    /// The adopted color material (plans with a stored color), staged: nothing is in the
    /// vault until the design has landed on the bench and the editor takes the stone
    /// ([`apply_pending`]), so a cancelled unsaved-changes question leaves the cutter's
    /// materials alone.
    pub material: Option<StagedAdoption>,
    /// Whether the request comes from "Use Color" (the color is required and applied; the
    /// planner refuses a "Use Color" request without a staged material).
    pub use_color: bool,
    /// The library revision the stone's width and preform were computed from. The stone is
    /// refused when the design that commits for loading has another one.
    pub design_revision: Option<i64>,
    /// Whether the planner still shows the results and choices the stone was picked from;
    /// `None` for a request nothing can overtake. The planner's window stays usable while the
    /// editor asks its unsaved-changes question.
    pub results_current: Option<Box<dyn Fn() -> bool>>,
}

crate::gui::window_local::window_local! {
    /// The request waiting for its design's library detail to commit: set by [`open`], moved
    /// to [`PENDING`] by [`detail_committed`] and dropped by [`clear`], [`selection_cleared`]
    /// or a failed detail load.
    static SELECTING: Option<PlannedStoneRequest>, holds: Option::is_some;

    /// The request waiting for its design to land on the bench: set by [`detail_committed`],
    /// taken by [`take_for`] and dropped by [`clear`], [`selection_cleared`] or any other
    /// load.
    static PENDING: Option<PlannedStoneRequest>, holds: Option::is_some;

    /// Set while [`open`] itself invokes Load Selected, so the handler can tell its own load from
    /// one the person started.
    static OPENING: bool, holds: |_| false;
}

/// Runs `f` with [`OPENING`] set (see [`load_selected_invoked`]).
fn while_opening<R>(f: impl FnOnce() -> R) -> R {
    OPENING.set(true);
    let result = f();
    OPENING.set(false);
    result
}

/// Starts the hand-off: remembers the request and selects the design in the library. The
/// library detail load is asynchronous: [`detail_committed`] starts Load Selected once the
/// detail of this design commits. The guard may ask first; a Cancel drops the request
/// ([`clear`]).
///
/// The page of the main window is left alone here. The unsaved-changes question floats over
/// every page, so a Cancel leaves the cutter where they were; the Design place is shown when the
/// design lands, like every Load Selected (`lifecycle::apply_loaded_design`). The planner's own
/// caller raises the main window.
///
/// Refused with a toast, and nothing remembered, when the entry is beyond the library's `int`
/// range or the library does not start a detail load for it (the design is gone or unreadable):
/// Load Selected would otherwise load whatever design was selected before. A detail load that
/// fails later is reported by [`selection_failed`].
pub(in crate::gui) fn open(ui: &MainWindow, request: PlannedStoneRequest) {
    let Ok(id) = i32::try_from(request.stone.entry_id) else {
        show_toast(
            ui,
            "This design is beyond the library's id range, so it cannot be opened.",
            MessageKind::Error,
        );
        return;
    };
    clear();
    let library = ui.global::<LibraryModel>();
    library.invoke_select_diagram(id);
    // The detail request is recorded synchronously by the selection callback, while
    // `selected_entry_id` is only set when the metadata commit lands.
    if library.get_requested_entry_id() != id {
        show_toast(
            ui,
            "The library could not select this design, so it was not opened.",
            MessageKind::Error,
        );
        return;
    }
    // The row's own picture is not wanted: the stone shows once the editor has opened it, and a
    // Cancel leaves the picture with the design on the bench.
    if ui.global::<EditorModel>().get_has_design() {
        crate::gui::library::detail::target::decline_picture(ui);
    }
    SELECTING.set(Some(request));
}

/// The library detail of `entry_id` committed: when a planned stone was waiting for that
/// design's detail, moves it to the pending slot and invokes Load Selected, the way the
/// planner's Open in Editor hands to the editor. Returns whether it took the commit.
///
/// Load Selected loads exactly the committed revision (it refuses when the row changed after
/// the commit), so comparing it here ties the loaded design to the one the stone was
/// computed from without reading the library on the event loop.
pub(in crate::gui) fn detail_committed(ui: &MainWindow, entry_id: i64) -> bool {
    let committed = ui.global::<LibraryModel>().get_detail_revision();
    match promote_selection(entry_id, &committed) {
        Promotion::NotWaiting => return false,
        Promotion::Promoted => {
            while_opening(|| ui.global::<EditorModel>().invoke_load_selected());
        }
        Promotion::DesignChanged => show_toast(ui, DESIGN_CHANGED, MessageKind::Error),
    }
    true
}

/// What the toast says when the design was saved again while its stone was being prepared.
const DESIGN_CHANGED: &str = "The design changed while its stone was being prepared, so it was \
                              not opened. Open the stone again.";

/// What a detail commit did with a waiting request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Promotion {
    /// No request waits for this design.
    NotWaiting,
    /// The request now waits for the design to land.
    Promoted,
    /// The committed revision is not the one the request was computed from: dropped.
    DesignChanged,
}

/// Moves a planned stone waiting for `entry_id`'s detail into [`PENDING`], if it is the one
/// asked for and `committed` names its revision; any other design's commit leaves it alone.
fn promote_selection(entry_id: i64, committed: &str) -> Promotion {
    let request = SELECTING.with_mut(|selecting| {
        let matches = selecting
            .as_ref()
            .is_some_and(|request| request.stone.entry_id == entry_id);
        matches.then(|| selecting.take()).flatten()
    });
    let Some(request) = request else {
        return Promotion::NotWaiting;
    };
    if local_revision(request.design_revision) != committed {
        return Promotion::DesignChanged;
    }
    PENDING.set(Some(request));
    Promotion::Promoted
}

/// The detail pane lost its selection (a new detail load started, or the row was cleared):
/// a planned stone waiting for a selection or a landing cannot outlive it.
pub(in crate::gui) fn selection_cleared() {
    SELECTING.set(None);
    PENDING.set(None);
}

/// The library detail load for `entry_id` failed: when a planned stone was waiting for that
/// selection, tell the cutter and drop it.
pub(in crate::gui) fn selection_failed(ui: &MainWindow, entry_id: i64) {
    let failed = SELECTING.with_mut(|selecting| {
        let matches = selecting
            .as_ref()
            .is_some_and(|request| request.stone.entry_id == entry_id);
        matches.then(|| selecting.take()).flatten()
    });
    if failed.is_some() {
        show_toast(
            ui,
            "The library could not select this design, so it was not opened.",
            MessageKind::Error,
        );
    }
}

/// The pending request for the design that just landed on the bench, if it is the one asked
/// for. `source_entry_id` is the catalogue row the design was loaded from (`Some` only for a
/// local load); any other load drops the request, so it never waits for a later one.
pub(super) fn take_for(source_entry_id: Option<i64>) -> Option<PlannedStoneRequest> {
    let request = PENDING.take()?;
    (source_entry_id == Some(request.stone.entry_id)).then_some(request)
}

/// Drops a planned stone request (the unsaved-changes guard was cancelled, or the load
/// failed).
pub(super) fn clear() {
    SELECTING.set(None);
    PENDING.set(None);
}

/// `EditorModel.load_selected` was invoked: unless it is [`open`]'s own call, the person started
/// a load, and a request left behind (a Save that never landed, say) must not wait for it.
pub(super) fn load_selected_invoked() {
    if !OPENING.with(|opening| *opening) {
        clear();
    }
}

/// The editor's handles one apply needs. It owns them, so it can wait for a library job without
/// keeping a window alive.
pub(super) struct Bench {
    /// The editor's state (the design on the bench).
    pub state: Rc<RefCell<EditorState>>,
    /// The render context the preview traces.
    pub render_ctx: Arc<Mutex<RenderContext>>,
    /// The Solid preview worker's state.
    pub preview_state: Arc<SolidPreviewState>,
    /// The masts of the last solve.
    pub solid_last_solved: SolidLastSolved,
}

/// Applies the width and the preform of `request`, and the material `name` when there is one, to
/// the design on the bench as one edit; `install` runs only when the design took it.
fn apply_edits(
    ui: &MainWindow,
    bench: &Bench,
    request: &PlannedStoneRequest,
    name: Option<&str>,
    install: Option<&dyn Fn()>,
) -> ExplicitApply {
    apply_explicit_edits(
        ui,
        &bench.state,
        &bench.render_ctx,
        &bench.preview_state,
        &bench.solid_last_solved,
        &ExplicitChoice {
            name,
            width_mm: Some(request.stone.girdle_mm),
            preform: request.stone.preform.as_ref(),
            orientation: request.stone.orientation.as_ref(),
            axis_plan: request.stone.axis_plan.as_ref(),
            variant: None,
            install,
        },
    )
}

/// Writes the staged color and reads the own materials back, in one job: a separate read could
/// overtake the write. When the read fails the write is taken back. `read` is
/// [`read_custom_catalog`].
fn write_adoption(
    staged: &StagedAdoption,
    db: &Database,
    width: f64,
    read: impl FnOnce(&Database, f64) -> anyhow::Result<CustomCatalog>,
) -> anyhow::Result<(CommittedAdoption, CustomCatalog)> {
    let committed = staged.commit(db)?;
    match read(db, width) {
        Ok(catalog) => Ok((committed, catalog)),
        Err(error) => {
            let error = anyhow::anyhow!(
                "The planned stone was not applied: your own materials could not be read. \
                 {error:#}"
            );
            if let Err(kept) = committed.rollback(db) {
                return Err(kept.context(format!("{error:#}")));
            }
            Err(error)
        }
    }
}

/// What the answer of the write does with the stone.
#[derive(Debug, PartialEq, Eq)]
enum AfterWrite {
    /// Nothing was stored: say why.
    Tell(String),
    /// The color is stored and the stone may not be applied: take it back and say why.
    TakeBack(String),
    /// Apply the stone.
    Apply,
}

/// What the toast says when the design became another one while the color was written.
const DESIGN_MOVED: &str = "The design changed before the planned stone was applied, so nothing \
                            was applied. Open the stone again.";

/// `failed`: the sentence of a lost job or a failed write; nothing is stored then. `settled`:
/// the queued edits landed. `stale`: why the request may not be applied any more.
fn after_write(
    failed: Option<String>,
    settled: bool,
    same_design: bool,
    stale: Option<&str>,
) -> AfterWrite {
    if let Some(failed) = failed {
        return AfterWrite::Tell(failed);
    }
    if !settled {
        return AfterWrite::TakeBack(BUSY_EDIT_TEXT.to_owned());
    }
    if !same_design {
        return AfterWrite::TakeBack(DESIGN_MOVED.to_owned());
    }
    stale.map_or(AfterWrite::Apply, |refusal| {
        AfterWrite::TakeBack(refusal.to_owned())
    })
}

/// Takes a stored color out of the library again, off the window thread. A failure is told: a
/// material was left behind.
fn take_back(ui: &MainWindow, committed: CommittedAdoption) {
    vault_desk::write(
        ui,
        move |vault| vault.write(|db| committed.rollback(db)),
        |ui, answer| {
            let failed = match answer {
                Ok(Ok(())) => return,
                Ok(Err(error)) => refusal_text(&error),
                Err(lost) => {
                    lost.sentence("The color material could not be taken out of the library")
                }
            };
            show_toast(ui, &failed, MessageKind::Error);
        },
    );
}

/// The library answered: applies the stone, or takes its color back.
fn land_adoption(
    ui: &MainWindow,
    bench: &Bench,
    request: &PlannedStoneRequest,
    render: &RenderTarget,
    asked_for: &HistoryDesignId,
    answer: Result<anyhow::Result<(CommittedAdoption, CustomCatalog)>, Lost>,
) {
    let (failed, written) = match answer {
        Ok(Ok(written)) => (None, Some(written)),
        Ok(Err(error)) => (Some(refusal_text(&error)), None),
        Err(lost) => (
            Some(lost.sentence("The color of the planned stone could not be stored")),
            None,
        ),
    };
    // Before the design is compared: a waiting wheel nudge is an edit too.
    let settled = drain_queued_edits(ui);
    let same_design = bench.state.borrow().current_design_id() == *asked_for;
    match after_write(failed, settled, same_design, stale_refusal(request)) {
        AfterWrite::Tell(text) => show_toast(ui, &text, MessageKind::Error),
        AfterWrite::TakeBack(text) => {
            if let Some((committed, _)) = written {
                take_back(ui, committed);
            }
            let kind = if text == BUSY_EDIT_TEXT {
                MessageKind::Warning
            } else {
                MessageKind::Error
            };
            show_toast(ui, &text, kind);
        }
        AfterWrite::Apply => {
            let Some((committed, catalog)) = written else {
                return;
            };
            let name = committed.material_name().to_owned();
            // Read now: the apply holds the editor state, and the names cannot be read then.
            let embedded = embedded_material_aliases();
            let catalog = RefCell::new(Some(catalog));
            let install = || {
                if let Some(catalog) = catalog.borrow_mut().take() {
                    publish_custom_catalog(ui, &bench.render_ctx, &embedded, catalog);
                }
                render.point_at(&name);
            };
            let applied = finish(ui, bench, request, Some((name.as_str(), &install)));
            if applied != ExplicitApply::Design {
                take_back(ui, committed);
            }
        }
    }
}

/// Selects the material called `name` in the viewport's material list, as the material editor's
/// "Save and apply" does.
fn select_in_viewport(ui: &MainWindow, name: &str) {
    show_traced_material(ui, name);
}

/// The toast that says what was applied: the preform from the rough (when there is one), the
/// width, and the color material (when there is one), with a word when it replaced an earlier
/// one.
fn success_text(request: &PlannedStoneRequest, material: Option<&str>) -> String {
    let mut said = opened_text(&request.stone, material);
    if material.is_some()
        && request
            .material
            .as_ref()
            .is_some_and(StagedAdoption::replaces)
    {
        said.push_str(", which replaces the color made earlier");
    }
    said
}

/// What the toast says when the planner moved on before its stone could be applied.
const RESULTS_CHANGED: &str = "The planner changed while the design was being opened, so the \
                               stone was not applied. Open the stone again.";

/// Why `request` may not be applied any more, `None` when it may.
fn stale_refusal(request: &PlannedStoneRequest) -> Option<&'static str> {
    request
        .results_current
        .as_ref()
        .is_some_and(|current| !current())
        .then_some(RESULTS_CHANGED)
}

/// Applies `request` to the design on the bench. Without a color that happens at once; with one,
/// the color is written to the library first and [`land_adoption`] goes on.
pub(super) fn apply_pending(ui: &MainWindow, bench: Bench, request: PlannedStoneRequest) {
    // Checked before the staged color is written: a stale stone changes nothing.
    if let Some(refusal) = stale_refusal(&request) {
        show_toast(ui, refusal, MessageKind::Error);
        return;
    }
    let Some(staged) = request.material.clone() else {
        // The landing has settled the queued edits in this same turn.
        finish(ui, &bench, &request, None);
        return;
    };
    let render = match adopt_link::prepare_render() {
        Ok(render) => render,
        Err(message) => {
            show_toast(ui, &message, MessageKind::Error);
            return;
        }
    };
    let asked_for = bench.state.borrow().current_design_id();
    let width = f64::from(crate::gui::render::stone_width::shown_width(
        &bench.render_ctx,
    ));
    vault_desk::write(
        ui,
        move |vault| vault.write(|db| write_adoption(&staged, db, width, read_custom_catalog)),
        move |ui, answer| land_adoption(ui, &bench, &request, &render, &asked_for, answer),
    );
}

/// Applies the stone as one undoable edit, with the color material `name` and what installs it
/// when there is one. When the design refuses (`Busy`) nothing changes and the refusal, already
/// toasted, stands; when it takes the stone, a toast says what was applied.
fn finish(
    ui: &MainWindow,
    bench: &Bench,
    request: &PlannedStoneRequest,
    color: Option<(&str, &dyn Fn())>,
) -> ExplicitApply {
    let was_previewing = ui.global::<ViewportModel>().get_previewing();
    let (material, install) = color.unzip();
    let applied = apply_edits(ui, bench, request, material, install);
    match applied {
        // The refusal was toasted; reporting the stone as opened now would be false.
        ExplicitApply::Busy => {}
        ExplicitApply::Library | ExplicitApply::Job => show_toast(
            ui,
            "The design is not open in the editor, so the planned stone was not applied.",
            MessageKind::Error,
        ),
        ExplicitApply::Design => {
            if let Some(name) = material {
                select_in_viewport(ui, name);
            }
            if request.stone.orientation.is_some() {
                // The stone arrives with its crystal axis: show it.
                crystal_axis_ui::show_axis_for_session(ui);
            }
            let said = with_view_follows(ui, was_previewing, success_text(request, material));
            show_toast(ui, &said, MessageKind::Success);
            if request.use_color && material.is_none() {
                tracing::debug!("a planned stone asked for its color but arrived without one");
            }
            // A tutorial step may wait for a planned stone to arrive on the bench.
            crate::gui::tutorial_events::raise(
                ui,
                pleochroma_editor::guide::viewing_events::ROUGH_STONE_OPENED,
            );
        }
    }
    applied
}

#[cfg(test)]
pub(super) mod tests;
