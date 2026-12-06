//! What the controls of the Paths view and the gallery do: the run, the preview, compare, apply,
//! save as variant, keep as trial, explore further, dismiss, the detail page and the live layers.
//!
//! Every function runs on the UI thread. Nothing here solves or traces: the run, the sensing, the
//! pictures and the detail page's traces are on worker threads (`run`, `sense_run`, `pictures`,
//! `detail`).

use super::{
    deps,
    detail::{self, Selected},
    pictures::{self, PictureJob, PictureLight, Slot},
    run::{self, Outcome, RunRequest, Tick},
    sense_run::{self, form_or_toast, other_action_running},
    state::{DetailCache, Level, PendingRun, RunProgress, StoredRun, move_selection, with_panel},
    view::{self, each_model},
};
use crate::{
    MainWindow, OpticalModel, PathsModel,
    gui::{
        batch::pattern_score::RemoteScorer,
        editor::{
            callbacks::{HistoryMove, refresh_after_renumbering_move},
            compare::{VariantSide, open_variants_compare},
            material_lookup::{EditorMaterialLookup, resolved_gem_material},
            trials::{self, TrialOrigin},
            variants::save_design,
            view::{submit_design_ghost_preview, submit_preview_replan},
        },
        render::render_hold::{self, HoldReason},
        show_toast,
        tutorial_events::raise,
    },
    settings::SettingsPersister,
};
use pleochroma_cut_core::explore::{ExploreResult, Path, ScoredOn, run_cache_key_on};
use pleochroma_editor::{
    explore_view::{
        RockedPose, measured_rate, plan_apply, plan_apply_step, rocked_pose,
        text::{SHORT_RESULT_LIMIT, family_title, path_title},
    },
    guide::solving_events::{PATHS_APPLIED, PATHS_FINISHED, PATHS_PREVIEWED},
    trials::{RunFigures, TrialPattern},
};
use slint::ComponentHandle;
use std::{collections::BTreeSet, sync::Arc};

/// The "Optimize" tab of the inspector.
const OPTIMIZE_TAB: i32 = 2;

/// Said when a path is applied to a design that changed since the run.
const STALE_TEXT: &str = "The design changed since this run. Explore Paths again to apply a path.";

/// Said when a card or a step of "Apply up to Here" is no longer in the shown result.
const GONE_TEXT: &str = "That path or step is no longer in the result.";

/// Said when the editor state is borrowed by something else.
const BUSY_TEXT: &str = "The editor is busy. Try again in a moment.";

// ---------------------------------------------------------------------------------------------
// The mode
// ---------------------------------------------------------------------------------------------

/// The Paths view was picked (the segment or the Simple button): the Optimize tab's other view
/// goes away, and the last result of an unchanged design shows at once.
pub(super) fn mode_changed(ui: &MainWindow) {
    crate::gui::commands::show_optimize_search_view(ui);
    // The narrow stack shows the cards first: the changes fold is closed.
    each_model(ui, |model| {
        if model.get_cover_layout() {
            model.set_changes_open(false);
        }
    });
    restore_from_cache(ui);
    view::push_all(ui);
}

/// Opens the Paths view from outside (a Check, the Optimize offer).
pub(super) fn open_paths(ui: &MainWindow) {
    crate::gui::commands::show_inspector_tab(ui, OPTIMIZE_TAB);
    each_model(ui, |model| model.set_active(true));
    mode_changed(ui);
}

/// Shows the stored run of the open design and form, when one is kept and nothing shows.
fn restore_from_cache(ui: &MainWindow) {
    if with_panel(|panel| !panel.levels.is_empty() || panel.busy()) {
        return;
    }
    let Some(deps) = deps() else {
        return;
    };
    let Some(form) = form_or_toast(ui) else {
        return;
    };
    let Some((design, generation)) = deps.open_design() else {
        return;
    };
    let custom = deps.custom_materials();
    let mut selection = design.material.clone();
    let _ = pleochroma_editor::optimize_view::default_optimize_material_ri(
        &design,
        &mut selection,
        &custom,
    );
    let gem = resolved_gem_material(&selection, &EditorMaterialLookup::new(&custom));
    // The render server's key first, then this computer's: a run that fell back to this computer
    // was stored under the place that really scored it.
    let mut places = Vec::new();
    if let Some(remote) = remote_scorer() {
        places.push(ScoredOn::Worker(remote.server_name().to_owned()));
    }
    places.push(ScoredOn::ThisComputer);
    let (config, options) = (form.config(), form.options());
    let found = places.iter().find_map(|place| {
        let key = run_cache_key_on(&design, &gem, &config, &options, place);
        with_panel(|panel| panel.cache.get(key))
    });
    let Some(run) = found else {
        return;
    };
    with_panel(|panel| {
        panel.levels = vec![Level::new(run, "")];
        panel.generation = generation;
        panel.detail = DetailCache::default();
    });
    start_pictures(ui);
}

/// The render server as the final scorer, when one is set.
fn remote_scorer() -> Option<Arc<RemoteScorer>> {
    let persister = SettingsPersister::installed_for_this_thread()?;
    let settings = persister.snapshot().settings;
    RemoteScorer::from_endpoint(settings.remote.as_ref()).map(Arc::new)
}

// ---------------------------------------------------------------------------------------------
// The run
// ---------------------------------------------------------------------------------------------

/// "Explore Paths" and "Explore Further": starts a run from the open design, or from the path
/// `further` names.
pub(super) fn start_run(ui: &MainWindow, further: Option<(Arc<StoredRun>, usize)>) {
    let Some(deps) = deps() else {
        return;
    };
    if with_panel(|panel| panel.busy()) {
        return;
    }
    if let Some(reason) = other_action_running(ui) {
        show_toast(ui, &reason, "info");
        return;
    }
    let Some(form) = form_or_toast(ui) else {
        return;
    };
    let Some((open, generation)) = deps.open_design() else {
        show_toast(ui, BUSY_TEXT, "info");
        return;
    };
    let custom = deps.custom_materials();
    let mut selection = open.material.clone();
    let _ = pleochroma_editor::optimize_view::default_optimize_material_ri(
        &open,
        &mut selection,
        &custom,
    );
    let gem = resolved_gem_material(&selection, &EditorMaterialLookup::new(&custom));
    let remote = remote_scorer();
    let first_level = further.is_none();
    let chain_material = further.as_ref().map(|(run, _)| (*run.material).clone());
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
    let pending = PendingRun {
        design: Arc::new(design.clone()),
        gem: Arc::new(gem),
        config: form.config(),
        options: form.options(),
        size_label: form.size.label(),
        generation,
        from_title,
        first_level,
    };
    let request = RunRequest {
        design,
        selection,
        custom,
        material: chain_material,
        config: pending.config,
        options: pending.options.clone(),
        remote: remote.clone(),
        further: further_request,
    };
    begin(ui, &deps, pending, request, remote.is_some());
}

/// Marks the panel busy, starts the worker and registers the activity.
fn begin(
    ui: &MainWindow,
    deps: &super::Deps,
    pending: PendingRun,
    request: RunRequest,
    on_server: bool,
) {
    if pending.first_level {
        end_preview(ui);
        pictures::clear();
        with_panel(super::state::PanelState::drop_result);
    }
    let epoch = with_panel(|panel| {
        panel.epoch += 1;
        panel.progress = RunProgress::default();
        panel.fell_back = false;
        panel.scoring_on_server = on_server;
        panel.cancelling = false;
        panel.status.clear();
        panel.run_base = None;
        panel.run_light = Some(PictureLight::capture(&deps.render_ctx));
        panel.pending = Some(pending);
        panel.epoch
    });
    render_hold::begin(ui, &deps.render_ctx, HoldReason::Optimize);
    let cancel = run::spawn(ui.as_weak(), request, epoch, on_tick, on_done);
    let activity = super::super::auto_solve::activity().map(|registry| {
        let flag = Arc::clone(&cancel);
        registry.start(
            "explore",
            "Design Paths",
            Some(Box::new(move || {
                flag.store(true, std::sync::atomic::Ordering::Relaxed);
            })),
        )
    });
    with_panel(|panel| {
        panel.cancel = Some(cancel);
        panel.activity = activity;
    });
    // A run start opens the gallery in every layout: its header carries the run line.
    // A run replaces the cards, so an open detail page closes with them.
    each_model(ui, |model| {
        model.set_gallery_open(true);
        model.set_detail_open(false);
    });
    view::push_all(ui);
}

/// The ticker's report, on the UI thread.
fn on_tick(ui: &MainWindow, epoch: u64, tick: Tick) {
    let fraction = with_panel(|panel| {
        if panel.epoch != epoch {
            return None;
        }
        panel.progress = tick.progress;
        if tick.gave_up || tick.progress.restarted {
            panel.fell_back = true;
        }
        if let Some(base) = tick.base {
            panel.run_base = Some(base);
        }
        (tick.progress.total > 0).then(|| {
            let fraction = tick.progress.done as f32 / tick.progress.total as f32;
            (fraction.clamp(0.0, 1.0), panel.activity)
        })
    });
    if let Some((fraction, Some(id))) = fraction
        && let Some(registry) = super::super::auto_solve::activity()
    {
        registry.progress(id, fraction);
    }
    view::push_all(ui);
}

/// Lets the activity and the render hold go.
fn end_run_services(ui: &MainWindow) {
    if let Some(deps) = deps() {
        render_hold::end(ui, &deps.render_ctx, HoldReason::Optimize);
    }
    let activity = with_panel(|panel| panel.activity.take());
    if let (Some(id), Some(registry)) = (activity, super::super::auto_solve::activity()) {
        registry.finish(id);
    }
}

/// The worker's end, on the UI thread.
fn on_done(ui: &MainWindow, epoch: u64, outcome: Outcome) {
    let pending = with_panel(|panel| {
        if panel.epoch != epoch {
            return None;
        }
        panel.cancel = None;
        panel.cancelling = false;
        panel.fell_back = panel.fell_back || outcome.gave_up || panel.progress.restarted;
        panel.pending.take()
    });
    let Some(pending) = pending else {
        return;
    };
    end_run_services(ui);
    let Outcome {
        result,
        material,
        elapsed,
        ..
    } = outcome;
    let Some(result) = result else {
        with_panel(|panel| {
            "That path is no longer in the result.".clone_into(&mut panel.status);
            panel.status_tone = 2;
            panel.progress = RunProgress::default();
        });
        view::push_all(ui);
        return;
    };
    store_result(ui, &pending, result, material, elapsed.as_secs_f64());
}

/// Files a finished run, shows its cards and starts their pictures.
fn store_result(
    ui: &MainWindow,
    pending: &PendingRun,
    result: ExploreResult,
    material: pleochroma::optics::materials::GemMaterial,
    elapsed_seconds: f64,
) {
    let key = run_cache_key_on(
        &pending.design,
        &pending.gem,
        &pending.config,
        &pending.options,
        &result.scored_on,
    );
    let light = with_panel(|panel| panel.run_light.take());
    let short = result.paths.len() < SHORT_RESULT_LIMIT;
    let stopped = result.stopped_early;
    let units = pending
        .config
        .budget
        .total_units_for(pending.config.tilt_rating_range_deg);
    let run = Arc::new(StoredRun {
        key,
        result: Arc::new(result),
        design: Arc::clone(&pending.design),
        material: Arc::new(material),
        size_label: pending.size_label,
        light: std::sync::Mutex::new(light),
    });
    let base = with_panel(|panel| {
        panel.cache.insert(Arc::clone(&run));
        if pending.first_level {
            panel.levels = vec![Level::new(Arc::clone(&run), "")];
        } else {
            panel
                .levels
                .push(Level::new(Arc::clone(&run), &pending.from_title));
        }
        panel.generation = pending.generation;
        panel.previewed = None;
        panel.detail = DetailCache::default();
        panel.progress = RunProgress::default();
        if !stopped {
            panel.rate = measured_rate(units, elapsed_seconds).or(panel.rate);
        }
        panel.run_base.take()
    });
    let fresh = deps().is_none_or(|deps| {
        deps.generation()
            .is_none_or(|now| now == pending.generation)
    });
    if pending.first_level
        && fresh
        && let Some(base) = base
    {
        sense_run::store(ui, pending.generation, &base);
    }
    if short {
        each_model(ui, |model| model.set_tried_open(true));
    }
    start_pictures(ui);
    view::push_all(ui);
    raise(ui, PATHS_FINISHED);
}

/// "Cancel".
pub(super) fn stop(ui: &MainWindow) {
    with_panel(|panel| {
        if let Some(cancel) = &panel.cancel {
            cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            panel.cancelling = true;
        }
    });
    view::push_all(ui);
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
    mark_light_difference(&deps);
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
    pictures::start(ui, &run.material, &light, &run.design, jobs);
}

/// Sets whether the viewport's light differs from the shown result's; `true` when it changed.
pub(super) fn mark_light_difference(deps: &super::Deps) -> bool {
    let shown = with_panel(|panel| panel.level().map(|level| Arc::clone(&level.run)));
    let differs = shown.is_some_and(|run| {
        run.picture_light()
            .is_some_and(|made| !made.same_as(&PictureLight::capture(&deps.render_ctx)))
    });
    with_panel(|panel| std::mem::replace(&mut panel.can_refresh_pictures, differs) != differs)
}

// ---------------------------------------------------------------------------------------------
// The cards
// ---------------------------------------------------------------------------------------------

/// Puts the real design back in the viewport.
fn restore_viewport(ui: &MainWindow) {
    let Some(deps) = deps() else {
        return;
    };
    if let Ok(state) = deps.state.try_borrow() {
        submit_preview_replan(
            ui,
            &deps.render_ctx,
            &deps.preview_state,
            &deps.solid_last_solved,
            &state,
            BTreeSet::new(),
            false,
        );
    }
}

/// Ends a preview that is on the stone.
pub(super) fn end_preview(ui: &MainWindow) {
    let was = with_panel(|panel| panel.previewed.take().is_some());
    if was {
        restore_viewport(ui);
    }
}

/// A card was selected.
pub(super) fn select(ui: &MainWindow, card: i32) {
    with_panel(|panel| {
        if let Some(level) = panel.level_mut() {
            level.selected = card;
        }
    });
    if ui.global::<PathsModel>().get_detail_open() {
        detail::fill(ui);
    }
    view::push_all(ui);
}

/// "Preview" of a card, a toggle.
pub(super) fn preview(ui: &MainWindow, card: i32) {
    let Some(selected) = detail::path_for_card(card) else {
        return;
    };
    let path = &selected.run.result.paths[selected.path_index];
    if with_panel(|panel| panel.previewed) == Some(path.id) {
        end_preview(ui);
        view::push_all(ui);
        return;
    }
    let Some(deps) = deps() else {
        return;
    };
    if !submit_design_ghost_preview(ui, &deps.render_ctx, &deps.preview_state, &path.design) {
        show_toast(ui, "The preview could not be started.", "error");
        return;
    }
    with_panel(|panel| panel.previewed = Some(path.id));
    view::push_all(ui);
    raise(ui, PATHS_PREVIEWED);
}

/// "Compare…": the base and the path in the Compare window.
pub(super) fn compare(ui: &MainWindow, card: i32) {
    let Some(selected) = detail::path_for_card(card) else {
        return;
    };
    let path = &selected.run.result.paths[selected.path_index];
    open_variants_compare(
        ui,
        VariantSide {
            design: (*selected.run.design).clone(),
            label: "Your design".to_owned(),
        },
        VariantSide {
            design: path.design.clone(),
            label: detail::title_of(&selected),
        },
    );
}

/// "Apply": one undo step, with the design before and the path kept as trials.
pub(super) fn apply(ui: &MainWindow, card: i32) {
    let Some(selected) = detail::path_for_card(card) else {
        return;
    };
    apply_selected(ui, &selected, None);
}

/// "Apply up to Here": the design after step `step` (from 1) as one undo step.
///
/// Built like [`apply`]. A card with no result behind it ends at once, as with the card's other
/// buttons; a step that is not in its path only says so.
pub(super) fn apply_step(ui: &MainWindow, card: i32, step: i32) {
    let Some(selected) = detail::path_for_card(card) else {
        return;
    };
    let steps = selected.run.result.paths[selected.path_index].steps.len();
    match usize::try_from(step) {
        Ok(number) if (1..=steps).contains(&number) => {
            apply_selected(ui, &selected, Some(number));
        }
        _ => show_toast(ui, GONE_TEXT, "warning"),
    }
}

/// The title of the path of `path` up to step `step` (from 1), as its card would read.
#[must_use]
fn title_up_to(path: &Path, step: usize) -> String {
    let later = path.steps.len().saturating_sub(step);
    let kept = path.chain.len().saturating_sub(later);
    let family = path
        .steps
        .get(step.saturating_sub(1))
        .map_or(path.family, |kept_step| kept_step.family);
    path_title(&path.chain[..kept], family)
}

/// Applies the path of `selected`, or its design after step `step` (from 1, in range).
fn apply_selected(ui: &MainWindow, selected: &Selected, step: Option<usize>) {
    let Some(deps) = deps() else {
        return;
    };
    let path = &selected.run.result.paths[selected.path_index];
    let Ok(mut state) = deps.state.try_borrow_mut() else {
        show_toast(ui, BUSY_TEXT, "info");
        return;
    };
    if state.current_generation() != with_panel(|panel| panel.generation) {
        show_toast(ui, STALE_TEXT, "warning");
        return;
    }
    let planned = match step {
        Some(number) => plan_apply_step(&state.design, path, number),
        None => plan_apply(&state.design, path),
    };
    let plan = match planned {
        Ok(plan) => plan,
        Err(error) => {
            show_toast(ui, &error.message(), "warning");
            return;
        }
    };
    let held = trials::hold(&state, plan.before_origin, None);
    let applied = state
        .session
        .try_apply_mapped(plan.edit.clone(), Some(&plan.label));
    let (change, renumbering) = match applied {
        Ok(applied) => applied,
        Err(error) => {
            show_toast(
                ui,
                &format!("The design cannot take this path. {error}"),
                "error",
            );
            return;
        }
    };
    let base = selected.run.result.base.figures.clone();
    let before = trials::record_held(ui, &state, held);
    let after = trials::record_trial(ui, &state, plan.applied_origin, None);
    set_trial_figures(before, &base, &base);
    let applied_figures = step.map_or(Some(&path.figures), |number| {
        path.steps
            .get(number.saturating_sub(1))
            .and_then(|kept| kept.figures.as_ref())
    });
    if let Some(figures) = applied_figures {
        set_trial_figures(after, figures, &base);
    }
    with_panel(|panel| panel.previewed = None);
    refresh_after_renumbering_move(
        ui,
        &deps.render_ctx,
        &deps.preview_state,
        &deps.solid_last_solved,
        &state,
        &HistoryMove::new(change, renumbering),
    );
    drop(state);
    view::push_all(ui);
    let title = step.map_or_else(
        || detail::title_of(selected),
        |number| title_up_to(path, number),
    );
    show_toast(ui, &format!("Applied \"{title}\"."), "success");
    raise(ui, PATHS_APPLIED);
}

/// Hands a trial the figures of the run it came from.
fn set_trial_figures(
    number: Option<u32>,
    path: &pleochroma_cut_core::explore::PathFigures,
    base: &pleochroma_cut_core::explore::PathFigures,
) {
    if let Some(number) = number {
        trials::set_pattern(
            number,
            TrialPattern::Run(Box::new(RunFigures {
                path: path.clone(),
                base: base.clone(),
            })),
        );
    }
}

/// "Keep as Trial": the path's design as a trial of the open document.
pub(super) fn keep_as_trial(ui: &MainWindow, card: i32) {
    let Some(selected) = detail::path_for_card(card) else {
        return;
    };
    let Some(deps) = deps() else {
        return;
    };
    let path = &selected.run.result.paths[selected.path_index];
    let Ok(state) = deps.state.try_borrow() else {
        show_toast(ui, BUSY_TEXT, "info");
        return;
    };
    let number = trials::record_design(
        ui,
        &state,
        path.design.clone(),
        None,
        TrialOrigin::PathCandidate,
        Some(detail::title_of(&selected)),
    );
    set_trial_figures(number, &path.figures, &path.base_figures);
    drop(state);
    show_toast(ui, "Kept as a trial.", "success");
}

/// "Save as Variant…": the path's design as a variant of the open design.
pub(super) fn save_as_variant(ui: &MainWindow, card: i32) {
    let Some(selected) = detail::path_for_card(card) else {
        return;
    };
    let Some(deps) = deps() else {
        return;
    };
    let path = &selected.run.result.paths[selected.path_index];
    let Ok(state) = deps.state.try_borrow() else {
        show_toast(ui, BUSY_TEXT, "info");
        return;
    };
    let epoch = state
        .design_epoch
        .load(std::sync::atomic::Ordering::Relaxed);
    drop(state);
    let title = path_title(&path.chain, path.family);
    save_design(ui, path.design.clone(), &title, "", epoch);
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
    if with_panel(|panel| panel.previewed) == Some(id) {
        end_preview(ui);
    }
    with_panel(|panel| {
        if let Some(level) = panel.level_mut() {
            level.dismissed.insert(id.0);
            let left = selected.count.saturating_sub(1);
            if level.selected >= 0 {
                level.selected = move_selection(level.selected, left, 0);
            }
        }
    });
    view::push_all(ui);
}

/// "Show dismissed (n)".
pub(super) fn show_dismissed(ui: &MainWindow) {
    with_panel(|panel| {
        if let Some(level) = panel.level_mut() {
            level.dismissed.clear();
        }
    });
    view::push_all(ui);
}

/// The breadcrumb's "Start".
pub(super) fn breadcrumb_start(ui: &MainWindow) {
    end_preview(ui);
    with_panel(|panel| {
        panel.levels.truncate(1);
        panel.detail = DetailCache::default();
    });
    start_pictures(ui);
    view::push_all(ui);
}

/// "Explore Again Without Meet Points": the option off, then a new run.
pub(super) fn explore_again_without_meet_points(ui: &MainWindow) {
    each_model(ui, |model| model.set_keep_meet_points(false));
    start_run(ui, None);
}

// ---------------------------------------------------------------------------------------------
// The detail page and the live layers
// ---------------------------------------------------------------------------------------------

/// "More": the page of a card.
pub(super) fn open_detail(ui: &MainWindow, card: i32) {
    with_panel(|panel| {
        if let Some(level) = panel.level_mut() {
            level.selected = card;
        }
    });
    detail::fill(ui);
    view::push_all(ui);
}

/// "‹" and "›" on the page: `step` is -1 or 1.
pub(super) fn step_detail(ui: &MainWindow, step: i32) {
    let Some(now) = detail::selected() else {
        return;
    };
    let next = move_selection(i32::try_from(now.card).unwrap_or(-1), now.count, step);
    with_panel(|panel| {
        if let Some(level) = panel.level_mut() {
            level.selected = next;
        }
    });
    detail::fill(ui);
    view::push_all(ui);
}

/// "Show in Live Render": the 3D tab, Ray-Traced, Optical Diagnostics on, and the layer.
///
/// The layers need their own look (`OpticalModel.look_at_design`): without a finished look the
/// layer waits and the poll switches it on when the look has landed ([`super::poll`]).
pub(super) fn show_in_live_render(ui: &MainWindow, layer: i32) {
    crate::gui::commands::set_solid_view_mode(ui, RAY_TRACED_MODE);
    let optical = ui.global::<OpticalModel>();
    optical.set_enabled(true);
    if optical.get_pattern_sensed() {
        switch_layer(ui, layer);
    } else {
        with_panel(|panel| panel.pending_layer = Some(layer));
        optical.invoke_look_at_design();
    }
}

/// `SolidPreviewModel.view_mode` of the Ray-Traced view.
const RAY_TRACED_MODE: i32 = 4;

/// Switches on the layer a weakness row names: 1 Viewer's Reflection, 2 Static When Rocked.
pub(super) fn switch_layer(ui: &MainWindow, layer: i32) {
    let optical = ui.global::<OpticalModel>();
    match layer {
        1 => optical.set_viewer_reflection(true),
        2 => optical.set_static_when_rocked(true),
        _ => {}
    }
}
