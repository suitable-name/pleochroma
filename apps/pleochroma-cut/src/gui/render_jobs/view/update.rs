//! Update Job from This View: the job takes the look the live view shows now.
//!
//! The button of the banner and the palette command call [`update_job_from_view`]. It works on the
//! job whose view is shown (`PlanesOwner::Job` with that id), captures the live view with the
//! job's own size and the bounces of the view, and writes the job back on the library's writer
//! through the guarded row update of the vault. The renderer is the view's when it traces, else the job's own. The token,
//! the design record and the output settings are kept.
//! A tilt video is captured the way a queued video is, except that nothing here opens a folder
//! picker or reads the export dialogs: the sweep, axes, fps and overlay stay, and the curves are
//! measured again off the UI thread when an overlay is on and the stone or its material changed.
//!
//! Availability, ownership, capture and guarded writes can be tested without a window.

use crate::gui::messages::MessageKind;
use super::{
    capture::{capture_update, path_default_samples},
    session::{self, HdrState, Loaded},
};
use crate::{
    GuideModel, MainWindow, RenderJobsModel, SolidPreviewModel,
    bridge::render_thread::{PlanesOwner, RenderContext},
    gui::{
        background::{Lost, Question},
        editor::native_io::ask_write_confirm,
        render_jobs::{
            controller::{is_running, job_changed, unix_now},
            convert,
            edit::{
                load::{forget_job_zones, job_of_row},
                save::{EditDeps, deps as edit_deps},
                video_curves::{same_curves, spawn_measure},
            },
            job_summary::job_summary,
            tray_notice::{TrayDrop, toast_kind, with_notice},
        },
        vault_desk,
        view_modes::EditViewMode,
    },
};
use pleochroma_render_jobs::{
    JobKind, RenderJobFile, codec,
    edit::{EditMode, EditRefusal, edit_rule},
    job::MetricCurvesData,
};
use pleochroma_vault::{
    db::sqlite::{Database, ExpectedRow, RenderJobState, UpdatedJob},
    model::render_job::RenderJobMeta,
};
use slint::ComponentHandle as _;
use std::{
    cell::Cell,
    sync::{Arc, Mutex, atomic::AtomicBool},
};

/// The reason line while the tilt curves of the job's stone are measured.
const MEASURING_REASON: &str = "Measuring the tilt curves of this job's stone...";

/// The refusal when the view on screen is not the view of the job.
const NOT_THIS_VIEW: &str =
    "The view on screen is not the view of this job. Load the job view again first.";

/// The refusal when no job view shows.
const NO_VIEW: &str = "No job view is showing.";

/// The refusal before the job list exists.
const NO_LIST: &str = "The job list is not available.";

/// Why Update is off, and what a write says, when the stored job is not the one of the view.
pub(super) const EDITED_SINCE: &str =
    "This job was edited after its view was loaded. Load the job view again to update it.";

/// The reason line while the job is written.
const SAVING_REASON: &str = "Saving the job...";

/// What an update is busy with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stage {
    /// The tilt curves of the new stone are measured.
    Measuring,
    /// The row is written.
    Saving,
}

/// The update that is under way: its view, its request and its stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Work {
    pub generation: u64,
    pub request: u64,
    pub stage: Stage,
}

crate::gui::window_local::window_local! {
    /// The update whose curves are measured or whose row is written (UI thread only).
    pub(super) static WORK: Option<Work>, holds: |_| false;

    /// The question for the content of a row that was rewritten (UI thread only).
    pub(super) static CONTENT: Question, holds: |_| false;
}

thread_local! {
    /// Each confirmation and worker answer belongs to one Update invocation.
    pub(super) static REQUEST: Cell<u64> = const { Cell::new(0) };
}

/// Registers `RenderJobsModel.update_job_from_view`.
pub(in crate::gui) fn setup(ui: &MainWindow) {
    let ui_weak = ui.as_weak();
    ui.global::<RenderJobsModel>()
        .on_update_job_from_view(move || {
            if let Some(ui) = ui_weak.upgrade() {
                update_job_from_view(&ui);
            }
        });
}

/// The facts that decide whether the update is on.
#[derive(Clone, Copy, Debug)]
pub(super) struct UpdateFacts {
    /// A job's view shows in this window.
    pub shown: bool,
    /// That job renders.
    pub running: bool,
    /// The stored job differs from the one of the view.
    pub row_changed: bool,
    /// What an update of this view is busy with.
    pub stage: Option<Stage>,
    /// Where the light of the view comes from.
    pub hdr: HdrState,
}

/// Whether the update is on, and the reason line while it is off.
///
/// The reasons have one order: running, a changed row, measuring or saving, a pending map.
#[must_use]
pub(super) const fn availability(facts: UpdateFacts) -> (bool, &'static str) {
    if !facts.shown {
        (false, "")
    } else if facts.running {
        (false, EditRefusal::RUNNING_SENTENCE)
    } else if facts.row_changed {
        (false, EDITED_SINCE)
    } else {
        match (facts.stage, facts.hdr) {
            (Some(Stage::Saving), _) => (false, SAVING_REASON),
            (Some(Stage::Measuring), _) => (false, MEASURING_REASON),
            (None, HdrState::Pending) => (false, HDR_PENDING),
            (None, _) => (true, ""),
        }
    }
}

/// The facts of the view in `ui`.
fn facts(ui: &MainWindow) -> UpdateFacts {
    let loaded = if session::owns_view(ui) {
        session::loaded()
    } else {
        None
    };
    let stage = WORK
        .with(|work| *work)
        .filter(|work| {
            loaded
                .as_ref()
                .is_some_and(|loaded| loaded.generation == work.generation)
        })
        .map(|work| work.stage);
    UpdateFacts {
        shown: loaded.is_some(),
        running: loaded.as_ref().is_some_and(|loaded| is_running(loaded.id)),
        row_changed: loaded.as_ref().is_some_and(|loaded| loaded.row_changed),
        stage,
        hdr: loaded.map_or(HdrState::Studio, |loaded| loaded.hdr),
    }
}

/// Fills `job_view_can_update` and `job_view_update_reason` from the session and the queue.
///
/// Called by `JobController::show`, by the session's Load, end and HDR steps, and by the two
/// stages of an update.
pub(in crate::gui) fn refresh_can_update(ui: &MainWindow) {
    let (can, reason) = availability(facts(ui));
    let model = ui.global::<RenderJobsModel>();
    if model.get_job_view_can_update() != can {
        model.set_job_view_can_update(can);
    }
    if model.get_job_view_update_reason().as_str() != reason {
        model.set_job_view_update_reason(reason.into());
    }
}

/// Refuses unless the live stone is the stone of job `id`.
///
/// # Errors
///
/// The sentence to show.
pub(super) const fn owner_check(owner: PlanesOwner, id: i64) -> Result<(), &'static str> {
    match owner {
        PlanesOwner::Job { job_id } if job_id == id => Ok(()),
        _ => Err(NOT_THIS_VIEW),
    }
}

/// Shows a refusal.
fn refuse(ui: &MainWindow, sentence: &str) {
    crate::gui::show_toast(ui, sentence, MessageKind::Warning);
}

const VIEW_CHANGED: &str =
    "The view changed while this update was being prepared. Try Update Job again.";
const HDR_PENDING: &str = "Checking the HDR map of this job...";

/// The question before an update replaces a map that is not in the view.
pub(super) const REPLACE_MAP_TEXT: &str = "The HDR map of this job is not in this view. Update Job uses the lighting in this view, including the studio rig if no HDR map is loaded.";

pub(super) const fn confirm_replacement(hdr: HdrState) -> bool {
    matches!(hdr, HdrState::Unresolved)
}

/// A confirmation or curve measurement must still refer to the same load, HDR and scene.
pub(super) struct UpdateRequest {
    pub loaded: Loaded,
    pub request: u64,
    pub scene_generation: u64,
}

impl UpdateRequest {
    fn check(&self, ui: &MainWindow, deps: &EditDeps) -> Result<(), &'static str> {
        if !session::owns_view(ui)
            || self.request != REQUEST.with(Cell::get)
            || !session::loaded()
                .is_some_and(|live| self.loaded.same_request(&live) && self.loaded.hdr == live.hdr)
        {
            return Err(VIEW_CHANGED);
        }
        self.check_scene(deps)
    }

    fn check_scene(&self, deps: &EditDeps) -> Result<(), &'static str> {
        check_scene(&deps.render_ctx, self.loaded.id, self.scene_generation)
    }
}

/// The scene a waiting update was asked for is still the one on screen.
pub(super) fn check_scene(
    ctx: &Mutex<RenderContext>,
    id: i64,
    scene_generation: u64,
) -> Result<(), &'static str> {
    let mut ctx = RenderContext::lock(ctx);
    owner_check(ctx.planes_owner, id)?;
    if ctx.scene_generation() == scene_generation {
        Ok(())
    } else {
        Err(VIEW_CHANGED)
    }
}

/// Puts the live view into the job whose view shows. UI thread only.
pub(in crate::gui) fn update_job_from_view(ui: &MainWindow) {
    if !ui.global::<GuideModel>().invoke_allows_view_tabs() {
        return;
    }
    if !session::owns_view(ui) {
        return refuse(ui, NO_VIEW);
    }
    let Some(loaded) = session::loaded() else {
        return refuse(ui, NO_VIEW);
    };
    let facts = facts(ui);
    if facts.stage.is_some() {
        return;
    }
    let (can, reason) = availability(facts);
    if !can {
        refresh_can_update(ui);
        return refuse(ui, reason);
    }
    let Some(deps) = edit_deps() else {
        return refuse(ui, NO_LIST);
    };
    let id = loaded.id;
    let scene_generation = {
        let mut ctx = RenderContext::lock(&deps.render_ctx);
        if let Err(sentence) = owner_check(ctx.planes_owner, id) {
            drop(ctx);
            return refuse(ui, sentence);
        }
        ctx.scene_generation()
    };
    let request = REQUEST.with(|cell| {
        let next = cell.get().wrapping_add(1);
        cell.set(next);
        next
    });
    let request = UpdateRequest {
        loaded,
        request,
        scene_generation,
    };
    if confirm_replacement(request.loaded.hdr) {
        ask_hdr(ui, request);
    } else {
        prepare_update(ui, request);
    }
}

/// An unresolved map can be replaced by an active panorama or by the studio rig.
fn ask_hdr(ui: &MainWindow, request: UpdateRequest) {
    ask_write_confirm(
        ui,
        "Replace the Job's HDR Map?",
        REPLACE_MAP_TEXT.to_string(),
        "Update Job",
        None,
        move |ui| prepare_update(ui, request),
    );
}

/// The job list was read again: ends the view of a job that is gone, and looks at the content
/// of one whose row was rewritten.
pub(in crate::gui) fn follow_list(ui: &MainWindow, listed: &[RenderJobMeta]) {
    if !session::owns_view(ui) {
        return;
    }
    let Some(loaded) = session::loaded() else {
        return;
    };
    let Some(meta) = listed.iter().find(|meta| meta.job_id == loaded.id) else {
        session::end(ui, session::EndReason::JobDeleted);
        return;
    };
    if meta.revision == loaded.revision {
        return;
    }
    let asked = loaded.clone();
    vault_desk::read(
        ui,
        CONTENT.with(Question::ask),
        move |vault| vault.read(|db| stored_content(db, &asked)),
        move |ui: &MainWindow, answer| land_content(ui, &loaded, answer),
    );
}

/// The revision of the stored row and whether it still holds the job of the view; `None`: the
/// row is gone.
pub(super) fn stored_content(
    db: &Database,
    loaded: &Loaded,
) -> Result<Option<(u32, bool)>, String> {
    let Some(row) = db
        .get_render_job(loaded.id)
        .map_err(|error| format!("The job could not be read: {error}"))?
    else {
        return Ok(None);
    };
    let same = job_of_row(db, &row)? == *loaded.job;
    Ok(Some((row.meta.revision, same)))
}

/// What [`stored_content`] found. A row that is gone or cannot be read changes nothing: the
/// next list asks again.
pub(super) fn land_content(
    ui: &MainWindow,
    asked: &Loaded,
    answer: Result<Result<Option<(u32, bool)>, String>, Lost>,
) {
    match answer.ok().and_then(Result::ok).flatten() {
        Some((revision, true)) => session::note_revision(asked, revision),
        Some((_, false)) => {
            session::mark_row_changed(asked);
            refresh_can_update(ui);
        }
        None => {}
    }
}

fn prepare_update(ui: &MainWindow, request: UpdateRequest) {
    let Some(deps) = edit_deps() else {
        return refuse(ui, NO_LIST);
    };
    if let Err(reason) = request.check(ui, &deps) {
        return refuse(ui, reason);
    }
    let new = match plan_update(ui, &deps, &request.loaded) {
        Ok(new) => new,
        Err(reason) => return refuse(ui, &reason),
    };
    if new != *request.loaded.job && needs_curves(&request.loaded.job, &new) {
        start_measure(ui, request, new);
    } else {
        commit_request(ui, request, new);
    }
}

fn plan_update(
    ui: &MainWindow,
    deps: &EditDeps,
    loaded: &Loaded,
) -> Result<RenderJobFile, String> {
    let output = deps.settings_store.snapshot().settings.output.sanitised();
    let exponent = if matches!(loaded.job.kind, JobKind::TiltVideo(_)) {
        output.tilt_video.sample_exponent
    } else {
        output.still.sample_exponent
    };
    capture_update(
        &deps.render_ctx,
        &loaded.job,
        loaded.hdr,
        EditViewMode::from_raw(ui.global::<SolidPreviewModel>().get_view_mode()),
        path_default_samples(exponent),
    )
}

/// Whether `new` is a video that draws an overlay whose curves must be measured again: they
/// are stale, or `old` was measured for something else.
pub(super) fn needs_curves(old: &RenderJobFile, new: &RenderJobFile) -> bool {
    matches!(
        &new.kind,
        JobKind::TiltVideo(video)
            if video.overlay.count() > 0
                && (video.curves_are_stale() || !same_curves(old, new))
    )
}

/// Puts the curves this process measured into a video, one set for each axis.
fn put_curves(job: &mut RenderJobFile, curves: Vec<MetricCurvesData>) {
    if let JobKind::TiltVideo(video) = &mut job.kind {
        video.set_curves(curves, pleochroma::color::metrics::FIGURE_MODEL_VERSION);
    }
}

/// Measures the curves of the new stone off the UI thread, then writes the job.
fn start_measure(ui: &MainWindow, request: UpdateRequest, new: RenderJobFile) {
    let JobKind::TiltVideo(video) = &new.kind else {
        return;
    };
    let axes: Vec<u32> = video.axes_iter().collect();
    enter(ui, &request, Stage::Measuring);
    let measured = new.clone();
    let never_stopped = Arc::new(AtomicBool::new(false));
    spawn_measure(ui, measured, axes, never_stopped, move |ui, result| {
        finish_video(ui, request, new, result);
    });
}

/// Marks `request` as busy with `stage`, which switches Update off.
fn enter(ui: &MainWindow, request: &UpdateRequest, stage: Stage) {
    WORK.set(Some(Work {
        generation: request.loaded.generation,
        request: request.request,
        stage,
    }));
    refresh_can_update(ui);
}

/// Clears the stage when it is the one of `request`, and says whether it was.
fn leave(request: &UpdateRequest) -> bool {
    WORK.with_mut(|work| {
        let own = work.is_some_and(|work| {
            work.generation == request.loaded.generation && work.request == request.request
        });
        if own {
            *work = None;
        }
        own
    })
}

pub(super) fn finish_video(
    ui: &MainWindow,
    request: UpdateRequest,
    mut new: RenderJobFile,
    result: Result<Vec<MetricCurvesData>, String>,
) {
    if !leave(&request) || !session::owns_view(ui) {
        return;
    }
    refresh_can_update(ui);
    let Some(deps) = edit_deps() else {
        return refuse(ui, NO_LIST);
    };
    if let Err(reason) = request.check(ui, &deps) {
        return refuse(ui, reason);
    }
    let curves = match result {
        Ok(curves) => curves,
        Err(sentence) => return crate::gui::show_toast(ui, &sentence, MessageKind::Error),
    };
    put_curves(&mut new, curves);
    if let Err(error) = new.validate() {
        return refuse(ui, &error.to_string());
    }
    commit_request(ui, request, new);
}

fn commit_request(ui: &MainWindow, request: UpdateRequest, new: RenderJobFile) {
    let Some(deps) = edit_deps() else {
        return refuse(ui, NO_LIST);
    };
    if !ui.global::<GuideModel>().invoke_allows_view_tabs() {
        return;
    }
    if let Err(reason) = request.check(ui, &deps) {
        return refuse(ui, reason);
    }
    enter(ui, &request, Stage::Saving);
    let (loaded, job) = (request.loaded.clone(), new.clone());
    vault_desk::write(
        ui,
        move |vault| vault.write(|db| store_update(db, &loaded, &job)),
        move |ui: &MainWindow, answer| finish_write(ui, &request, &new, answer),
    );
}

/// The row was written, or not: says so and takes it into the view. The job was written also
/// when another view shows by then.
pub(super) fn finish_write(
    ui: &MainWindow,
    request: &UpdateRequest,
    new: &RenderJobFile,
    answer: Result<Stored, Lost>,
) {
    leave(request);
    let loaded = &request.loaded;
    match answer {
        Err(lost) => crate::gui::show_toast(
            ui,
            &lost.sentence("The job could not be saved"),
            MessageKind::Error,
        ),
        Ok(stored) => {
            // Before the report: its list is compared with the view.
            if let Some(revision) = stored.revision {
                session::saved(loaded, revision, new.clone());
            } else if stored.outcome == UpdateOutcome::RowChanged {
                session::mark_row_changed(loaded);
            }
            let notice = stored.notice.as_deref();
            report(ui, loaded.id, &stored.outcome, &loaded.job, new, notice);
        }
    }
    refresh_can_update(ui);
}

/// How an update ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum UpdateOutcome {
    /// The row was rewritten; `requeued` when the job went back in the queue.
    Saved {
        /// Whether the job was put back in the queue.
        requeued: bool,
    },
    /// The view already matches the job; nothing was written.
    Unchanged,
    /// The row is gone or no longer holds the job of the view.
    RowChanged,
    /// Nothing was written; the sentence says why.
    Refused(String),
}

/// What the write of an update ended with; `revision` is the row's new one after a save.
pub(super) struct Stored {
    pub outcome: UpdateOutcome,
    pub notice: Option<String>,
    pub revision: Option<u32>,
}

impl Stored {
    /// An ending that wrote nothing.
    const fn unwritten(outcome: UpdateOutcome) -> Self {
        Self {
            outcome,
            notice: None,
            revision: None,
        }
    }
}

/// Writes `new` over the row the view was loaded from. Runs on the library's writer.
///
/// The row is written when it still holds the job of the view, whatever state it is in unless it
/// runs. The picture changed, so the Save rules of the edit dialog for a pixel change apply: a
/// waiting job is saved in place, a paused job keeps its place and starts from frame 0, and a
/// failed, done or cancelled job goes back in the queue from frame 0. The token never changes.
pub(super) fn store_update(db: &Database, loaded: &Loaded, new: &RenderJobFile) -> Stored {
    let refused = |sentence: String| Stored::unwritten(UpdateOutcome::Refused(sentence));
    let row = match db.get_render_job(loaded.id) {
        Ok(Some(row)) => row,
        Ok(None) => return Stored::unwritten(UpdateOutcome::RowChanged),
        Err(error) => return refused(format!("The job could not be read: {error}")),
    };
    let mode = match edit_rule(convert::job_state(row.meta.state)) {
        Ok(mode) => mode,
        Err(refusal) => return refused(refusal.to_string()),
    };
    match job_of_row(db, &row) {
        Ok(job) if job == *loaded.job => {}
        Ok(_) => return Stored::unwritten(UpdateOutcome::RowChanged),
        Err(sentence) => return refused(sentence),
    }
    if *new == *loaded.job {
        return Stored::unwritten(UpdateOutcome::Unchanged);
    }
    let Some(revision) = row.meta.revision.checked_add(1) else {
        return refused("The job revision is exhausted.".to_string());
    };
    let requeued = !matches!(mode, EditMode::InPlace);
    let outcome = write_row(db, &row.meta, new, requeued);
    if !matches!(outcome, UpdateOutcome::Saved { .. }) {
        return Stored::unwritten(outcome);
    }
    let notice = TrayDrop::of_text(&row.snapshot)
        .map(|dropped| dropped.sentence(&format!("job {}", loaded.id)));
    Stored {
        outcome,
        notice,
        revision: Some(revision),
    }
}

/// Rewrites the row under its claim, if it is still as `meta` read it.
fn write_row(
    db: &Database,
    meta: &RenderJobMeta,
    new: &RenderJobFile,
    requeued: bool,
) -> UpdateOutcome {
    let text = match codec::to_text(new) {
        Ok(text) => text,
        Err(error) => return UpdateOutcome::Refused(error.to_string()),
    };
    let updated = UpdatedJob {
        label: new.label.clone(),
        summary: job_summary(new),
        output_path: new.output.clone(),
        frames_total: new.frames_total(),
        snapshot_version: new.format,
        snapshot: text,
        new_state: requeued.then_some(RenderJobState::Queued),
        reset_progress: true,
    };
    let _claim = match crate::gui::render_jobs::controller::claim_job(db, meta.job_id) {
        Ok(Some(claim)) => claim,
        Ok(None) => return UpdateOutcome::Refused(EditRefusal::RUNNING_SENTENCE.to_string()),
        Err(error) => {
            return UpdateOutcome::Refused(format!("The job could not be claimed: {error}"));
        }
    };
    let expected = ExpectedRow::from_meta(meta);
    match db.update_render_job_at(meta.job_id, &expected, &updated, unix_now()) {
        Ok(true) => {
            // The zones now live in the job file itself.
            forget_job_zones(db, meta.job_id);
            UpdateOutcome::Saved { requeued }
        }
        Ok(false) => UpdateOutcome::RowChanged,
        Err(error) => UpdateOutcome::Refused(format!("The job could not be saved: {error}")),
    }
}

/// The sentence a saved update shows; it names the new sample count when the renderer changes
/// from Ray-Traced to Path-Traced.
#[must_use]
pub(super) fn saved_text(
    id: i64,
    old: &RenderJobFile,
    new: &RenderJobFile,
    requeued: bool,
) -> String {
    let mut text = format!("Job {id} now shows this view.");
    match (old.engine.is_ray(), new.engine.is_ray()) {
        (false, true) => text.push_str(" It is now Ray-Traced."),
        (true, false) => {
            text.push_str(" It is now Path-Traced with ");
            text.push_str(&new.samples_per_pixel().to_string());
            text.push_str(" samples per pixel; Edit Render Job changes that.");
        }
        _ => {}
    }
    if requeued {
        text.push_str(" It is back in the queue.");
    }
    text
}

/// Shows how the update ended and refreshes the rows.
fn report(
    ui: &MainWindow,
    id: i64,
    outcome: &UpdateOutcome,
    old: &RenderJobFile,
    new: &RenderJobFile,
    notice: Option<&str>,
) {
    match outcome {
        UpdateOutcome::Saved { requeued } => {
            job_changed(id);
            crate::gui::show_toast(
                ui,
                &with_notice(saved_text(id, old, new, *requeued), notice),
                toast_kind(MessageKind::Info, notice.is_some()),
            );
        }
        UpdateOutcome::Unchanged => crate::gui::show_toast(
            ui,
            "This view already matches the job; nothing was changed.",
            MessageKind::Info,
        ),
        UpdateOutcome::RowChanged => refuse(ui, EDITED_SINCE),
        UpdateOutcome::Refused(sentence) => refuse(ui, sentence),
    }
}
