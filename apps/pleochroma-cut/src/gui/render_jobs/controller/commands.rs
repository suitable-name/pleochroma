//! The buttons of the Jobs window: what a command does to a row, the commands that wait for
//! their turn, Clear Finished and Show.

use super::{
    CLAIMS_AT_ONCE, JobController,
    ownership::{ClaimedRow, RunOwner, claim_row, rewrite_state},
    under_way::Turn,
    unix_now, with_controller,
};
use crate::gui::{
    background::{Lost, run_in_background},
    external_links::open_folder,
    messages::MessageKind,
    render_jobs::{
        convert::{job_state, vault_state},
        execute::restart_video_output,
    },
    tilt::video_export::ownership::VideoFolder,
    show_toast,
    vault_desk::{self, Vault},
};
use anyhow::{bail, ensure};
use pleochroma_editor::guide::viewing_events::RENDER_JOB_RESUMED;
use pleochroma_render_jobs::{
    codec,
    order::{moved, moved_to_front},
    state::{BEING_CANCELLED, CommandEffect, JobCommand, StopReason, command_effect},
};
use pleochroma_vault::{
    db::sqlite::{Database, ExpectedRow, RenderJobEnd, RenderJobState},
    model::render_job::{RenderJob, RenderJobKind, RenderJobMeta},
};
use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

/// What the row shows while a restart prepares the frame folder of a video.
const PREPARING_FOLDER: &str = "Preparing the video folder";

const RESTART_FAILED: &str = "The render job could not be restarted";

/// The frame folder of a tilt video job that is gone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct UnusedFolder {
    /// The folder.
    pub(super) root: PathBuf,
    /// The token of the job that claimed it.
    pub(super) token: String,
}

/// What a command did to the library.
#[derive(Debug)]
pub(super) struct Applied {
    /// Whether the row was written; `false` for a row that is gone.
    pub changed: bool,
    /// The frame folders of the tilt videos that were deleted.
    pub folders: Vec<UnusedFolder>,
}

impl Applied {
    /// The row was gone, so nothing was written.
    const fn nothing() -> Self {
        Self {
            changed: false,
            folders: Vec::new(),
        }
    }
}

/// The frame folder of a tilt video row; `None` for a still and for a text that cannot be read.
fn unused_folder(row: &RenderJob) -> Option<UnusedFolder> {
    if row.meta.kind != RenderJobKind::TiltVideo {
        return None;
    }
    let job = codec::from_text(&row.snapshot).ok()?;
    Some(UnusedFolder {
        root: PathBuf::from(job.output),
        token: job.token,
    })
}

/// Removes each of `folders` that holds nothing but the notes of its job. A folder that cannot
/// be removed is logged and stays.
pub(super) fn release_folders(folders: &[UnusedFolder]) {
    for folder in folders {
        if let Err(error) = VideoFolder::release_unused_at(&folder.root, &folder.token) {
            tracing::warn!(
                "Could not remove the video folder {}: {error}",
                folder.root.display()
            );
        }
    }
}

/// Whether `command` needs the job to be free. A move changes a place only.
const fn asks(command: JobCommand) -> bool {
    !matches!(command, JobCommand::MoveUp | JobCommand::MoveDown)
}

impl JobController {
    /// A row button: does the command now, or keeps it until its job is free.
    pub fn command(&self, id: i64, command: JobCommand) {
        if id <= 0 {
            return;
        }
        if !asks(command) {
            self.act(id, command);
            return;
        }
        let words = self.words_for(id, command);
        let held = self.is_held(id);
        let turn = self.under_way.borrow_mut().ask(id, command, words, held);
        if turn == Turn::Now {
            self.act(id, command);
        }
    }

    /// Does the kept commands whose job is free.
    pub(super) fn go_on(&self) {
        loop {
            // `act` borrows the commands again, so the borrow ends before it.
            let next = self.under_way.borrow_mut().next(|id| self.is_held(id));
            let Some((id, command)) = next else {
                break;
            };
            self.act(id, command);
        }
    }

    /// Whether the row waits for the start of the next job.
    fn is_held(&self, id: i64) -> bool {
        self.state.borrow().starting
            && self
                .metas
                .borrow()
                .iter()
                .any(|meta| meta.job_id == id && meta.state == RenderJobState::Queued)
    }

    fn words_for(&self, id: i64, command: JobCommand) -> &'static str {
        let video = self
            .metas
            .borrow()
            .iter()
            .any(|meta| meta.job_id == id && meta.kind == RenderJobKind::TiltVideo);
        if command == JobCommand::Restart && video {
            PREPARING_FOLDER
        } else {
            ""
        }
    }

    fn release(&self, id: i64, command: JobCommand) {
        if asks(command) {
            self.under_way.borrow_mut().done(id);
        }
    }

    /// Applies what the state machine says the command does, on the row as it is now.
    fn act(&self, id: i64, command: JobCommand) {
        let meta = self
            .metas
            .borrow()
            .iter()
            .find(|meta| meta.job_id == id)
            .cloned();
        let Some(meta) = meta else {
            self.release(id, command);
            self.refresh();
            return;
        };
        match command_effect(job_state(meta.state), command) {
            CommandEffect::Refused(message) => {
                self.release(id, command);
                self.toast(message, MessageKind::Info);
                self.refresh();
            }
            CommandEffect::StopRunning(StopReason::Pause)
                if self
                    .owner_of(id)
                    .is_some_and(|owner| owner.stop_request().cancels()) =>
            {
                self.release(id, command);
                self.toast(BEING_CANCELLED, MessageKind::Info);
                self.show();
            }
            CommandEffect::StopRunning(reason) if self.request_stop(id, reason) => {
                self.release(id, command);
                self.show();
            }
            CommandEffect::SetState {
                reset_progress: true,
                ..
            } if meta.kind == RenderJobKind::TiltVideo => self.restart_video_in_background(meta),
            _ => self.send_command(meta, command),
        }
    }

    fn send_command(&self, meta: RenderJobMeta, command: JobCommand) {
        let id = meta.job_id;
        let what = if command == JobCommand::Restart {
            RESTART_FAILED
        } else {
            "The render job could not be updated"
        };
        let now = unix_now();
        self.change(
            move |db| apply_command(db, &meta, command, now),
            move |controller, answer| {
                controller.release(id, command);
                match answer {
                    Ok(Ok(applied)) => {
                        if command == JobCommand::Resume && applied.changed {
                            controller.tell_lesson(RENDER_JOB_RESUMED);
                        }
                        controller.clean_up(applied.folders);
                    }
                    Ok(Err(error)) => {
                        controller.toast(&format!("{what}: {error}"), MessageKind::Error);
                    }
                    Err(lost) => controller.toast(&lost.sentence(what), MessageKind::Error),
                }
            },
        );
    }

    /// Restarts a tilt video on a thread of its own: a share that does not answer must not
    /// hold up the library's other writes.
    fn restart_video_in_background(&self, meta: RenderJobMeta) {
        let id = meta.job_id;
        self.show();
        let Some(ui) = self.ui.upgrade() else {
            self.under_way.borrow_mut().done(id);
            return;
        };
        let vault = vault_desk::vault();
        let now = unix_now();
        run_in_background(
            "render-job-restart",
            &ui,
            move || {
                vault.map_or_else(
                    || Err("The library is not open.".to_owned()),
                    |vault| restart_video(&vault, &meta, now),
                )
            },
            move |_, answer| {
                with_controller(|controller| controller.land_restart(id, answer));
            },
        );
    }

    pub(super) fn land_restart(&self, id: i64, answer: Result<Result<(), String>, Lost>) {
        self.under_way.borrow_mut().done(id);
        match answer {
            Ok(Ok(())) => {}
            Ok(Err(text)) => {
                self.toast(&format!("{RESTART_FAILED}: {text}"), MessageKind::Error);
            }
            Err(lost) => self.toast(&lost.sentence(RESTART_FAILED), MessageKind::Error),
        }
        self.refresh();
        self.go_on();
    }

    /// The run of job `id`, when it is the one that renders now.
    fn owner_of(&self, id: i64) -> Option<Arc<RunOwner>> {
        self.state
            .borrow()
            .current
            .as_ref()
            .filter(|run| run.owner.id == id)
            .map(|run| Arc::clone(&run.owner))
    }

    fn request_stop(&self, id: i64, reason: StopReason) -> bool {
        if let Some(owner) = self.owner_of(id) {
            owner.request_stop(reason);
            return true;
        }
        false
    }

    /// Clear Finished: remove the Done and Cancelled jobs.
    pub fn clear_finished(&self) {
        let metas = self.metas.borrow().clone();
        self.change(
            move |db| delete_finished(db, &metas),
            |controller, answer| {
                const WHAT: &str = "The finished jobs could not be removed";
                match answer {
                    Ok(Ok(folders)) => controller.clean_up(folders),
                    Ok(Err(error)) => {
                        controller.toast(&format!("{WHAT}: {error}"), MessageKind::Error);
                    }
                    Err(lost) => controller.toast(&lost.sentence(WHAT), MessageKind::Error),
                }
            },
        );
    }

    /// Removes the empty folders of jobs that are gone, on a thread of its own: a folder may
    /// lie on a share. The jobs are deleted whatever becomes of it.
    pub(super) fn clean_up(&self, folders: Vec<UnusedFolder>) {
        if folders.is_empty() {
            return;
        }
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        run_in_background(
            "render-job-folders",
            &ui,
            move || release_folders(&folders),
            |_, _| {},
        );
    }

    /// Show: open the folder of what job `id` wrote (a video folder opens itself).
    pub fn show_result(&self, id: i64) {
        if id <= 0 {
            return;
        }
        let result_path = self
            .metas
            .borrow()
            .iter()
            .find(|meta| meta.job_id == id)
            .and_then(|meta| meta.result_path.clone());
        let Some(result_path) = result_path else {
            self.toast("This job has no finished file.", MessageKind::Info);
            return;
        };
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let path = PathBuf::from(result_path);
        open_folder(
            &ui,
            self.show_question.ask(),
            move || Ok(result_folder(&path)),
            |ui, answer| {
                if let Err(problem) = answer {
                    problem.log();
                    show_toast(ui, &problem.text, problem.kind);
                }
            },
        );
    }
}

/// The folder "Show" opens: a video's folder itself, the folder of anything else.
fn result_folder(path: &Path) -> PathBuf {
    if path.is_dir() {
        return path.to_path_buf();
    }
    path.parent().unwrap_or(path).to_path_buf()
}

/// Does `command` to the job of `meta`, the row the window showed when it was asked.
///
/// Returns whether it wrote, and the frame folder of a tilt video it deleted.
pub(super) fn apply_command(
    db: &Database,
    meta: &RenderJobMeta,
    command: JobCommand,
    now: i64,
) -> anyhow::Result<Applied> {
    let id = meta.job_id;
    if !asks(command) {
        return Ok(Applied {
            changed: move_row(db, id, command)?,
            folders: Vec::new(),
        });
    }
    let effect = command_effect(job_state(meta.state), command);
    if let CommandEffect::Refused(message) = effect {
        bail!("{message}");
    }
    let (_claim, row) = match claim_row(db, id)? {
        ClaimedRow::Acquired(claim, row) => (claim, row),
        ClaimedRow::Held => bail!("Another Pleochroma window holds the render job"),
        ClaimedRow::Missing => return Ok(Applied::nothing()),
    };
    let expected = ExpectedRow::from_meta(meta);
    ensure!(
        ExpectedRow::from_meta(&row.meta) == expected,
        "The render job changed"
    );
    let mut unused = Vec::new();
    match effect {
        CommandEffect::SetState {
            state,
            reset_progress,
        } => {
            let changed = rewrite_state(db, *row, vault_state(state), reset_progress, now)?;
            ensure!(changed, "The render job changed");
        }
        CommandEffect::StopRunning(reason) => {
            // Acquiring the claim proves the Running row has no active worker.
            let state = if reason == StopReason::Cancel {
                RenderJobState::Cancelled
            } else {
                RenderJobState::Paused
            };
            let end = RenderJobEnd {
                state,
                frames_done: expected.frames_done,
                error: None,
                result: None,
            };
            let changed = db.end_render_job_run(id, &expected, &end, now)?;
            ensure!(changed, "The render job changed");
        }
        CommandEffect::Delete => {
            let folder = unused_folder(&row);
            db.delete_render_job(id)?;
            unused.extend(folder);
        }
        CommandEffect::MoveToFront { requeue } => {
            let ids = listed_ids(&db.list_render_jobs()?);
            db.reorder_render_jobs(&moved_to_front(&ids, id))?;
            if requeue {
                let changed = rewrite_state(db, *row, RenderJobState::Queued, false, now)?;
                ensure!(changed, "The render job changed");
            }
        }
        // A move needs no claim, and a refusal has ended above.
        CommandEffect::Move(_) | CommandEffect::Refused(_) => {}
    }
    Ok(Applied {
        changed: true,
        folders: unused,
    })
}

fn listed_ids(metas: &[RenderJobMeta]) -> Vec<i64> {
    metas.iter().map(|meta| meta.job_id).collect()
}

/// Move Up and Move Down work on the places the library holds now, so two quick clicks are two
/// places. Returns whether the order was written.
fn move_row(db: &Database, id: i64, command: JobCommand) -> anyhow::Result<bool> {
    let metas = db.list_render_jobs()?;
    let Some(current) = metas.iter().find(|meta| meta.job_id == id) else {
        return Ok(false);
    };
    match command_effect(job_state(current.state), command) {
        CommandEffect::Refused(message) => bail!("{message}"),
        CommandEffect::Move(by) => {
            db.reorder_render_jobs(&moved(&listed_ids(&metas), id, by))?;
            Ok(true)
        }
        _ => Ok(false),
    }
}

/// Removes the Done and Cancelled jobs of `metas`, a group of claims at a time, and returns
/// the frame folders of the tilt videos that went.
pub(super) fn delete_finished(
    db: &Database,
    metas: &[RenderJobMeta],
) -> anyhow::Result<Vec<UnusedFolder>> {
    let mut unused = Vec::new();
    let finished: Vec<&RenderJobMeta> = metas
        .iter()
        .filter(|meta| job_state(meta.state).is_terminal())
        .collect();
    for group in finished.chunks(CLAIMS_AT_ONCE) {
        let mut claims = Vec::with_capacity(group.len());
        let mut rows = Vec::with_capacity(group.len());
        let mut folders = Vec::new();
        for meta in group {
            let expected = ExpectedRow::from_meta(meta);
            if let ClaimedRow::Acquired(claim, row) = claim_row(db, meta.job_id)?
                && ExpectedRow::from_meta(&row.meta) == expected
            {
                claims.push(claim);
                rows.push((meta.job_id, expected));
                folders.extend(unused_folder(&row).map(|folder| (meta.job_id, folder)));
            }
        }
        let deleted = db.delete_render_jobs_at(&rows)?;
        // Held until the rows are gone, so no window starts one of them meanwhile.
        drop(claims);
        unused.extend(
            folders
                .into_iter()
                .filter(|(id, _)| deleted.contains(id))
                .map(|(_, folder)| folder),
        );
    }
    Ok(unused)
}

/// Puts a tilt video back into the queue with an empty frame folder.
pub(super) fn restart_video(vault: &Vault, meta: &RenderJobMeta, now: i64) -> Result<(), String> {
    restart_with(vault, meta, now, restart_video_output)
}

/// [`restart_video`] with the step on the folder handed in. The library is not held during it.
pub(super) fn restart_with(
    vault: &Vault,
    meta: &RenderJobMeta,
    now: i64,
    folder: impl FnOnce(&str, &Path) -> io::Result<VideoFolder>,
) -> Result<(), String> {
    let claimed = vault.write(|db| -> Result<_, String> {
        let (claim, row) = match claim_row(db, meta.job_id).map_err(|error| error.to_string())? {
            ClaimedRow::Acquired(claim, row) => (claim, row),
            ClaimedRow::Held => return Err("Another window holds the render job".to_owned()),
            ClaimedRow::Missing => return Ok(None),
        };
        if ExpectedRow::from_meta(&row.meta) != ExpectedRow::from_meta(meta) {
            return Err("The render job changed before it could be restarted".to_owned());
        }
        let job = codec::from_text(&row.snapshot).map_err(|error| error.to_string())?;
        Ok(Some((claim, row, job)))
    })?;
    let Some((claim, row, job)) = claimed else {
        return Ok(());
    };
    let folder = folder(&job.token, Path::new(&job.output)).map_err(|error| error.to_string())?;
    let written = vault
        .write(|db| rewrite_state(db, *row, RenderJobState::Queued, true, now))
        .map_err(|error| error.to_string())?;
    if !written {
        return Err("The render job changed before its queue state could be reset".to_owned());
    }
    drop(folder);
    drop(claim);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::result_folder;
    use std::{fs, path::Path};

    #[test]
    fn the_folder_of_a_result_is_the_folder_itself_or_its_parent() {
        let root = tempfile::tempdir().expect("folder");
        let root = root.path();
        let file = root.join("still.png");
        fs::write(&file, b"x").expect("a file");
        for (path, expected) in [
            (root.to_path_buf(), root),
            (file, root),
            (root.join("gone.png"), root),
            (Path::new("").to_path_buf(), Path::new("")),
        ] {
            assert_eq!(result_folder(&path), expected, "{}", path.display());
        }
    }
}
