//! What the controls of the Paths view and the gallery do: the run, the preview, compare, apply,
//! save as variant, keep as trial, explore further, dismiss, the detail page and the live layers.
//!
//! Every function runs on the UI thread. Nothing here solves or traces: the run, the sensing, the
//! pictures and the detail page's traces are on worker threads (`run`, `sense_run`, `pictures`,
//! `detail`).

use super::{
    deps, detail, page,
    pictures::{self, PictureJob, PictureLight, Slot},
    refused,
    run::{self, Outcome, RunRequest, Tick},
    sense_run::{self, form_or_toast},
    state::{
        DetailCache, Landing, Origin, PanelState, PendingRun, StoredRun, next_run, next_run_id,
        with_panel,
    },
    view,
};
use crate::{
    MainWindow, OpticalModel, PathsAlone, PathsModel, PathsSection,
    bridge::render_thread::RenderContext,
    gui::{
        background::CancelOnDrop,
        editor::{
            compare::{VariantSide, open_variants_compare},
            stone_preview::{self, PreviewRequest, PreviewStatus},
            view::reclaim_viewport_for_editor,
        },
        long_jobs::{self, JobSpec, JobTicket},
        messages::MessageKind,
        show_toast,
        tutorial_events::raise,
        view_modes::EditViewMode,
    },
};
use kept::{remote_scorer, restore_from_cache, show_kept, show_run};
use pleochroma_cut_core::explore::ExploreResult;
use pleochroma_editor::{
    explore_view::{
        RockLayer, RockedPose, RunForm, RunProgress, Switch,
        observations::{announces_finished, is_complete_run},
        measured_rate, rocked_pose, selection_after_dismiss, selection_after_restore,
        text::{
            BUSY_TEXT, SHORT_RESULT_LIMIT, family_title, previewing_text, showing_layer_text,
        },
        visible_indices,
    },
    guide::{
        InspectorTab,
        solving_events::{PATHS_FINISHED, PATHS_PREVIEWED},
    },
    long_jobs::LongJob,
    material_lookup::design_stone_material,
    stone_preview::PreviewOwner,
};
use slint::ComponentHandle;
use std::sync::Arc;

/// The kept runs and how a finished one comes on screen.
mod kept;

pub(super) use kept::filed_key;
#[cfg(test)]
pub(super) use kept::{FreshRequest, kept_fresh_run, kept_run};

// ---------------------------------------------------------------------------------------------
// The mode
// ---------------------------------------------------------------------------------------------

/// The Paths view was picked (the segment or the Simple button): the Optimize tab's other view
/// goes away, and the last result of an unchanged design shows at once.
fn mode_changed(ui: &MainWindow) {
    crate::gui::commands::leave_tune_view(ui);
    // The narrow stack shows the cards first: the changes fold is closed.
    let model = ui.global::<PathsModel>();
    if model.get_cover_layout() {
        model.set_changes_open(false);
    }
    restore_from_cache(ui);
    page::cards_changed(ui, true);
}

/// Opens the Paths view from outside (a Check, the Optimize offer, the palette).
pub(super) fn open_paths(ui: &MainWindow) {
    crate::gui::commands::show_inspector_tab(ui, InspectorTab::Optimize);
    show_paths_view(ui);
}

/// Makes Paths the view of the Optimize tab.
pub(super) fn show_paths_view(ui: &MainWindow) {
    ui.global::<PathsModel>().set_active(true);
    mode_changed(ui);
}

/// Takes the Paths view off the Optimize tab.
pub(super) fn leave_paths_view(ui: &MainWindow) {
    ui.global::<PathsModel>().set_active(false);
}

// ---------------------------------------------------------------------------------------------
// The run
// ---------------------------------------------------------------------------------------------

/// "Explore Paths" and "Explore Further": starts a run from the open design, or from the path
/// `further` names.
pub(super) fn start_run(ui: &MainWindow, further: Option<(Arc<StoredRun>, usize)>) {
    if let Some(form) = form_or_toast(ui) {
        start_run_with(ui, &form, further);
    }
}

/// Starts a run with `form`. `true` when it began, or when its kept result is on screen.
pub(super) fn start_run_with(
    ui: &MainWindow,
    form: &RunForm,
    further: Option<(Arc<StoredRun>, usize)>,
) -> bool {
    let Some(deps) = deps() else {
        return false;
    };
    // A run and a look of this panel hold the job too, so a press while one works says why.
    if let Some(reason) = long_jobs::refusal(LongJob::DesignPaths) {
        show_toast(ui, &reason, MessageKind::Info);
        return false;
    }
    if !crate::gui::editor::drain_pending_edits(ui) {
        return false;
    }
    let (Some((open, _)), Some(origin)) = (deps.open_design(), deps.origin()) else {
        show_toast(ui, BUSY_TEXT, MessageKind::Info);
        return false;
    };
    // Explore Further goes on from what the level was made for: a level of another design, stone
    // or document is never continued.
    if further.is_some() && refused(ui, &deps) {
        return false;
    }
    let custom = deps.custom_materials();
    let gem = match design_stone_material(&open, &custom) {
        Ok(stone_material) => stone_material.rendered(0.0),
        Err(problem) => {
            show_toast(ui, &problem.sentence(), MessageKind::Warning);
            return false;
        }
    };
    let remote = remote_scorer();
    let first_level = further.is_none();
    let chain_material = further.as_ref().map(|(run, _)| (*run.material).clone());
    let further_from = further
        .as_ref()
        .map(|(run, index)| Box::new(run.result.paths[*index].clone()));
    let (design, further_request, from_title) = match further {
        Some((run, index)) => {
            let path = &run.result.paths[index];
            (
                path.design.clone(),
                Some((Arc::clone(&run.result), path.id)),
                family_title(path.family).to_owned(),
            )
        }
        None => (open, None, String::new()),
    };
    let specific_gravity = deps.gravity_of(&design);
    let pending = PendingRun {
        design: Arc::new(design.clone()),
        gem: Arc::new(gem),
        specific_gravity,
        config: form.config(),
        options: form.options(),
        size_label: form.size.label(),
        origin,
        from_title,
        first_level,
        further_from,
    };
    // The same design, options and seed give the same result: a kept one is shown.
    if show_kept(ui, &pending, remote.as_deref()) {
        return true;
    }
    let request = RunRequest {
        design,
        custom,
        specific_gravity,
        material: chain_material,
        config: pending.config,
        options: pending.options.clone(),
        remote: remote.clone(),
        further: further_request,
    };
    begin(ui, &deps, pending, request, remote.is_some())
}

/// Takes the job of a run, marks the panel busy and starts the worker. A run that may not start
/// changes nothing and answers `false`.
fn begin(
    ui: &MainWindow,
    deps: &super::Deps,
    pending: PendingRun,
    request: RunRequest,
    on_server: bool,
) -> bool {
    let cancel = CancelOnDrop::new();
    let Some(ticket) = begin_job(ui) else {
        return false;
    };
    // A path previewed on the stone is taken off before any run starts,
    // Explore Further included, so the viewport shows the real design again.
    end_preview(ui);
    page::back_to_paths(ui);
    if pending.first_level {
        pictures::clear();
        with_panel(super::state::PanelState::drop_result);
    }
    let epoch = with_panel(|panel| {
        panel.epoch = next_run();
        panel.progress = RunProgress::default();
        panel.server.fell_back = false;
        panel.server.scoring_on_server = on_server;
        panel.in_flight.cancelling = false;
        panel.status = None;
        // A run replaces the cards, so an open detail page closes with them.
        panel.detail_open = false;
        panel.run_base = None;
        panel.run_light = Some(PictureLight::capture(&deps.render_ctx));
        panel.pending = Some(pending);
        panel.ticket = Some(ticket);
        panel.epoch
    });
    run::spawn(
        &ui.as_weak(),
        request,
        cancel.shared(),
        epoch,
        on_tick,
        on_done,
    );
    with_panel(|panel| panel.cancel = Some(cancel));
    // A run start opens the gallery in every layout: its header carries the run line.
    ui.global::<PathsModel>().set_gallery_open(true);
    view::push_all(ui);
    true
}

/// The job of a run, with the chip whose Cancel stops it; `None`, with the refusal told, while
/// another job blocks it.
fn begin_job(ui: &MainWindow) -> Option<JobTicket> {
    let weak = ui.as_weak();
    let spec = JobSpec::with_chip(
        LongJob::DesignPaths,
        "Design Paths",
        Box::new(move || {
            if let Some(ui) = weak.upgrade() {
                stop(&ui);
            }
        }),
    );
    long_jobs::begin_or_tell(ui, spec)
}

/// The ticker's report, on the UI thread.
pub(super) fn on_tick(ui: &MainWindow, epoch: u64, tick: Tick) {
    let has_base = tick.base.is_some();
    let fraction = with_panel(|panel| panel.apply_tick(epoch, tick));
    if let Some((fraction, Some(job))) = fraction {
        long_jobs::progress(job, fraction);
    }
    view::push_run(ui);
    if has_base {
        view::push_base(ui);
    }
}

/// Ends the job of the run. The ticket leaves the panel first: ending it runs Slint code.
fn end_run_services(ui: &MainWindow) {
    let ticket = with_panel(|panel| panel.ticket.take());
    if let Some(ticket) = ticket {
        ticket.finish(ui);
    }
}

/// The worker's end, on the UI thread.
fn on_done(ui: &MainWindow, epoch: u64, outcome: Outcome) {
    let pending = with_panel(|panel| {
        if panel.epoch != epoch {
            return None;
        }
        panel.cancel = None;
        panel.in_flight.cancelling = false;
        let gave_up = matches!(&outcome, Outcome::Finished(finished) if finished.gave_up);
        panel.server.fell_back = panel.server.fell_back || gave_up || panel.progress.restarted;
        panel.pending.take()
    });
    let Some(pending) = pending else {
        return;
    };
    end_run_services(ui);
    // A result of document A is never filed under document B.
    if let Some(now) = replaced_since(&pending) {
        with_panel(|panel| panel.discard_replaced_run(&now));
        let status = with_panel(|panel| panel.status_text());
        show_toast(ui, &status, MessageKind::Warning);
        view::push_all(ui);
        return;
    }
    match with_panel(|panel| panel.land(outcome, &pending.origin)) {
        Landing::Show(finished) => store_result(
            ui,
            &pending,
            finished.result,
            finished.material,
            finished.elapsed.as_secs_f64(),
        ),
        // "Cancelling" on the button was the answer.
        Landing::Cancelled => view::push_all(ui),
        Landing::Problem(text) => {
            show_toast(ui, &text, MessageKind::Error);
            view::push_all(ui);
        }
    }
}

/// The open design, when its document is another one than the run started from.
fn replaced_since(pending: &PendingRun) -> Option<Origin> {
    deps()
        .and_then(|deps| deps.origin())
        .filter(|now| !pending.origin.is_same_document(now))
}

/// The open document was replaced: every result and picture of the old
/// one goes, and a run in flight is cancelled.
pub(super) fn document_replaced(ui: &MainWindow) {
    pictures::clear();
    with_panel(|panel| {
        panel.drop_result();
        if let Some(cancel) = &panel.cancel {
            cancel.cancel();
            panel.in_flight.cancelling = true;
        }
    });
    sense_run::drop_sense(ui);
    ui.global::<PathsModel>().set_gallery_open(false);
    view::push_all(ui);
}

/// Files a finished run, shows its cards and starts their pictures.
pub(super) fn store_result(
    ui: &MainWindow,
    pending: &PendingRun,
    result: ExploreResult,
    material: pleochroma::optics::materials::GemMaterial,
    elapsed_seconds: f64,
) {
    let key = filed_key(pending, &result.scored_on);
    let light = with_panel(|panel| panel.run_light.take());
    let short = result.paths.len() < SHORT_RESULT_LIMIT;
    let complete = is_complete_run(&result);
    let units = pending
        .config
        .budget
        .total_units_for(pending.config.tilt_rating_range_deg);
    let run = Arc::new(StoredRun {
        id: next_run_id(),
        key,
        result: Arc::new(result),
        design: Arc::clone(&pending.design),
        material: Arc::new(material),
        gem: Arc::clone(&pending.gem),
        specific_gravity: pending.specific_gravity,
        size_label: pending.size_label,
        light: std::sync::Mutex::new(light),
    });
    let base = with_panel(|panel| {
        panel.keep_run(&run);
        panel.progress = RunProgress::default();
        if complete && !panel.server.fell_back {
            panel.rate = measured_rate(units, elapsed_seconds).or(panel.rate);
        }
        if short {
            panel.page.set_open(PathsSection::Tried, true);
        }
        panel.run_base.take()
    });
    // A borrowed editor state cannot say which design is open, so the result counts as not fresh.
    let fresh = deps()
        .and_then(|deps| deps.origin())
        .is_some_and(|now| pending.origin.is_current(&now));
    let news = finished_is_news(fresh, &run.result);
    if pending.first_level
        && fresh
        && let Some(base) = base
    {
        sense_run::store(ui, pending.origin.generation, base);
    }
    let from = if pending.first_level {
        ""
    } else {
        &pending.from_title
    };
    // A preview started while the run worked is taken off before the new cards replace its path.
    show_run(ui, &run, from, pending.origin.clone(), pending.first_level);
    if news {
        raise(ui, PATHS_FINISHED);
    }
}

/// Whether a finished run is news for the lesson: it is of the open design and has an answer.
#[must_use]
pub(super) const fn finished_is_news(fresh: bool, result: &ExploreResult) -> bool {
    fresh && announces_finished(result)
}

/// "Cancel".
pub(super) fn stop(ui: &MainWindow) {
    with_panel(|panel| {
        if let Some(cancel) = &panel.cancel {
            cancel.cancel();
            panel.in_flight.cancelling = true;
        }
    });
    let job = with_panel(|panel| panel.ticket.as_ref().map(JobTicket::id));
    if let Some(job) = job {
        long_jobs::stopping(job);
    }
    view::push_run(ui);
}

// ---------------------------------------------------------------------------------------------
// The pictures
// ---------------------------------------------------------------------------------------------

/// "Refresh Pictures": the pictures are made again under the viewport's light now, and the result
/// keeps that light.
pub(super) fn refresh_pictures(ui: &MainWindow) {
    let (Some(deps), Some(level)) = (deps(), with_panel(|panel| panel.level().cloned())) else {
        return;
    };
    level
        .run
        .set_picture_light(PictureLight::capture(&deps.render_ctx));
    start_pictures(ui);
    view::push_all(ui);
}

/// Starts the pictures of the shown result under the light the result was made under.
pub(super) fn start_pictures(ui: &MainWindow) {
    let (Some(deps), Some(level)) = (deps(), with_panel(|panel| panel.level().cloned())) else {
        return;
    };
    let run = &level.run;
    let light = run.picture_light().unwrap_or_else(|| {
        let light = PictureLight::capture(&deps.render_ctx);
        run.set_picture_light(light.clone());
        light
    });
    let mut jobs = vec![PictureJob {
        slot: Slot::Base,
        design: Arc::clone(&run.design),
        axis: RockedPose::FIRST.axis,
        tilt_deg: RockedPose::FIRST.tilt_deg,
    }];
    for path in &run.result.paths {
        let pose = rocked_pose(&path.base_figures, &path.figures);
        jobs.push(PictureJob {
            slot: Slot::Card(path.id.0),
            design: Arc::new(path.design.clone()),
            axis: pose.axis,
            tilt_deg: pose.tilt_deg,
        });
    }
    with_panel(PanelState::pictures_replaced);
    pictures::start(ui, &run.material, &light, &run.design, jobs);
    // Asked after the start, which has cleared the mark of an earlier worker.
    mark_light_difference(&deps);
}

/// Sets whether the viewport's light differs from the shown result's; `true` when it changed.
pub(super) fn mark_light_difference(deps: &super::Deps) -> bool {
    let shown = with_panel(|panel| panel.level().map(|level| Arc::clone(&level.run)));
    // Pictures whose worker never ran or died are offered again the same way.
    let differs = shown.is_some_and(|run| {
        pictures::worker_lost()
            || run
                .picture_light()
                .is_some_and(|made| !made.same_as(&PictureLight::capture(&deps.render_ctx)))
    });
    with_panel(|panel| std::mem::replace(&mut panel.can_refresh_pictures, differs) != differs)
}

// ---------------------------------------------------------------------------------------------
// The cards
// ---------------------------------------------------------------------------------------------

/// Ends the preview of a path that holds the stone; another owner's preview stays. Never call
/// it inside `with_panel`.
pub(super) fn end_preview(ui: &MainWindow) {
    if let Some((owner @ PreviewOwner::Path { .. }, _)) = stone_preview::current(ui) {
        stone_preview::end(ui, &owner);
    }
}

/// A card was selected.
pub(super) fn select(ui: &MainWindow, card: i32) {
    with_panel(|panel| {
        if let Some(level) = panel.level_mut() {
            level.selected = card;
        }
    });
    page::cards_changed(ui, false);
}

/// "Preview" of a card, a toggle.
pub(super) fn preview(ui: &MainWindow, card: i32) {
    let Some(selected) = detail::path_for_card(card) else {
        return;
    };
    let path = &selected.run.result.paths[selected.path_index];
    let owner = PreviewOwner::Path {
        run: selected.run.id,
        path: path.id,
    };
    if stone_preview::status_of(ui, &owner) != PreviewStatus::Off {
        stone_preview::end(ui, &owner);
        view::push_all(ui);
        return;
    }
    // A refusal is told by the preview itself.
    let shown = stone_preview::show(
        ui,
        PreviewRequest {
            owner,
            design: path.design.clone(),
            reveal: true,
        },
    );
    view::push_all(ui);
    if shown {
        let text = previewing_text(&detail::title_of(&selected));
        page::show_picture_alone(ui, PathsAlone::Preview, &text);
        raise(ui, PATHS_PREVIEWED);
    }
}

/// The two sides of "Compare...": the open design, and the path of `selected`.
pub(super) fn compare_sides(selected: &detail::Selected) -> [VariantSide; 2] {
    let path = &selected.run.result.paths[selected.path_index];
    [
        VariantSide::open_design(),
        VariantSide::fixed(path.design.clone(), detail::title_of(selected)),
    ]
}

/// "Compare...": the open design and the path in the Compare window.
pub(super) fn compare(_ui: &MainWindow, card: i32) {
    let Some(selected) = detail::path_for_card(card) else {
        return;
    };
    let [open, path] = compare_sides(&selected);
    open_variants_compare(open, path);
}

/// "Explore Further" from a card.
pub(super) fn explore_further(ui: &MainWindow, card: i32) {
    if let Some(selected) = detail::path_for_card(card) {
        start_run(ui, Some((selected.run, selected.path_index)));
    }
}

/// "Dismiss": takes the card out of this result.
pub(super) fn dismiss(ui: &MainWindow, card: i32) {
    let Some(selected) = detail::path_for_card(card) else {
        return;
    };
    let id = selected.run.result.paths[selected.path_index].id;
    stone_preview::end(
        ui,
        &PreviewOwner::Path {
            run: selected.run.id,
            path: id,
        },
    );
    with_panel(|panel| {
        if let Some(level) = panel.level_mut() {
            // The selection follows its path id, not its position.
            let shown: Vec<u32> = visible_indices(&level.run.result, &level.dismissed)
                .into_iter()
                .map(|index| level.run.result.paths[index].id.0)
                .collect();
            level.selected = selection_after_dismiss(&shown, level.selected, id.0);
            level.dismissed.insert(id.0);
        }
    });
    page::cards_changed(ui, true);
}

/// "Show dismissed (n)".
pub(super) fn show_dismissed(ui: &MainWindow) {
    with_panel(|panel| {
        if let Some(level) = panel.level_mut() {
            // The selection follows its path id back into the full list.
            let shown: Vec<u32> = visible_indices(&level.run.result, &level.dismissed)
                .into_iter()
                .map(|index| level.run.result.paths[index].id.0)
                .collect();
            let all: Vec<u32> = level
                .run
                .result
                .paths
                .iter()
                .map(|path| path.id.0)
                .collect();
            level.selected = selection_after_restore(&shown, &all, level.selected);
            level.dismissed.clear();
        }
    });
    page::cards_changed(ui, true);
}

/// The breadcrumb's "Start".
pub(super) fn breadcrumb_start(ui: &MainWindow) {
    end_preview(ui);
    with_panel(|panel| {
        panel.levels.truncate(1);
        panel.reset_detail(DetailCache::default());
    });
    start_pictures(ui);
    page::cards_changed(ui, true);
}

/// "Explore Again Without Meet Points": a run with the option off. The option on screen changes
/// only when that run began, so the form names what the result was made with.
pub(super) fn explore_again_without_meet_points(ui: &MainWindow) {
    let Some(form) = form_or_toast(ui) else {
        return;
    };
    let form = RunForm {
        switches: form.switches.with(Switch::KeepMeetPoints, false),
        ..form
    };
    if start_run_with(ui, &form, None) {
        ui.global::<PathsModel>().set_keep_meet_points(false);
        view::push_all(ui);
    }
}

// ---------------------------------------------------------------------------------------------
// The live layers
// ---------------------------------------------------------------------------------------------

/// The link of a weakness row: the Path-Traced view with Optical Diagnostics on and the row's
/// layer. A library design or a job view on the picture gives it back to the open design first.
/// The overlay looks at the design first when it has to.
pub(super) fn show_in_live_render(ui: &MainWindow, layer: i32) {
    let Some(layer) = RockLayer::from_code(layer) else {
        return;
    };
    let Some(deps) = deps() else {
        return;
    };
    let owner = RenderContext::lock(&deps.render_ctx).planes_owner;
    // Before the view is set: the end of a job view brings back the view the cutter had.
    if stone_preview::gives_the_picture_back(owner) {
        let Ok(state) = deps.state.try_borrow() else {
            show_toast(ui, BUSY_TEXT, MessageKind::Info);
            return;
        };
        reclaim_viewport_for_editor(ui, &deps.render_ctx, &state);
    }
    crate::gui::commands::set_solid_view_mode(ui, EditViewMode::PathTraced.raw());
    let optical = ui.global::<OpticalModel>();
    optical.set_enabled(true);
    optical.set_panel_open(true);
    optical.invoke_show_layer(layer.code());
    page::show_picture_alone(ui, PathsAlone::Layer, &showing_layer_text(layer));
}

#[cfg(test)]
mod tests;
