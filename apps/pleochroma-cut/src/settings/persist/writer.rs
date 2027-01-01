//! The writer thread: what it saves, in which order, and what it tells.

use super::{
    AcceptReply, Barrier, Mailbox, Pending, RecoveryReply, RemoteReply, Request, SaveNews, SettingsWriteError,
    Snapshot,
};
use crate::gui::background::guarded;
use crate::settings::{
    model::{RemoteEndpoint, SettingsFile},
    store::{
        self, HeldRecord, RecoveryBackup, RemoteSave, Saved, SettingsLoadOutcome,
        SettingsRecoveryError,
    },
};
use std::{
    collections::BTreeSet,
    io,
    path::{Path, PathBuf},
    sync::{PoisonError, mpsc},
    time::{Duration, Instant},
};
use tracing::warn;

/// How long the writer waits before it tries a failed save again: after the first failure, the
/// second, and every later one.
const RETRY_DELAYS: [Duration; 3] = [
    Duration::from_secs(2),
    Duration::from_secs(10),
    Duration::from_secs(60),
];

/// The failures of the disk in a row: how long to wait, and whether the user heard of them.
struct Retry {
    delays: [Duration; 3],
    failures: usize,
    told: bool,
}

impl Retry {
    const fn new() -> Self {
        Self {
            delays: RETRY_DELAYS,
            failures: 0,
            told: false,
        }
    }

    /// Counts a failure and returns the delay before the next attempt and whether to tell the
    /// user. `heard` says that the caller gets the error itself.
    fn failed(&mut self, heard: bool) -> (Duration, bool) {
        self.failures = self.failures.saturating_add(1);
        let delay = self.delays[self.failures.min(self.delays.len()) - 1];
        let tell = self.failures >= self.delays.len() && !heard && !self.told;
        self.told |= tell;
        (delay, tell)
    }

    /// A save reached the disk: the count starts again.
    const fn landed(&mut self) {
        self.failures = 0;
        self.told = false;
    }
}

/// What a save of the coordinator ended with.
enum RemoteStored {
    /// The coordinator of this window is in the file.
    Ours,
    /// The file holds another one, which this window has to take over.
    Theirs(Option<RemoteEndpoint>),
}

pub(super) struct Worker {
    // Advance only to the local snapshot that committed. Imported values never become
    // edits by this session, whose controls may still hold the previous values.
    base: SettingsFile,
    writable: bool,
    /// A file that cannot be read stands in the way.
    blocked: bool,
    /// The window was told that a decision is needed.
    asked: bool,
    retry: Retry,
    /// When a failed save is tried again.
    retry_at: Option<Instant>,
    /// The records the last save held back.
    held: Vec<HeldRecord>,
    /// The sentences of the held records that were told.
    told: BTreeSet<String>,
    /// What still has to be told.
    news: Vec<SaveNews>,
}

impl Worker {
    pub(super) const fn new(base: SettingsFile, outcome: &SettingsLoadOutcome) -> Self {
        Self {
            base,
            writable: outcome.permits_writes(),
            blocked: false,
            asked: false,
            retry: Retry::new(),
            retry_at: None,
            held: Vec::new(),
            told: BTreeSet::new(),
            news: Vec::new(),
        }
    }

    fn commit(&mut self, path: &Path, snapshot: Snapshot) -> Result<(), SettingsWriteError> {
        let settings = snapshot.into_disk();
        let answer = store::commit(path, &self.base, &settings, self.writable);
        self.note_decision(&answer);
        self.after_commit(&settings, answer?);
        Ok(())
    }

    fn commit_remote(
        &mut self,
        path: &Path,
        mut snapshot: Snapshot,
        endpoint: Option<&RemoteEndpoint>,
    ) -> Result<RemoteStored, SettingsWriteError> {
        snapshot.settings.settings.remote = endpoint.cloned();
        let settings = snapshot.into_disk();
        if settings.settings.remote.as_ref() != endpoint {
            return Err(SettingsWriteError::Io(io::Error::other(
                "The coordinator's settings hold a value that cannot be saved.",
            )));
        }
        let answer = match store::commit_remote(path, &self.base, &settings, self.writable) {
            Ok(RemoteSave::Stored(saved)) => Ok(saved),
            Ok(RemoteSave::Elsewhere(other)) => {
                // Only the coordinator moves on, so every other unsaved change is still one.
                self.base.settings.remote.clone_from(&other);
                return Ok(RemoteStored::Theirs(other));
            }
            Err(error) => Err(error),
        };
        self.note_decision(&answer);
        self.after_commit(&settings, answer?);
        Ok(RemoteStored::Ours)
    }

    /// Follows whether a file that cannot be read stands in the way, and asks the window once
    /// for a decision. `answer` is what the store said about a save.
    fn note_decision(&mut self, answer: &Result<Option<Saved>, SettingsWriteError>) {
        match answer {
            Err(SettingsWriteError::RecoveryRequired) => {
                self.blocked = true;
                if !self.asked {
                    self.asked = true;
                    self.news.push(SaveNews::NeedsRecovery);
                }
            }
            Ok(Some(_)) => {
                if self.blocked {
                    self.news.push(SaveNews::Resumed);
                }
                self.blocked = false;
                self.asked = false;
            }
            // The file was not looked at; the next refused change asks again.
            Ok(None) => self.asked = false,
            Err(_) => {}
        }
    }

    /// Advances the base to what was saved. `None`: there was nothing to save.
    fn after_commit(&mut self, settings: &SettingsFile, saved: Option<Saved>) {
        let Some(saved) = saved else {
            self.held.clear();
            self.told.clear();
            return;
        };
        self.note_saved(&saved);
        self.base = store::base_after(&self.base, settings, &saved.held);
        self.held = saved.held;
    }

    /// Collects what has to be told of a save; a held record is told once while it is held.
    fn note_saved(&mut self, saved: &Saved) {
        self.news
            .extend(saved.kept.iter().cloned().map(SaveNews::NotAsAsked));
        let sentences: BTreeSet<String> = saved.held.iter().map(HeldRecord::sentence).collect();
        self.news.extend(
            sentences
                .difference(&self.told)
                .cloned()
                .map(SaveNews::NotAsAsked),
        );
        self.told = sentences;
    }

    /// The answer of a flush that ran while records are held back.
    fn not_saved(&self) -> Result<(), SettingsWriteError> {
        if self.held.is_empty() {
            Ok(())
        } else {
            Err(SettingsWriteError::NotSaved(
                self.held.iter().map(HeldRecord::sentence).collect(),
            ))
        }
    }

    fn recover(
        &mut self,
        path: &Path,
        snapshot: Snapshot,
        backup: RecoveryBackup,
    ) -> Result<PathBuf, SettingsRecoveryError> {
        if self.writable && !self.blocked {
            return Err(SettingsRecoveryError::Backup(io::Error::other(
                "Saving is already enabled.",
            )));
        }
        let settings = snapshot.into_disk();
        let backup_path = store::save_after_recovery(path, &settings, backup)?;
        self.base = settings;
        self.writable = true;
        self.blocked = false;
        self.asked = false;
        // This window's settings are in the file whole, a held record included.
        self.held.clear();
        self.told.clear();
        Ok(backup_path)
    }

    /// The bookkeeping after a piece of work. `None`: no attempt to save. `heard`: the caller
    /// gets the error itself. Returns whether to tell the user of the failure.
    fn settle(
        &mut self,
        end: Option<Result<(), &SettingsWriteError>>,
        heard: bool,
        closing: bool,
        now: Instant,
    ) -> bool {
        match end {
            None => false,
            // Everything but a held record was saved.
            Some(Ok(()) | Err(SettingsWriteError::NotSaved(_))) => {
                self.retry.landed();
                self.retry_at = None;
                false
            }
            Some(Err(SettingsWriteError::Io(_))) => {
                let (delay, tell) = self.retry.failed(heard);
                self.retry_at = (!closing).then(|| now + delay);
                tell
            }
            // A decision is not waited for on a clock.
            Some(Err(_)) => {
                self.retry_at = None;
                false
            }
        }
    }

    /// Tells what the last save collected.
    fn tell_news(&mut self, mailbox: &Mailbox) {
        for news in std::mem::take(&mut self.news) {
            tell(mailbox, news);
        }
    }

    /// The debounced save, or its repeat.
    fn save_in_background(&mut self, path: &Path, mailbox: &Mailbox, snapshot: Snapshot) {
        let result = guarded_save(|| self.commit(path, snapshot));
        if let Err(error) = &result {
            warn!("Failed to save settings to {}: {error}", path.display());
        }
        let closing = mailbox.lock().shutdown.closing;
        let end = Some(result.as_ref().map(|&()| ()));
        let told = self.settle(end, false, closing, Instant::now());
        if let Some(error) = result.err().filter(|_| told) {
            let sentence = format!(
                "Settings could not be saved to {}: {error}",
                path.display()
            );
            tell(mailbox, SaveNews::Failed(sentence));
        }
        self.tell_news(mailbox);
    }

    /// A coordinator transaction. Returns whether this window's snapshot is now saved.
    fn save_remote(
        &mut self,
        path: &Path,
        mailbox: &Mailbox,
        snapshot: Snapshot,
        endpoint: Option<&RemoteEndpoint>,
        reply: RemoteReply,
    ) -> bool {
        let stored = guarded_save(|| self.commit_remote(path, snapshot, endpoint));
        let mut saved = false;
        let result = match stored {
            Ok(RemoteStored::Ours) => {
                saved = true;
                Ok(activate_remote(mailbox, endpoint))
            }
            Ok(RemoteStored::Theirs(other)) => {
                activate_remote(mailbox, other.as_ref());
                Err(SettingsWriteError::Conflict)
            }
            Err(error) => Err(error),
        };
        let closing = {
            let mut pending = mailbox.lock();
            pending.remote_committing = false;
            pending.shutdown.closing
        };
        self.settle(end_of_remote(&result), true, closing, Instant::now());
        self.tell_news(mailbox);
        let _ = guarded("settings writer", || reply.resolve(result));
        saved
    }

    /// A save somebody waits for.
    fn save_flush(
        &mut self,
        path: &Path,
        mailbox: &Mailbox,
        snapshot: Snapshot,
        ack: &mpsc::Sender<Result<(), SettingsWriteError>>,
    ) {
        let result = guarded_save(|| self.commit(path, snapshot));
        let closing = mailbox.lock().shutdown.closing;
        let end = Some(result.as_ref().map(|&()| ()));
        self.settle(end, true, closing, Instant::now());
        self.tell_news(mailbox);
        let _ = ack.send(result.and_then(|()| self.not_saved()));
    }

    /// Writes the adjusted values into the file. No attempt to save: what the writer keeps
    /// of the session stays.
    fn accept_corrections(&self, path: &Path, reply: AcceptReply) {
        let result = guarded_save(|| store::accept_corrections(path, self.writable));
        let _ = guarded("settings writer", || reply.resolve(result));
    }

    /// The backup and first save the user decided on. Returns whether the snapshot is saved.
    fn save_recovery(
        &mut self,
        path: &Path,
        mailbox: &Mailbox,
        snapshot: Snapshot,
        backup: RecoveryBackup,
        on_done: RecoveryReply,
    ) -> bool {
        let result = guarded("settings writer", || self.recover(path, snapshot, backup))
            .unwrap_or_else(|text| Err(SettingsRecoveryError::Backup(io::Error::other(text))));
        let closing = mailbox.lock().shutdown.closing;
        self.settle(end_of_recovery(&result), true, closing, Instant::now());
        let saved = result.is_ok();
        self.tell_news(mailbox);
        let _ = guarded("settings writer", || on_done.resolve(result));
        saved
    }
}

/// Runs a save; a panic in it is a failure of the disk, so it is answered, repeated and told
/// like one.
fn guarded_save<T>(
    work: impl FnOnce() -> Result<T, SettingsWriteError>,
) -> Result<T, SettingsWriteError> {
    guarded("settings writer", work)
        .unwrap_or_else(|text| Err(SettingsWriteError::Io(io::Error::other(text))))
}

/// Tells the window `news`; a panic of the handler is only logged.
fn tell(mailbox: &Mailbox, news: SaveNews) {
    let _ = guarded("settings writer", || mailbox.tell(news));
}

/// What a coordinator transaction means for the repeats. A refusal because another window
/// changed the coordinator is no attempt to save.
const fn end_of_remote(
    result: &Result<u64, SettingsWriteError>,
) -> Option<Result<(), &SettingsWriteError>> {
    match result {
        Ok(_) => Some(Ok(())),
        Err(SettingsWriteError::Conflict) => None,
        Err(error) => Some(Err(error)),
    }
}

/// What a recovery means for the repeats. A failed one leaves saving paused, which the notice
/// says, so it is not repeated.
const fn end_of_recovery(
    result: &Result<PathBuf, SettingsRecoveryError>,
) -> Option<Result<(), &SettingsWriteError>> {
    match result {
        Ok(_) => Some(Ok(())),
        Err(_) => None,
    }
}

pub(super) enum Work {
    Barrier(Request),
    Commit(u64, Snapshot),
}

/// What the writer does next.
#[derive(Debug, PartialEq, Eq)]
enum Next {
    Stop,
    Barrier,
    Commit,
    WaitFor(Duration),
    Wait,
}

/// Decides what comes next. `retry_at` is when a failed save is tried again; a newer change
/// sets its own time.
fn next(pending: &Pending, attempted: u64, retry_at: Option<Instant>, now: Instant) -> Next {
    if pending.shutdown.abandon {
        return Next::Stop;
    }
    if !pending.barriers.is_empty() {
        return Next::Barrier;
    }
    let at = if pending.revision > attempted {
        Some(pending.due)
    } else {
        retry_at
    };
    match at {
        None if pending.shutdown.closing => Next::Stop,
        None => Next::Wait,
        Some(at) if pending.shutdown.closing || at <= now => Next::Commit,
        Some(at) => Next::WaitFor(at - now),
    }
}

pub(super) fn next_work(
    mailbox: &Mailbox,
    attempted: u64,
    retry_at: Option<Instant>,
) -> Option<Work> {
    let mut pending = mailbox.lock();
    loop {
        match next(&pending, attempted, retry_at, Instant::now()) {
            Next::Stop => return None,
            Next::Barrier => return pending.barriers.pop_front().map(Work::Barrier),
            Next::Commit => return Some(Work::Commit(pending.revision, pending.latest.clone())),
            Next::WaitFor(wait) => {
                pending = mailbox
                    .wake
                    .wait_timeout(pending, wait)
                    .unwrap_or_else(PoisonError::into_inner)
                    .0;
            }
            Next::Wait => {
                pending = mailbox
                    .wake
                    .wait(pending)
                    .unwrap_or_else(PoisonError::into_inner);
            }
        }
    }
}

pub(super) fn publish_endpoint_route(
    old: Option<&RemoteEndpoint>,
    next: Option<&RemoteEndpoint>,
) {
    use crate::bridge::remote::route;
    if let Some(old) = old
        && next.is_none_or(|next| old.connection.cert_dir != next.connection.cert_dir)
    {
        route::remove(&old.connection.cert_dir);
    }
    if let Some(next) = next {
        route::publish(
            &next.connection.cert_dir,
            &next.endpoint_addresses(),
            next.fixed_name,
        );
    }
}

fn activate_remote(mailbox: &Mailbox, endpoint: Option<&RemoteEndpoint>) -> u64 {
    let mut pending = mailbox.lock();
    let old = pending.latest.settings.settings.remote.as_ref();
    publish_endpoint_route(old, endpoint);
    crate::bridge::export_thread::forget_final_picture_refusals(
        old.map(|worker| &worker.connection),
        endpoint.map(|worker| &worker.connection),
    );
    pending.remote_revision += 1;
    pending.latest.settings.settings.remote = endpoint.cloned();
    // These barriers were enqueued after SetRemote but their snapshots still
    // held the old endpoint. Their unrelated changes retain their original order.
    for request in &mut pending.barriers {
        request.snapshot.settings.settings.remote = endpoint.cloned();
    }
    pending.remote_revision
}

pub(super) fn worker_loop(path: &Path, mailbox: &Mailbox, mut worker: Worker) {
    let mut attempted = 0;
    while let Some(work) = next_work(mailbox, attempted, worker.retry_at) {
        match work {
            Work::Barrier(Request {
                barrier: Barrier::AcceptCorrections(reply),
                ..
            }) => worker.accept_corrections(path, reply),
            Work::Commit(revision, snapshot) => {
                attempted = revision;
                worker.save_in_background(path, mailbox, snapshot);
            }
            Work::Barrier(Request {
                revision,
                snapshot,
                barrier: Barrier::SetRemote(endpoint, reply),
            }) => {
                if worker.save_remote(path, mailbox, snapshot, endpoint.as_ref(), reply) {
                    attempted = revision;
                }
            }
            Work::Barrier(Request {
                revision,
                snapshot,
                barrier: Barrier::Flush(ack),
            }) => {
                attempted = revision;
                worker.save_flush(path, mailbox, snapshot, &ack);
            }
            Work::Barrier(Request {
                revision,
                snapshot,
                barrier: Barrier::Recover(backup, on_done),
            }) => {
                if worker.save_recovery(path, mailbox, snapshot, backup, on_done) {
                    attempted = revision;
                }
            }
        }
    }
}


#[cfg(test)]
mod tests;
