//! The browser's Rough Planner screen (`ui/planner/*.slint`, state in `RoughPlanModel`).
//!
//! The screen is a full-window page over the editor, opened from Library > Plan Rough... and
//! closed with its header's Close; its model and results stay until the tab reloads. The pure
//! model, its texts and its run rules are the shared crates' (`pleochroma_editor::rough_planner`,
//! `pleochroma_cut_core::rough_plan`, `pleochroma_web_core::planner_library` and
//! `solve::rough`), the same ones the desktop window uses; this module is the page's glue:
//!
//! - [`wire`]: the model's constants (the cut face names), the material list and every
//!   callback the screen calls.
//! - [`open`] / [`hide`]: the screen switch (Library menu, Close, and the hide when a design is
//!   opened from the library, a file or the New Design dialog).
//! - [`steps`]: the four step cards' done marks, summaries, errors and the header subtitle,
//!   from `pleochroma_editor::rough_planner::steps`.
//! - [`rough`]: the Rough card and Shape Cuts controls, the 3D scan and the inclusions: base
//!   edits, cuts, undo and redo, Carat and Fit to Weight, mesh imports and inclusion edits,
//!   through the editor's `rough_planner` rules and `solve::rough` jobs.
//! - [`axis`]: the Crystal Axis card, the orientation rule of the plan and of one design, and
//!   the stone rows (pose, lock, reason, re-fit and free orientation).
//! - [`hand_off`]: Open in Editor: a planned stone's design opens in the editor through the
//!   library's Open Design path with the piece of rough, the stone's width and its crystal axis
//!   applied as one undoable edit.
//! - [`run`]: the Plan run on the planner lane of the Worker pool (the candidate designs, their
//!   cached measurements and files, progress, Cancel, Plan Again with More Time, the unsaved
//!   results question and the result rows).
//! - [`mailbox`]: the one hand-off to that lane.
//! - `settle`: the step every action takes first, which applies what is typed.
//! - [`saved`]: the Saved Plans tab: the list from the browser's `rough_plans` store, Open
//!   with its staleness check, Rename, Delete, Export as a `.psrd` download and Import.
//! - [`view`]: the 3D view of the rough: the camera, pointer picking, the view buttons and
//!   the frames drawn into `RoughPlanModel.view-image`.
//!
//! The exclusions from planning are read from the library store when the screen opens and
//! mirrored locally (the library screen's listing is patched with them), so Restore and the
//! candidate counts agree even when the library screen has not been opened in this tab.
//!
//! Nothing else here touches the open design or the design's autosave; [`hand_off`] opens a
//! planned stone's design in the editor.

mod axis;
mod hand_off;
mod mailbox;
mod measures;
mod results;
mod rough;
mod run;
mod saved;
mod settle;
mod snapshot;
mod steps;
mod view;

use crate::{
    AppWindow, RoughPlanModel, RoughPlanResult, UserGuideModel,
    app::{
        Ctx,
        push::{MessageKind, show_message},
    },
    library,
    storage::{library as store, library_record::LibraryEntry},
};
use pleochroma_cut_core::rough_plan::{RoughBase, saved::dto::RoughColourDto};
use pleochroma_editor::{
    guide::viewing_events::ROUGH_PLANNER_OPENED,
    rough_planner::{
        base::blank_model,
        cut_faces,
        exclusions::{self, Change},
        history::{HistoryEffect, ModelHistory},
        inputs::{
            DEFAULT_MATERIAL, MaterialChoice, append_custom_materials, built_in_choices,
            sort_choices,
        },
        library_link::HELP_FALLBACK,
        texts,
        typed_fields::{FieldTexts, ReasonDrafts},
    },
};
use pleochroma_web_core::{planner_library::candidate_ids, planner_place::ListPlace};
use slint::{ComponentHandle, Image, ModelRc, SharedString, VecModel};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
};

/// What the plan run on the planner Worker is doing.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum RunState {
    /// No plan runs.
    #[default]
    Idle,
    /// A plan was accepted and reads the library; no job is with the Worker yet.
    Preparing,
    /// A plan runs.
    Running,
    /// Cancel was pressed; the plan still runs until its answer arrives.
    Cancelling,
}

impl RunState {
    /// Whether a plan runs: a cancelling plan is still running.
    const fn is_running(self) -> bool {
        matches!(self, Self::Preparing | Self::Running | Self::Cancelling)
    }

    /// Whether Cancel was pressed for the running plan.
    const fn is_cancelling(self) -> bool {
        matches!(self, Self::Cancelling)
    }
}

/// What the planner knows between calls.
#[derive(Default)]
struct Planner {
    /// The rough model, its settings overrides and its undo history.
    history: ModelHistory,
    /// The material list `material-index` indexes into, sorted as the list shows it.
    choices: Vec<MaterialChoice>,
    /// The carat text the screen last wrote into `weighed-ct` itself: a field still holding it
    /// is not a weighing (`inputs::current_settings`).
    shown_carat: Option<String>,
    /// What the plan run is doing: idle, running, or cancelling.
    run: RunState,
    /// What of the results on screen a save has stored.
    saved: snapshot::Baseline,
    /// Bumped at every launch: an answer or progress report of an older run is dropped.
    epoch: u64,
    /// The finished plan on screen, if any: layouts, labels and what they were planned from,
    /// so a cancelled or failed rerun brings them back.
    shown: Option<results::ShownPlan>,
    /// Where the cutter was in the list when a plan was launched: a cancelled or failed run
    /// brings the place back with the list.
    set_aside: ListPlace,
    /// The designs' planner measurements: the cached ones read for a plan and the fresh ones
    /// the Worker measured, by library entry id, each with the revision it was made from.
    measures: measures::Measures,
    /// The color of the rough of an opened plan, with the base it was modelled on: the
    /// results planned on that base and saved again carry it.
    rough_colour: Option<(RoughBase, RoughColourDto)>,
    /// Titles of the designs excluded from planning, by library entry id.
    excluded: BTreeMap<i64, String>,
    /// The Rough card's live state: the last readout, pending fields and the scan's report.
    shape: rough::ShapeState,
    /// Bumped whenever a new result list is installed or the screen is emptied: the view drops
    /// the result scenes and design meshes built for an older list.
    plan_epoch: u64,
    /// The `plan_epoch` whose rows are in the window; `None` when it is empty.
    rows_epoch: Option<u64>,
    /// Bumped at every design-mesh request: answers of older requests are dropped.
    mesh_epoch: u64,
    /// Decoded library thumbnails by design id; `None` is "looked up, there is none".
    thumbs: BTreeMap<String, Option<Image>>,
    /// Design ids whose thumbnails are being read right now.
    thumbs_fetching: BTreeSet<String>,
    /// The saved plan the shown layouts came from, while its banner is up: renaming it
    /// rewrites the banner.
    loaded: Option<saved::LoadedPlanRef>,
    /// The Reasons the cutter gave the locked stones of the selected result at the last plan
    /// start, in the order those stones are listed: the fresh results give them back to the
    /// locked tail stones of their layouts.
    kept_reasons: Vec<String>,
    /// Bumped by every open from the Saved Plans list: an answer of an older open is dropped.
    open_seq: u64,
    /// Bumped by every reading of the Saved Plans list: an older answer that arrives last is
    /// dropped.
    list_seq: u64,
    /// Bumped by every Open in Editor: an older one still reading its design is dropped.
    hand_off_seq: u64,
    /// The Crystal Axis state that is not part of the undoable model.
    axis: axis::AxisPage,
    /// What the page last wrote into the fields of the axis and the two rule editors.
    texts: FieldTexts,
    /// The Reasons being typed at the stones.
    reasons: ReasonDrafts,
    /// The result list (`plan_epoch`) and result whose stone rows the window shows.
    rows_of: Option<(u64, usize)>,
    /// The save that waits for the store or for the question about a taken name.
    pending_save: Option<results::PendingSave>,
    /// Whether the screen has been opened once: the guide's rough-axis fact is `None` until.
    opened: bool,
}

impl Planner {
    /// After every change of the history: the notes that told of an outcome go when the
    /// results were edited.
    fn after_history(&mut self) {
        if self.history.take_effect() == HistoryEffect::ResultsEdited {
            self.axis.stone_notes.forget_outcomes();
        }
    }
}

thread_local! {
    static STATE: RefCell<Planner> = RefCell::new(Planner::default());
}

/// Runs `f` on the planner's state (never across an `.await`).
fn with_state<R>(f: impl FnOnce(&mut Planner) -> R) -> R {
    STATE.with_borrow_mut(f)
}

/// A model of strings for the material list and the excluded names.
fn string_model(items: Vec<String>) -> ModelRc<SharedString> {
    let items: Vec<SharedString> = items.into_iter().map(SharedString::from).collect();
    ModelRc::new(VecModel::from(items))
}

/// `n` as the `i32` a UI model's `int` holds (saturating).
fn count_i32(n: usize) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

/// Registers the planner model's constants and callbacks. Called from `editor::wire`.
pub fn wire(ui: &AppWindow, ctx: &Ctx) {
    let model = ui.global::<RoughPlanModel>();
    model.set_edge_options(string_model(cut_faces::edge_names()));
    model.set_corner_options(string_model(cut_faces::corner_names()));
    refresh_materials(ui, ctx);
    axis::wire(ui, ctx);
    hand_off::wire(ui, ctx);
    rough::wire(ui, ctx);
    view::wire(ui, ctx);
    results::wire(ui, ctx);
    saved::wire(ui, ctx);
    push_history_flags(ui);
    steps::push_steps(ui);

    let c = ctx.clone();
    model.on_open_planner(move || open(&c));
    let c = ctx.clone();
    model.on_close_planner(move || hide(&c));
    let c = ctx.clone();
    model.on_plan(move || run::plan(&c));
    let c = ctx.clone();
    model.on_cancel(move || run::cancel(&c));
    let c = ctx.clone();
    model.on_plan_more_time(move || run::plan_more_time(&c));
    let c = ctx.clone();
    model.on_confirm_replace(move |replace| run::answer_replace(&c, replace));
    let c = ctx.clone();
    model.on_new_model(move || new_model(&c));
    let c = ctx.clone();
    model.on_settle_fields(move || settle::settle_or_say(&c));
    let c = ctx.clone();
    model.on_open_help(move || open_help(&c));
    let weak = ui.as_weak();
    model.on_settings_changed(move || {
        if let Some(ui) = weak.upgrade() {
            steps::push_steps(&ui);
        }
    });
    let c = ctx.clone();
    model.on_restore_excluded(move |entry_id| restore_excluded(&c, entry_id));
    let c = ctx.clone();
    model.on_restore_all_excluded(move || restore_all_excluded(&c));
}

/// Opens the screen: Library > Plan Rough... shows it, takes the keyboard, fills the material
/// list, asks the library for its design counts and raises the lesson event. A plan already
/// running keeps running.
pub fn open(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<RoughPlanModel>();
    model.set_open(true);
    refresh_materials(&ui, ctx);
    with_state(|state| state.opened = true);
    model.set_filter_count(-1);
    model.set_library_count(-1);
    model.set_filter_count_text("counting...".into());
    model.set_library_count_text("counting...".into());
    push_history_flags(&ui);
    rough::refresh_readout(ctx, &ui);
    view::refresh(ctx);
    axis::sync(ctx, &ui);
    model.set_focus_pulse(model.get_focus_pulse().wrapping_add(1));
    refresh_library(ctx);
    saved::refresh_list(ctx);
    crate::editor::guide::raise(ctx, ROUGH_PLANNER_OPENED);
}

/// Hides the screen; its model, settings and results stay for the next open. Called by Close
/// and whenever another design replaces the open one (a library open, a file, New Design).
pub fn hide(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<RoughPlanModel>();
    if model.get_open() {
        // The screen closes in every case; a text that cannot be applied stays in its field.
        let _ = settle::settle_typed(ctx);
        model.set_open(false);
    }
}

/// Whether the Rough Planner's rough has a Crystal Axis: `None` until the planner was opened
/// in this session, else whether its orientation is set.
#[must_use]
pub fn rough_axis_known() -> Option<bool> {
    with_state(|state| {
        state
            .opened
            .then(|| state.history.model.orientation.is_some())
    })
}

/// Rebuilds the material list from the built-in materials and the stored custom materials,
/// keeping the picked one when it is still there.
fn refresh_materials(ui: &AppWindow, ctx: &Ctx) {
    let model = ui.global::<RoughPlanModel>();
    let picked = with_state(|state| {
        usize::try_from(model.get_material_index())
            .ok()
            .and_then(|index| state.choices.get(index).map(|choice| choice.name.clone()))
    });
    let mut choices = built_in_choices();
    {
        let app = ctx.state.borrow();
        let rows = app.custom_records.iter().map(|stored| {
            (
                stored.record.name.clone(),
                stored.record.specific_gravity.map(f64::from),
            )
        });
        append_custom_materials(&mut choices, rows);
    }
    sort_choices(&mut choices);
    let index = picked
        .and_then(|name| {
            choices
                .iter()
                .position(|choice| choice.name.eq_ignore_ascii_case(&name))
        })
        .or_else(|| {
            choices
                .iter()
                .position(|choice| choice.name == DEFAULT_MATERIAL)
        })
        .unwrap_or(0);
    let names: Vec<String> = choices.iter().map(|choice| choice.name.clone()).collect();
    model.set_materials(string_model(names));
    model.set_material_index(i32::try_from(index).unwrap_or(0));
    with_state(|state| state.choices = choices);
}

/// Pushes Undo and Redo availability from the model history, and whether the results on screen
/// hold something no save has stored.
pub fn push_history_flags(ui: &AppWindow) {
    let (can_undo, can_redo, unsaved) = with_state(|state| {
        (
            state.history.can_undo(),
            state.history.can_redo(),
            state.results_unsaved() && !state.run.is_running(),
        )
    });
    let model = ui.global::<RoughPlanModel>();
    model.set_can_undo(can_undo);
    model.set_can_redo(can_redo);
    model.set_results_unsaved(unsaved);
}

/// Reads the library's entries, exclusions among them, from the store in one transaction
/// and hands them to the library screen, which the planner's counts and rows read. A read
/// that a change overtook is made again and one that a newer read overtook is dropped; a
/// failed one says so and keeps what was known (Plan reads the store again itself).
fn refresh_library(ctx: &Ctx) {
    let first = library::generation::begin_read();
    let c = ctx.clone();
    crate::platform::spawn_local(async move {
        let mut read = first;
        let listed = loop {
            let listed = store::list_entries().await;
            if !library::generation::outdated_by_change(read) {
                break listed;
            }
            read = library::generation::begin_read();
        };
        match listed {
            Ok(list) => library::adopt(&c, read, list),
            Err(error) if library::generation::is_newest(read) => {
                if let Some(ui) = c.ui.upgrade() {
                    ui.global::<RoughPlanModel>().set_error_text(
                        format!(
                            "The library's exclusions could not be read: {}",
                            error.user_text()
                        )
                        .into(),
                    );
                }
                push_library(&c);
                library::read_failed(&c);
            }
            Err(_) => {}
        }
    });
}

/// The library holds `entries` now (read, imported, edited or deleted): measurements of
/// replaced designs are dropped and the exclusions follow. Called by the library screen
/// after each change.
pub fn library_changed(ctx: &Ctx, entries: &[LibraryEntry]) {
    with_state(|state| {
        state.measures.retain_current(entries);
        state.excluded = entries
            .iter()
            .filter(|entry| entry.planner_excluded)
            .map(|entry| (entry.item.id, entry.item.title.clone()))
            .collect();
    });
    push_library(ctx);
}

/// Pushes the candidate counts of both candidate choices and the excluded designs list into the
/// model, then refreshes the step cards that name them.
fn push_library(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<RoughPlanModel>();
    let (mut entries, records) = library::listing();
    let excluded = with_state(|state| state.excluded.clone());
    for entry in &mut entries {
        entry.planner_excluded = excluded.contains_key(&entry.item.id);
    }
    let query = library::current_query();
    let (filter_ids, _) = candidate_ids(&entries, &records, Some(&query));
    let (all_ids, _) = candidate_ids(&entries, &records, None);
    model.set_filter_count(count_i32(filter_ids.len()));
    model.set_library_count(count_i32(all_ids.len()));
    let filter_text = texts::group_thousands(filter_ids.len());
    let library_text = texts::group_thousands(all_ids.len());
    model.set_filter_count_text(filter_text.into());
    model.set_library_count_text(library_text.into());
    let listed = exclusions::display_order(&excluded);
    let ids: Vec<i32> = listed.iter().map(|&(id, _)| id).collect();
    let names: Vec<String> = listed.iter().map(|&(_, title)| title.to_owned()).collect();
    model.set_excluded_count(count_i32(listed.len()));
    model.set_excluded_ids(ModelRc::new(VecModel::from(ids)));
    model.set_excluded_names(string_model(names));
    steps::push_steps(&ui);
}

/// Takes the design `entry_id` back into the planner's candidates and says what changed.
fn restore_excluded(ctx: &Ctx, entry_id: i32) {
    let before = with_state(|state| state.excluded.get(&i64::from(entry_id)).cloned());
    let Some(design_id) = library_design_id(i64::from(entry_id)) else {
        show_message(
            ctx,
            MessageKind::Error,
            "That design is no longer in the library.",
        );
        return;
    };
    let change = Change::One {
        id: i64::from(entry_id),
        before: before.unwrap_or_default(),
        excluded: false,
    };
    let c = ctx.clone();
    store::set_planner_excluded(design_id, false, move |result| match result {
        Ok(Some(updated)) => {
            exclusion_stored(&c, updated);
            if let Some(ui) = c.ui.upgrade() {
                results::push_results(&c, &ui);
            }
            results::announce(&c, &exclusions::change_message(&change, &BTreeMap::new()));
        }
        Ok(None) => show_message(
            &c,
            MessageKind::Error,
            "That design is no longer in the library.",
        ),
        Err(error) => show_message(&c, MessageKind::Error, &error.user_text()),
    });
}

/// An exclusion change that the store took: the entry is the library's now, which makes
/// reads still under way outdated.
fn exclusion_stored(ctx: &Ctx, updated: LibraryEntry) {
    with_state(|state| {
        if updated.planner_excluded {
            state
                .excluded
                .insert(updated.item.id, updated.item.title.clone());
        } else {
            state.excluded.remove(&updated.item.id);
        }
    });
    library::entry_stored(ctx, updated);
    push_library(ctx);
}

/// The library's design id of the entry `entry_id`, when the listing has it.
fn library_design_id(entry_id: i64) -> Option<String> {
    library::listing()
        .0
        .into_iter()
        .find(|entry| entry.item.id == entry_id)
        .map(|entry| entry.design_id)
}

/// Takes every design excluded from planning back into the candidates, one store write after
/// the other, and says so when the last one is done.
fn restore_all_excluded(ctx: &Ctx) {
    let ids: Vec<i64> = with_state(|state| state.excluded.keys().copied().collect());
    if ids.is_empty() {
        return;
    }
    restore_batch(ctx, ids, 0);
}

/// Restores `ids[index..]` from `index` on; a failed write stops and says why.
fn restore_batch(ctx: &Ctx, ids: Vec<i64>, index: usize) {
    let Some(&entry_id) = ids.get(index) else {
        push_library(ctx);
        if let Some(ui) = ctx.ui.upgrade() {
            results::push_results(ctx, &ui);
        }
        results::announce(
            ctx,
            &exclusions::change_message(&Change::All, &BTreeMap::new()),
        );
        return;
    };
    let Some(design_id) = library_design_id(entry_id) else {
        with_state(|state| {
            state.excluded.remove(&entry_id);
        });
        restore_batch(ctx, ids, index + 1);
        return;
    };
    let c = ctx.clone();
    store::set_planner_excluded(design_id, false, move |result| match result {
        Ok(Some(updated)) => {
            exclusion_stored(&c, updated);
            restore_batch(&c, ids, index + 1);
        }
        Ok(None) => {
            with_state(|state| {
                state.excluded.remove(&entry_id);
            });
            restore_batch(&c, ids, index + 1);
        }
        Err(error) => {
            push_library(&c);
            show_message(&c, MessageKind::Error, &error.user_text());
        }
    });
}

/// The header's New Rough: asks before results that were not saved are replaced, then empties
/// the model as one undo step.
fn new_model(ctx: &Ctx) {
    if with_state(|state| state.run.is_running()) || !settle::settle_or_say(ctx) {
        return;
    }
    run::guard_unsaved_results(ctx, reset_model);
}

/// Empties the model and the results on screen.
fn reset_model(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    with_state(|state| {
        results::drop_pending(&ui, state);
        state.history.replace_model(blank_model());
        state.shown_carat = None;
        state.shown = None;
        state.kept_reasons.clear();
        state.reasons.clear();
        state.loaded = None;
        state.rough_colour = None;
        state.plan_epoch = state.plan_epoch.wrapping_add(1);
        state.rows_epoch = None;
        state.open_seq = state.open_seq.wrapping_add(1);
        state.axis.pick = pleochroma_editor::rough_planner::axis::state::PickMode::Off;
        state.axis.note = None;
        state.axis.turning = None;
        state.axis.stone_notes.clear_all();
        state.axis.design_rule_error = None;
    });
    let model = ui.global::<RoughPlanModel>();
    model.set_selected_cut(-1);
    model.set_model_error("".into());
    model.set_weighed_ct("".into());
    model.set_results(ModelRc::new(VecModel::from(Vec::<RoughPlanResult>::new())));
    model.set_summary("".into());
    model.set_skipped_count(0);
    model.set_expanded_index(-1);
    model.set_selected_result(-1);
    model.set_selected_group(-1);
    results::push_limit_mark(&model, None);
    model.set_results_unsaved(false);
    model.set_loaded_banner("".into());
    model.set_error_text("".into());
    rough::reset_fields(&ui);
    view::refresh(ctx);
    push_history_flags(&ui);
    axis::sync(ctx, &ui);
}

/// The header's Help: opens the browser User Guide, and writes the planning hint into the
/// view's hint line for when the dialog is closed again.
fn open_help(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    ui.global::<UserGuideModel>().set_open(true);
    ui.global::<RoughPlanModel>()
        .set_view_hint(HELP_FALLBACK.into());
}
