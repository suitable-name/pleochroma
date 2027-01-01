//! What the Paths view's controls do: "Look at This Design", "Explore Paths", "Explore Again" and
//! "Explore Further", Cancel, the breadcrumb and the form's derived lines.
//!
//! Both requests run in the analysis Worker as `SolveRequest::ExploreSense` and
//! `SolveRequest::ExplorePaths` under `JobKey::Paths` (`pleochroma_web_core::jobs`), so the Angle
//! Sweep and the Tilt Performance sweep hold the Worker against them and the metrics HUD waits its
//! turn. The lane's refusal is shown as the status and starts nothing. A look stores its sensing
//! result if it describes the open design. A current run keeps its `StoredRun` in the run cache,
//! adds a level and pushes the cards.
//!
//! The run's progress (the stage line and the bar's fill) comes from the Worker's progress reports;
//! the elapsed time of a timed run gives the page's measured rate for the estimate line. Cancel
//! revokes the job's cancel URL (`WorkerPool::cancel_job`): a stopped run answers with the paths it
//! finished, marked stopped early.
//!
//! A preview on the stone ends when a run starts, when "Start" in the breadcrumb returns to the
//! first level, and when a cached run replaces the shown one; the candidate is taken off the
//! Solid view with `views::end_candidate`.

use super::{
    push,
    state::{StoredRun, end_preview, read_form, sensing_event, with_rt},
};
use crate::{
    PathsModel,
    app::{
        Ctx, coalesce_now,
        diagnostics::console_warn,
        push::{MessageKind, show_message},
    },
    workers,
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{
    Design,
    explore::{
        EXPLORE_MODEL_VERSION, ExploreConfig, ExploreOptions, ExploreResult, PathId, run_cache_key,
    },
};
use pleochroma_editor::{
    explore_view::{
        Level, Origin, RunProgress, ancestry_key, form_from_values, measured_rate,
        observations::{
            announces_finished, base_observation_notice, has_measured_base, is_complete_run,
        },
        text::{RUN_FAILED_TEXT, RUN_KEPT_TEXT, STALE_TEXT, family_title},
        visible_indices,
    },
    guide::solving_events::{PATHS_FINISHED, PATHS_SENSED},
    material_lookup::{design_stone_material, selection_specific_gravity},
};
use pleochroma_web_core::{
    document_material::specific_gravities,
    host::{Job, SolveProgress, WorkerPool},
    jobs::{JobKey, refusal},
    paths_gate::NO_DESIGN_TEXT,
    scene::SceneSpec,
    solve::{
        ExploreParams, ExploredData, FurtherFrom, SenseParams, SolveRequest, SolveResponse,
        design_to_toml,
    },
    solve_error::SolveError,
};
use slint::{ComponentHandle, SharedString};
use std::{cell::RefCell, rc::Rc, time::Duration};

/// What an Explore Further run starts from: the path's design, the earlier result and the path.
pub(super) struct FurtherStart {
    design: Design,
    result: Rc<ExploreResult>,
    path: PathId,
    from_title: String,
}

/// The inputs of a finished run's answer: what its `StoredRun` and level are made from.
struct PendingRun {
    key: u64,
    design: Rc<Design>,
    size_label: &'static str,
    origin: Origin,
    from_title: String,
    first_level: bool,
    light: Option<SceneSpec>,
    units: u32,
    started: Duration,
}

/// What a run about to start carries, after the form and key are built.
struct Launch {
    design: Design,
    further: Option<FurtherStart>,
    materials: SessionMaterials,
    config: ExploreConfig,
    options: ExploreOptions,
    key: u64,
    size_label: &'static str,
    origin: Origin,
    from_title: String,
    first_level: bool,
    units: u32,
}

/// The custom materials of the session and the specific gravities they record, for the material
/// a run rates in and the carat weights of its stones.
pub(super) struct SessionMaterials {
    custom: Vec<GemMaterial>,
    specific_gravity: Vec<(String, f64)>,
}

impl SessionMaterials {
    /// The specific gravity a stone of `design` weighs at, for its carat estimate.
    fn gravity_of(&self, design: &Design) -> Option<f64> {
        selection_specific_gravity(&design.material, &self.specific_gravity)
    }
}

/// The open design, its origin, the variant-saving epoch and the session's custom materials.
pub(super) fn open_design(ctx: &Ctx) -> Option<(Design, Origin, u64, SessionMaterials)> {
    let app = ctx.state.try_borrow().ok()?;
    let state = app.design.as_ref()?;
    Some((
        state.session.design.clone(),
        Origin::of(&state.session),
        app.design_epoch,
        SessionMaterials {
            custom: app.custom_materials.clone(),
            specific_gravity: specific_gravities(state.embedded(), &app.custom_records),
        },
    ))
}

/// Refuses a request on an empty design: the open design's hint as the status and a note.
fn refuse_no_design(ctx: &Ctx) {
    with_rt(|rt| {
        rt.status.replace_range(.., NO_DESIGN_TEXT);
        rt.status_tone = 2;
    });
    show_message(ctx, MessageKind::Info, NO_DESIGN_TEXT);
    push::push_all(ctx);
}

/// Shows `status` as the problem status box, optionally also as an error toast, and pushes.
fn fail(ctx: &Ctx, status: &str, toast: bool) {
    with_rt(|rt| {
        rt.status.replace_range(.., status);
        rt.status_tone = 2;
    });
    if toast {
        show_message(ctx, MessageKind::Error, status);
    }
    push::push_all(ctx);
}

/// The progress hook of a running request: the stage line and the bar's fill, while `epoch` is
/// still the current one.
fn progress_hook(ctx: &Ctx, epoch: u64) -> Rc<dyn Fn(SolveProgress)> {
    let weak = ctx.ui.clone();
    Rc::new(move |progress: SolveProgress| {
        let fraction = progress.fraction.map(|value| value.clamp(0.0, 1.0));
        let current = with_rt(|rt| {
            if rt.epoch != epoch {
                return false;
            }
            rt.stage_text.clone_from(&progress.message);
            if let Some(fraction) = fraction {
                rt.fraction = fraction;
            }
            true
        });
        if current && let Some(ui) = weak.upgrade() {
            let model = ui.global::<PathsModel>();
            if !progress.message.is_empty() {
                model.set_stage_text(progress.message.as_str().into());
            }
            if let Some(fraction) = fraction {
                model.set_progress(fraction);
            }
        }
    })
}

/// "Look at This Design": senses the open design in the analysis Worker.
pub(super) fn look_at_design(ctx: &Ctx) {
    if with_rt(|rt| rt.busy()) {
        return;
    }
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let form = match form_from_values(&read_form(&ui.global::<PathsModel>())) {
        Ok(form) => form,
        Err(message) => {
            show_message(ctx, MessageKind::Error, &message);
            return;
        }
    };
    let Some((design, origin, _, materials)) = open_design(ctx) else {
        refuse_no_design(ctx);
        return;
    };
    if design.tiers.is_empty() {
        refuse_no_design(ctx);
        return;
    }
    let design_toml = match design_to_toml(&design) {
        Ok(toml) => toml,
        Err(message) => {
            fail(ctx, &message, true);
            return;
        }
    };
    let pool = match workers::pool() {
        Ok(pool) => pool,
        Err(message) => {
            fail(ctx, &message, true);
            return;
        }
    };
    let epoch = with_rt(|rt| {
        let epoch = rt.begin_request();
        rt.progress.apply(sensing_event());
        rt.looking = true;
        epoch
    });
    let on_progress = progress_hook(ctx, epoch);
    let request = SolveRequest::ExploreSense {
        params: SenseParams {
            tilt_rating_deg: form.tilt_rating.degrees(),
            specific_gravity: materials.gravity_of(&design),
        },
        custom_materials: materials.custom,
    };
    let job = Job {
        key: JobKey::Paths,
        design_toml,
        request,
        progress: Some(on_progress),
    };
    let future = match pool.submit_job(job) {
        Ok(future) => future,
        Err(holder) => {
            with_rt(|rt| {
                rt.looking = false;
                rt.progress = RunProgress::default();
            });
            fail(ctx, &refusal(holder), false);
            return;
        }
    };
    push::push_all(ctx);
    let ctx = ctx.clone();
    crate::platform::spawn_local(async move {
        let result = future.await;
        finish_look(&ctx, epoch, &origin, result);
    });
}

pub(super) fn current_origin(ctx: &Ctx) -> Option<Origin> {
    let app = ctx.state.try_borrow().ok()?;
    Some(Origin::of(&app.design.as_ref()?.session))
}

/// Files the look's answer if it describes the open design.
fn finish_look(
    ctx: &Ctx,
    epoch: u64,
    origin: &Origin,
    result: Result<SolveResponse, SolveError>,
) {
    let (current, was_cancelling) = with_rt(|rt| {
        let was_cancelling = rt.cancelling;
        (rt.finish_request(epoch), was_cancelling)
    });
    if !current {
        return;
    }
    let fresh = current_origin(ctx).is_some_and(|open| open.is_current(origin));
    match result {
        Ok(SolveResponse::ExploreSensed(data)) if fresh => {
            with_rt(|rt| {
                rt.sense = Some((origin.generation, data.sense));
            });
            push::push_all(ctx);
            crate::editor::guide::raise(ctx, PATHS_SENSED);
        }
        Ok(SolveResponse::AnalysisFailed { message, .. }) if fresh && !was_cancelling => {
            with_rt(|rt| {
                rt.status = message;
                rt.status_tone = 2;
            });
            push::push_all(ctx);
        }
        Ok(
            SolveResponse::ExploreSensed(_)
            | SolveResponse::AnalysisFailed { .. }
            | SolveResponse::Cancelled,
        )
        | Err(SolveError::Cancelled | SolveError::Superseded) => {
            push::push_all(ctx);
        }
        Ok(_) => {
            fail(
                ctx,
                "The analysis worker answered a different request.",
                false,
            );
        }
        Err(error) => {
            console_warn(&format!("look at this design failed: {error}"));
            fail(ctx, &format!("Look at This Design failed: {error}"), false);
        }
    }
}

/// "Explore Paths": a new run with the form's options.
pub(super) fn explore(ctx: &Ctx) {
    start_run(ctx, None);
}

/// "Explore Again": the run again with the same form.
pub(super) fn explore_again(ctx: &Ctx) {
    start_run(ctx, None);
}

/// "Explore Further": a run from the path of the card at `card` in the shown list.
pub(super) fn explore_further(ctx: &Ctx, card: i32) {
    let found = with_rt(|rt| {
        let level = rt.levels.last()?;
        let visible = visible_indices(&level.run.result, &level.dismissed);
        let position = usize::try_from(card).ok()?;
        let index = visible.get(position).copied()?;
        let path = level.run.result.paths.get(index)?;
        Some(FurtherStart {
            design: path.design.clone(),
            result: Rc::clone(&level.run.result),
            path: path.id,
            from_title: family_title(path.family).to_owned(),
        })
    });
    if let Some(further) = found {
        start_run(ctx, Some(further));
    }
}

/// Starts an Explore Paths run from the open design, or from the path of `further`.
fn start_run(ctx: &Ctx, further: Option<FurtherStart>) {
    if with_rt(|rt| rt.busy()) {
        return;
    }
    // A preview on the stone ends before any run starts, so the viewport shows the design again.
    if with_rt(end_preview) {
        crate::views::end_candidate(ctx);
    }
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let form = match form_from_values(&read_form(&ui.global::<PathsModel>())) {
        Ok(form) => form,
        Err(message) => {
            show_message(ctx, MessageKind::Error, &message);
            return;
        }
    };
    let Some((open, origin, _, materials)) = open_design(ctx) else {
        refuse_no_design(ctx);
        return;
    };
    if open.tiers.is_empty() {
        refuse_no_design(ctx);
        return;
    }
    let (design, further, from_title, first_level) = match further {
        Some(further) => {
            let allowed = with_rt(|rt| {
                rt.levels
                    .last()
                    .is_some_and(|level| level.origin.is_current(&origin))
            });
            if !allowed {
                show_message(ctx, MessageKind::Warning, STALE_TEXT);
                return;
            }
            let from_title = further.from_title.clone();
            (further.design.clone(), Some(further), from_title, false)
        }
        None => (open.clone(), None, String::new(), true),
    };
    if design.tiers.is_empty() {
        refuse_no_design(ctx);
        return;
    }
    let gem = match design_stone_material(&open, &materials.custom) {
        Ok(stone) => stone.rendered(0.0),
        Err(problem) => {
            show_message(ctx, MessageKind::Warning, &problem.sentence());
            return;
        }
    };
    let config = form.config();
    let options = form.options();
    let gravity = materials.gravity_of(&design);
    // An extension is another result than a fresh run of the same design.
    let from = further
        .as_ref()
        .and_then(|start| start.result.paths.iter().find(|path| path.id == start.path));
    let key = ancestry_key(
        run_cache_key(&design, &gem, gravity, &config, &options),
        from,
    );
    if let Some(run) = with_rt(|rt| rt.cache.get(key)) {
        show_cached(ctx, &run, &from_title, first_level, origin);
        return;
    }
    let units = config.budget.total_units_for(config.tilt_rating_range_deg);
    launch_run(
        ctx,
        Launch {
            design,
            further,
            materials,
            config,
            options,
            key,
            size_label: form.size.label(),
            origin,
            from_title,
            first_level,
            units,
        },
    );
}

/// Shows a cached run for the form at once.
fn show_cached(
    ctx: &Ctx,
    run: &Rc<StoredRun>,
    from_title: &str,
    first_level: bool,
    origin: Origin,
) {
    crate::render::stills::cancel_all(ctx);
    let ended = with_rt(|rt| {
        let ended = end_preview(rt);
        rt.cancelling = false;
        rt.looking = false;
        rt.running = false;
        rt.status.clear();
        rt.status_tone = 0;
        rt.progress = RunProgress::default();
        rt.stage_text.clear();
        rt.fraction = 0.0;
        if first_level {
            rt.levels = vec![Level::new(Rc::clone(run), "", origin)];
        } else {
            rt.levels
                .push(Level::new(Rc::clone(run), from_title, origin));
        }
        ended
    });
    if ended {
        crate::views::end_candidate(ctx);
    }
    push::push_all(ctx);
    super::traced::start_pictures(ctx);
    show_message(ctx, MessageKind::Info, RUN_KEPT_TEXT);
    if announces_finished(&run.result) {
        crate::editor::guide::raise(ctx, PATHS_FINISHED);
    }
}

/// Submits the run to the analysis Worker and awaits its answer.
fn launch_run(ctx: &Ctx, launch: Launch) {
    let pool = match workers::pool() {
        Ok(pool) => pool,
        Err(message) => {
            fail(ctx, &message, true);
            return;
        }
    };
    let design_toml = match design_to_toml(&launch.design) {
        Ok(toml) => toml,
        Err(message) => {
            fail(ctx, &message, true);
            return;
        }
    };
    let light = capture_light(ctx, &pool);
    crate::render::stills::cancel_all(ctx);
    let started = coalesce_now();
    let epoch = with_rt(|rt| {
        let epoch = rt.begin_request();
        rt.running = true;
        epoch
    });
    let on_progress = progress_hook(ctx, epoch);
    let params = ExploreParams {
        config: launch.config,
        options: launch.options,
        further: launch.further.as_ref().map(|further| {
            Box::new(FurtherFrom {
                result: (*further.result).clone(),
                path: further.path,
            })
        }),
        specific_gravity: launch.materials.gravity_of(&launch.design),
    };
    let request = SolveRequest::ExplorePaths {
        params,
        custom_materials: launch.materials.custom,
    };
    let job = Job {
        key: JobKey::Paths,
        design_toml,
        request,
        progress: Some(on_progress),
    };
    let future = match pool.submit_job(job) {
        Ok(future) => future,
        Err(holder) => {
            with_rt(|rt| {
                rt.running = false;
            });
            fail(ctx, &refusal(holder), false);
            return;
        }
    };
    push::push_all(ctx);
    let pending = PendingRun {
        key: launch.key,
        design: Rc::new(launch.design),
        size_label: launch.size_label,
        origin: launch.origin,
        from_title: launch.from_title,
        first_level: launch.first_level,
        light,
        units: launch.units,
        started,
    };
    let ctx = ctx.clone();
    crate::platform::spawn_local(async move {
        let result = future.await;
        finish_run(&ctx, epoch, pending, result);
    });
}

/// The live view's scene spec taken when the run starts: the lighting the cards' traced pictures
/// are made under (the still-picture builder replaces its planes, camera and frame).
fn capture_light(ctx: &Ctx, pool: &WorkerPool) -> Option<SceneSpec> {
    crate::render::live::live_geometry(ctx, pool)
        .ok()
        .map(|(spec, _tools)| spec)
}

/// The run's answer: a result of the current design is stored and shown, anything else is dropped.
fn finish_run(
    ctx: &Ctx,
    epoch: u64,
    pending: PendingRun,
    result: Result<SolveResponse, SolveError>,
) {
    let (current, was_cancelling) = with_rt(|rt| {
        let was_cancelling = rt.cancelling;
        (rt.finish_request(epoch), was_cancelling)
    });
    if !current {
        return;
    }
    match result {
        Ok(SolveResponse::ExploredPaths(data)) => finish_explored(ctx, pending, *data),
        Ok(SolveResponse::AnalysisFailed { .. } | SolveResponse::Cancelled) if was_cancelling => {
            push::push_all(ctx);
        }
        Ok(SolveResponse::AnalysisFailed { message, .. }) => fail(ctx, &message, true),
        Ok(SolveResponse::Cancelled) | Err(SolveError::Cancelled | SolveError::Superseded) => {
            fail(ctx, RUN_FAILED_TEXT, true);
        }
        Ok(_) => fail(
            ctx,
            "The analysis worker answered a different request.",
            true,
        ),
        Err(error) => {
            console_warn(&format!("design paths run failed: {error}"));
            fail(ctx, &format!("The run failed: {error}"), true);
        }
    }
}

/// Shows a finished run and keeps a fully evaluated one for reuse.
///
/// A result must describe the open design, use the current model and have a measured base.
fn finish_explored(ctx: &Ctx, pending: PendingRun, data: ExploredData) {
    let fresh = current_origin(ctx).is_some_and(|open| open.is_current(&pending.origin));
    if !fresh {
        fail(ctx, STALE_TEXT, false);
        return;
    }
    let ExploredData {
        result,
        base_masts,
        path_masts,
    } = data;
    if result.model_version != EXPLORE_MODEL_VERSION {
        fail(
            ctx,
            "The analysis worker used a different Design Paths model. Reload Pleochroma Web and \
             choose Explore Paths to run again.",
            true,
        );
        return;
    }
    if !has_measured_base(&result) {
        let message = base_observation_notice(result.observations.base);
        fail(ctx, &message, true);
        return;
    }
    let result = Rc::new(result);
    let elapsed = coalesce_now().saturating_sub(pending.started);
    let complete = is_complete_run(&result);
    if complete && let Some(rate) = measured_rate(pending.units, elapsed.as_secs_f64()) {
        with_rt(|rt| rt.rate = Some(rate));
    }
    let run = Rc::new(StoredRun {
        key: pending.key,
        id: with_rt(super::state::Runtime::next_run_id),
        result: Rc::clone(&result),
        design: pending.design,
        size_label: pending.size_label,
        light: RefCell::new(pending.light),
        base_masts,
        path_masts,
    });
    let origin = pending.origin;
    let ended = with_rt(|rt| {
        let ended = end_preview(rt);
        // A stopped or partial run is shown, and the same request is computed again.
        if complete {
            rt.cache.insert(Rc::clone(&run));
        }
        if pending.first_level {
            rt.levels = vec![Level::new(Rc::clone(&run), "", origin)];
        } else {
            rt.levels
                .push(Level::new(Rc::clone(&run), &pending.from_title, origin));
        }
        rt.status.clear();
        rt.status_tone = 0;
        ended
    });
    if ended {
        crate::views::end_candidate(ctx);
    }
    crate::render::stills::cancel_all(ctx);
    push::push_all(ctx);
    super::traced::start_pictures(ctx);
    if announces_finished(&run.result) {
        crate::editor::guide::raise(ctx, PATHS_FINISHED);
    }
}

/// "Cancel": asks the lane to stop the job; the button reads "Cancelling..." until it answers.
pub(super) fn stop(ctx: &Ctx) {
    let busy = with_rt(|rt| rt.busy() && !rt.cancelling);
    if !busy {
        return;
    }
    let Ok(pool) = workers::pool() else {
        return;
    };
    pool.cancel_job(JobKey::Paths);
    with_rt(|rt| rt.cancelling = true);
    push::push_all(ctx);
}

/// The breadcrumb's "Start": back to the first-level result.
pub(super) fn breadcrumb_start(ctx: &Ctx) {
    let ended = with_rt(|rt| {
        let ended = end_preview(rt);
        rt.levels.truncate(1);
        ended
    });
    if ended {
        crate::views::end_candidate(ctx);
    }
    crate::render::stills::cancel_all(ctx);
    push::push_all(ctx);
    super::traced::start_pictures(ctx);
}

/// A form control changed: the estimate and the summaries are redone.
pub(super) fn form_edited(ctx: &Ctx) {
    push::push_all(ctx);
}

/// A size tile was picked: the run card's three numbers go back to the size's own.
pub(super) fn size_picked(ctx: &Ctx, _size: i32) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<PathsModel>();
    model.set_seeds_text(SharedString::new());
    model.set_refine_text(SharedString::new());
    model.set_steps_text(SharedString::new());
    push::push_all(ctx);
}

/// "‹ Back to Optimize": the view already cleared `active`; the state stays as it is.
pub(super) fn back_to_optimize(ctx: &Ctx) {
    push::push_all(ctx);
}
