//! Saving an edited render job: the Save table, the optimistic guard, the label rule, and the one path that inserts a new job.
//!
//! Reading and writing the library happens on a worker (`on_job_writer`). The token of a job
//! never changes on a save; a new job (Duplicate, Save as New Job, a copy) always gets a fresh
//! one.

use super::{
    load::{forget_job_zones, job_of_row, load_from},
    material::JobMaterials,
    naming::{JobKindTag, automatic_label, queued_outputs, reserve_in},
    output::taken_note,
};
use crate::{
    MainWindow,
    bridge::render_thread::RenderContext,
    gui::{
        background::{Lost, run_in_background},
        render_jobs::{
            add::{add_until_free, insert_all},
            controller::{claim_job, unix_now},
            convert::{self, vault_state},
            job_summary::job_summary,
            tray_notice::TrayDrop,
        },
        vault_desk::{self, Vault},
    },
    settings::SettingsPersister,
};
use pleochroma_render_jobs::{
    RenderJobFile, codec,
    edit::{Decision, EditRefusal, JobEdit, Requeue, decide, edit_rule, label_after_edit},
    job::{format_for, new_job_token},
};
use pleochroma_vault::{
    db::sqlite::{Database, ExpectedRow, RenderJobState, UpdatedJob},
    model::render_job::RenderJobMeta,
};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

/// The shared handles the edit code needs: the render context and the settings. The job list is
/// reached over the vault desk.
#[derive(Clone)]
pub(in crate::gui) struct EditDeps {
    /// The live render context (materials, lighting).
    pub(in crate::gui) render_ctx: Arc<Mutex<RenderContext>>,
    /// The settings.
    pub(in crate::gui) settings_store: Arc<SettingsPersister>,
}

/// The sentence for a write that gave back no row.
const NOT_SAVED: &str = "The job could not be saved.";

impl EditDeps {
    /// The materials of the window as one value. The plain lock, not `RenderContext::lock`:
    /// that one compares the scene when its guard ends and may cancel a frame, which a reader
    /// must not do.
    pub(in crate::gui) fn materials(&self) -> JobMaterials {
        JobMaterials::of(&self.render_ctx.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

crate::gui::window_local::window_local! {
    /// The handles `setup` stored (UI thread only).
    static DEPS: Option<EditDeps>, holds: Option::is_some;
}

/// Stores the handles of the main window; called by `edit::setup`.
pub(in crate::gui::render_jobs) fn install_deps(deps: EditDeps) {
    DEPS.set(Some(deps));
}

/// The handles `edit::setup` stored, or `None` before it ran.
#[must_use]
pub(in crate::gui) fn deps() -> Option<EditDeps> {
    DEPS.peek(Clone::clone)
}

/// How a save ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::gui) enum SaveOutcome {
    /// The row was rewritten in place.
    Saved,
    /// A new job was inserted with this id.
    Created(i64),
    /// The row holds another job than the one the dialog was opened with, or it is gone.
    RowChanged,
    /// The job rendered further; nothing was written. The row as it is now.
    Progressed(ExpectedRow),
    /// A done or cancelled job whose compute or transfer changed: ask "Render this job again?".
    AskRequeue,
    /// The save was refused; the sentence says why.
    Refused(String),
}

/// The job after `edit`, with the label rule applied: the label is rebuilt only while it still
/// equals the automatic label of the job before the edit.
///
/// # Errors
///
/// The sentence of the refusal of [`JobEdit::apply`].
pub(super) fn prepared_job(job: &RenderJobFile, edit: &JobEdit) -> Result<RenderJobFile, String> {
    let mut new = edit.apply(job).map_err(|refusal| refusal.to_string())?;
    new.label = label_after_edit(&new.label, &automatic_label(job), &automatic_label(&new));
    if new.label.trim().is_empty() {
        new.label = automatic_label(&new);
    }
    // Curves measured for this save must be those the job renders with.
    if edit.curves.is_some() {
        new.validate().map_err(|error| error.to_string())?;
    }
    Ok(new)
}

/// Whether a save would throw away work that the dialog has not shown: the job rendered further after it was opened.
pub(super) fn loses_unseen_work(shown: &ExpectedRow, now: &ExpectedRow, resets: bool) -> bool {
    let finished = now.state == RenderJobState::Done && shown.state != RenderJobState::Done;
    resets && (finished || now.frames_done > shown.frames_done)
}

/// Rewrites job `meta.job_id` with `edit`, as the state of the row at the save allows.
///
/// `job` must be the job the row holds; [`save_row`] checks that. A save that would start the
/// job over writes nothing when it rendered further than `shown` says.
///
/// The token never changes. A failed job with a label-only edit stays failed. No export
/// default and no lighting setting is written.
pub(super) fn write_edit(
    db: &Database,
    meta: &RenderJobMeta,
    job: &RenderJobFile,
    shown: &ExpectedRow,
    edit: &JobEdit,
    requeue: Requeue,
    running: bool,
) -> SaveOutcome {
    if running {
        return SaveOutcome::Refused(EditRefusal::Running.to_string());
    }
    let mode = match edit_rule(convert::job_state(meta.state)) {
        Ok(mode) => mode,
        Err(refusal) => return SaveOutcome::Refused(refusal.to_string()),
    };
    // The row just read, so that a runner cannot slip in between the check and the write.
    let stored_row = ExpectedRow::from_meta(meta);
    let resets = edit.resets_progress(job);
    if loses_unseen_work(shown, &stored_row, resets) {
        return SaveOutcome::Progressed(stored_row);
    }
    let new = match prepared_job(job, edit) {
        Ok(new) => new,
        Err(sentence) => return SaveOutcome::Refused(sentence),
    };
    let plan = match decide(mode, edit.only_label_or_name(), resets, requeue) {
        Decision::Ask => return SaveOutcome::AskRequeue,
        Decision::Write(plan) => plan,
    };
    let text = match codec::to_text(&new) {
        Ok(text) => text,
        Err(error) => return SaveOutcome::Refused(error.to_string()),
    };
    let updated = UpdatedJob {
        label: new.label.clone(),
        summary: job_summary(&new),
        output_path: new.output.clone(),
        frames_total: new.frames_total(),
        snapshot_version: new.format,
        snapshot: text,
        new_state: plan.new_state.map(vault_state),
        reset_progress: plan.reset_progress,
    };
    match db.update_render_job_at(meta.job_id, &stored_row, &updated, unix_now()) {
        Ok(true) => {
            // The zones now live in the job file itself.
            forget_job_zones(db, meta.job_id);
            SaveOutcome::Saved
        }
        Ok(false) => SaveOutcome::RowChanged,
        Err(error) => SaveOutcome::Refused(format!("The job could not be saved: {error}")),
    }
}

/// A job that was added to the queue, and where it will write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::gui) struct QueuedJob {
    /// The id of its row.
    pub(in crate::gui) id: i64,
    /// The picture or the frame folder of the stored row.
    pub(in crate::gui) output: PathBuf,
}

/// `job` as a new one: a token of its own, `now` as its date, the scene frozen for the file,
/// the format and a label.
///
/// # Errors
///
/// The sentence of the rule the job breaks.
pub(super) fn stamped(mut job: RenderJobFile, now: i64) -> Result<RenderJobFile, String> {
    job.token = new_job_token();
    job.created_at = now;
    // Every writer of a job freezes its scene for the file before it stamps the format.
    convert::freeze_scene_for_file(&mut job)?;
    job.format = format_for(&job);
    if job.label.trim().is_empty() {
        job.label = automatic_label(&job);
    }
    // A copy keeps the curves of its source, stale or not; the run measures stale ones.
    job.validate_stored().map_err(|error| error.to_string())?;
    Ok(job)
}

/// Inserts `jobs` right behind `after_id`, in order; `None` when another job holds one of
/// their outputs now.
///
/// # Errors
///
/// The sentence of [`insert_all`].
pub(super) fn insert_behind(
    db: &Database,
    after_id: i64,
    jobs: &[RenderJobFile],
    now: i64,
) -> Result<Option<Vec<i64>>, String> {
    let ids = insert_all(db, jobs, now)?;
    if let Some(ids) = &ids {
        let mut after = after_id;
        for &id in ids {
            place_after(db, after, id);
            after = id;
        }
    }
    Ok(ids)
}

/// Queues `job` right behind `after_id` with a free output and a token of its own. It asks the
/// disk and locks the library, so only a worker calls it.
///
/// # Errors
///
/// A sentence when the job breaks a rule or the library refuses it.
pub(in crate::gui) fn queue_new_job(
    vault: &Vault,
    after_id: i64,
    job: &RenderJobFile,
) -> Result<QueuedJob, String> {
    let now = unix_now();
    let mut output = PathBuf::new();
    let ids = add_until_free(
        vec![stamped(job.clone(), now)?],
        || vault.read(|db| queued_outputs(db, None)),
        &|path| path.exists(),
        |jobs| {
            let ids = vault.write(|db| insert_behind(db, after_id, jobs, now));
            if let Some(first) = jobs.first() {
                output = PathBuf::from(&first.output);
            }
            ids
        },
    )?;
    let id = ids.first().copied().ok_or_else(|| NOT_SAVED.to_owned())?;
    Ok(QueuedJob { id, output })
}

/// Moves job `id` to the place right after `after_id`. A failure leaves the job at the end.
fn place_after(db: &Database, after_id: i64, id: i64) {
    let listed = match db.list_render_jobs() {
        Ok(metas) => metas,
        Err(error) => {
            tracing::warn!("The render job list could not be read: {error}");
            return;
        }
    };
    let mut ids: Vec<i64> = listed
        .iter()
        .map(|meta| meta.job_id)
        .filter(|other| *other != id)
        .collect();
    match ids.iter().position(|other| *other == after_id) {
        Some(at) => ids.insert(at + 1, id),
        None => ids.push(id),
    }
    if let Err(error) = db.reorder_render_jobs(&ids) {
        tracing::warn!("The new render job could not be placed: {error}");
    }
}

/// Runs `work` with the library on a thread of its own ("render-job-write"): for writes that
/// look at the disk first.
pub(in crate::gui) fn on_job_writer<T: Send + 'static>(
    ui: &MainWindow,
    work: impl FnOnce(&Vault) -> T + Send + 'static,
    done: impl FnOnce(&MainWindow, Result<T, Lost>) + 'static,
) {
    let vault = vault_desk::vault();
    run_in_background(
        "render-job-write",
        ui,
        move || with_vault(vault, work),
        move |ui: &MainWindow, answer| done(ui, answer.flatten()),
    );
}

/// `work` on the library; [`Lost::Closed`] without one.
pub(super) fn with_vault<T>(
    vault: Option<Vault>,
    work: impl FnOnce(&Vault) -> T,
) -> Result<T, Lost> {
    vault.map(|vault| work(&vault)).ok_or(Lost::Closed)
}

/// Saves `edit` as a new job after `id`: Save as New Job.
pub(super) fn create_from_edit(
    vault: &Vault,
    id: i64,
    job: &RenderJobFile,
    edit: &JobEdit,
) -> Result<QueuedJob, String> {
    queue_new_job(vault, id, &prepared_job(job, edit)?)
}

/// Queues a new job made from job `source` with `make`, and the sentence for what the new job
/// lacks of the source's stored options.
///
/// # Errors
///
/// The sentence that the source cannot be read, or that of `make`; nothing is said then.
pub(super) fn queued_from(
    vault: &Vault,
    source: i64,
    make: impl FnOnce(&Vault) -> Result<QueuedJob, String>,
) -> Result<(QueuedJob, Option<String>), String> {
    let dropped = vault.read(|db| TrayDrop::of_row(db, source))?;
    let queued = make(vault)?;
    let notice =
        dropped.map(|dropped| dropped.sentence(&format!("the new job {}", queued.id)));
    Ok((queued, notice))
}

/// A queued copy of job `id` right after it, with its own output: Duplicate.
///
/// # Errors
///
/// The sentence that the job cannot be read or queued.
pub(super) fn duplicate_on(
    vault: &Vault,
    id: i64,
) -> Result<(QueuedJob, Option<String>), String> {
    queued_from(vault, id, |vault| {
        let (_, job) = vault.read(|db| load_from(db, id))?;
        queue_new_job(vault, id, &job)
    })
}

/// [`write_edit`] on the row of job `id` as it is stored, and the sentence for what the save
/// left out of it.
///
/// The row must still hold `job`; its state, frames and revision may have moved.
pub(super) fn save_row(
    db: &Database,
    id: i64,
    shown: &ExpectedRow,
    job: &RenderJobFile,
    edit: &JobEdit,
    requeue: Requeue,
    running: bool,
) -> (SaveOutcome, Option<String>) {
    let row = match db.get_render_job(id) {
        Ok(Some(row)) => row,
        Ok(None) => return (SaveOutcome::RowChanged, None),
        Err(error) => {
            let sentence = format!("The job could not be read: {error}");
            return (SaveOutcome::Refused(sentence), None);
        }
    };
    if !job_of_row(db, &row).is_ok_and(|stored| stored == *job) {
        return (SaveOutcome::RowChanged, None);
    }
    let dropped = TrayDrop::of_text(&row.snapshot);
    let outcome = write_edit(db, &row.meta, job, shown, edit, requeue, running);
    let notice = dropped
        .filter(|_| outcome == SaveOutcome::Saved)
        .map(|dropped| dropped.sentence(&format!("job {id}")));
    (outcome, notice)
}

/// What one press of a save button asks the worker to do.
pub(super) struct SaveOrder {
    /// The job the dialog edits.
    pub(super) id: i64,
    /// The state and the finished frames the dialog shows.
    pub(super) expected: ExpectedRow,
    /// The job as the dialog loaded it.
    pub(super) job: RenderJobFile,
    /// The changes, with the output as it was asked for.
    pub(super) edit: JobEdit,
    /// Save as New Job instead of Save Changes.
    pub(super) as_new: bool,
    /// The answer of the three-button question.
    pub(super) requeue: Requeue,
}

/// What a save did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SaveAnswer {
    /// How it ended.
    pub(super) outcome: SaveOutcome,
    /// The sentence for a tray option the written job no longer holds.
    pub(super) notice: Option<String>,
    /// The sentence about a numbered output.
    pub(super) taken: Option<String>,
}

impl SaveAnswer {
    /// A save that was refused with `sentence`.
    pub(super) const fn refused(sentence: String) -> Self {
        Self {
            outcome: SaveOutcome::Refused(sentence),
            notice: None,
            taken: None,
        }
    }
}

/// Writes `order` to the library. Save Changes writes only while the row still holds the job
/// the dialog was opened with; a new output gets the first free name. Only a worker calls it.
pub(super) fn write_save(vault: &Vault, order: &SaveOrder, running: bool) -> SaveAnswer {
    if order.as_new {
        return write_as_new(vault, order);
    }
    order.edit.output.as_ref().map_or_else(
        || vault.write(|db| claim_and_save(db, order, &order.edit, running)),
        |wanted| write_to_new_output(vault, order, wanted, running),
    )
}

/// Save as New Job.
fn write_as_new(vault: &Vault, order: &SaveOrder) -> SaveAnswer {
    let wanted = order
        .edit
        .output
        .clone()
        .unwrap_or_else(|| PathBuf::from(&order.job.output));
    let made = queued_from(vault, order.id, |vault| {
        create_from_edit(vault, order.id, &order.job, &order.edit)
    });
    match made {
        Ok((queued, notice)) => SaveAnswer {
            outcome: SaveOutcome::Created(queued.id),
            notice,
            taken: taken_note(&wanted, &queued.output),
        },
        Err(sentence) => SaveAnswer::refused(sentence),
    }
}

/// Save Changes with a new output: the name is looked for on the disk before the write, as a
/// new job does.
fn write_to_new_output(
    vault: &Vault,
    order: &SaveOrder,
    wanted: &Path,
    running: bool,
) -> SaveAnswer {
    let own = PathBuf::from(&order.job.output);
    let kind = JobKindTag::of(&order.job);
    let saved = save_until_free(
        wanted,
        kind,
        || vault.read(|db| queued_outputs(db, Some(&own))),
        &|path| path.exists(),
        |path| {
            vault.write(|db| {
                let queued = queued_outputs(db, Some(&own))?;
                if reserve_in(path, kind, &queued, &|_| false) != path {
                    return Ok(None);
                }
                let edit = JobEdit {
                    output: Some(path.to_path_buf()),
                    ..order.edit.clone()
                };
                Ok(Some(claim_and_save(db, order, &edit, running)))
            })
        },
    );
    match saved {
        Ok((answer, path)) => {
            let taken =
                taken_note(wanted, &path).filter(|_| answer.outcome == SaveOutcome::Saved);
            SaveAnswer { taken, ..answer }
        }
        Err(sentence) => SaveAnswer::refused(sentence),
    }
}

/// Takes the claim of the job and saves `edit` into its row.
fn claim_and_save(db: &Database, order: &SaveOrder, edit: &JobEdit, running: bool) -> SaveAnswer {
    let _claim = match claim_job(db, order.id) {
        Ok(Some(claim)) => claim,
        Ok(None) => return SaveAnswer::refused(EditRefusal::Running.to_string()),
        Err(error) => {
            return SaveAnswer::refused(format!("The job could not be claimed: {error}"));
        }
    };
    let (outcome, notice) = save_row(
        db,
        order.id,
        &order.expected,
        &order.job,
        edit,
        order.requeue,
        running,
    );
    SaveAnswer {
        outcome,
        notice,
        taken: None,
    }
}

/// How often a save looks for a free name before it gives up.
const NAME_ATTEMPTS: usize = 8;

/// Saves under the first free name of `wanted`; begins again (at most 8 times) when `save`
/// finds the name taken (`None`).
pub(super) fn save_until_free<R>(
    wanted: &Path,
    kind: JobKindTag,
    mut taken: impl FnMut() -> Result<Vec<PathBuf>, String>,
    exists: &dyn Fn(&Path) -> bool,
    mut save: impl FnMut(&Path) -> Result<Option<R>, String>,
) -> Result<(R, PathBuf), String> {
    for _ in 0..NAME_ATTEMPTS {
        let path = reserve_in(wanted, kind, &taken()?, exists);
        if let Some(saved) = save(&path)? {
            return Ok((saved, path));
        }
    }
    Err("The job list changed while the job was saved. Try again.".to_owned())
}
