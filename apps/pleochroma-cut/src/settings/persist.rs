//! Debounces settings writes on a worker thread. The worker merges only changes
//! since the last successful local commit with the latest settings on disk.

pub use super::store::SettingsWriteError;
use super::{
    model::{RemoteEndpoint, SettingsFile},
    store::{self, RecoveryBackup, SettingsLoadOutcome, SettingsRecoveryError},
};
use crate::gui::thread_start::start_thread;
#[cfg(any(test, feature = "ui-harness"))]
use std::path::Path;
use std::{
    cell::RefCell,
    collections::VecDeque,
    io,
    path::PathBuf,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak, mpsc},
    time::{Duration, Instant},
};
use tracing::warn;

mod writer;

use writer::{Worker, publish_endpoint_route, worker_loop};
#[cfg(test)]
use writer::next_work;

const DEBOUNCE: Duration = Duration::from_millis(600);
const FLUSH_WAIT: Duration = Duration::from_secs(3);
const MAX_BARRIERS: usize = 8;

type RecoveryResult = Box<dyn FnOnce(Result<PathBuf, SettingsRecoveryError>) + Send>;

struct RecoveryReply(Option<RecoveryResult>);

impl RecoveryReply {
    fn resolve(mut self, result: Result<PathBuf, SettingsRecoveryError>) {
        if let Some(callback) = self.0.take() {
            callback(result);
        }
    }
}

impl Drop for RecoveryReply {
    fn drop(&mut self) {
        if let Some(callback) = self.0.take() {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                callback(Err(recovery_transport_error(
                    SettingsWriteError::WriterDisconnected,
                )));
            }));
        }
    }
}

fn recovery_transport_error(error: SettingsWriteError) -> SettingsRecoveryError {
    let kind = match error {
        SettingsWriteError::WriterBusy => io::ErrorKind::WouldBlock,
        _ => io::ErrorKind::BrokenPipe,
    };
    SettingsRecoveryError::Backup(io::Error::new(kind, error))
}

type RemoteResult = Box<dyn FnOnce(Result<u64, SettingsWriteError>) + Send>;

struct RemoteReply(Option<RemoteResult>);

impl RemoteReply {
    fn resolve(mut self, result: Result<u64, SettingsWriteError>) {
        if let Some(callback) = self.0.take() {
            callback(result);
        }
    }
}

impl Drop for RemoteReply {
    fn drop(&mut self) {
        if let Some(callback) = self.0.take() {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                callback(Err(SettingsWriteError::WriterDisconnected));
            }));
        }
    }
}

type AcceptResult = Box<dyn FnOnce(Result<(), SettingsWriteError>) + Send>;

struct AcceptReply(Option<AcceptResult>);

impl AcceptReply {
    fn resolve(mut self, result: Result<(), SettingsWriteError>) {
        if let Some(callback) = self.0.take() {
            callback(result);
        }
    }
}

impl Drop for AcceptReply {
    fn drop(&mut self) {
        if let Some(callback) = self.0.take() {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                callback(Err(SettingsWriteError::WriterDisconnected));
            }));
        }
    }
}

enum Barrier {
    AcceptCorrections(AcceptReply),
    SetRemote(Option<RemoteEndpoint>, RemoteReply),
    Flush(mpsc::Sender<Result<(), SettingsWriteError>>),
    Recover(RecoveryBackup, RecoveryReply),
}

struct Request {
    revision: u64,
    snapshot: Snapshot,
    barrier: Barrier,
}

/// Why the writer stops: `closing` takes no further changes, `abandon` also drops the work
/// still queued.
struct Shutdown {
    closing: bool,
    abandon: bool,
}

/// A barrier the mailbox refused, with the reason; boxed so the `Err` stays small.
type Refused = Box<(SettingsWriteError, Barrier)>;

struct Pending {
    latest: Snapshot,
    revision: u64,
    remote_revision: u64,
    remote_committing: bool,
    due: Instant,
    barriers: VecDeque<Request>,
    shutdown: Shutdown,
    alive: bool,
}

impl Pending {
    fn new(initial: SettingsFile) -> Self {
        Self {
            latest: Snapshot::from_settings(initial),
            revision: 0,
            remote_revision: 0,
            remote_committing: false,
            due: Instant::now(),
            barriers: VecDeque::new(),
            shutdown: Shutdown {
                closing: false,
                abandon: false,
            },
            alive: true,
        }
    }

    fn changed(&mut self) {
        self.revision += 1;
        self.due = Instant::now() + DEBOUNCE;
    }

    fn enqueue(&mut self, barrier: Barrier) -> Result<(), Refused> {
        if !self.alive || self.shutdown.closing {
            return Err(Box::new((SettingsWriteError::WriterDisconnected, barrier)));
        }
        if self.barriers.len() == MAX_BARRIERS {
            return Err(Box::new((SettingsWriteError::WriterBusy, barrier)));
        }
        self.barriers.push_back(Request {
            revision: self.revision,
            snapshot: self.latest.clone(),
            barrier,
        });
        Ok(())
    }
}

/// What the writer tells about a save.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveNews {
    /// A debounced save failed.
    Failed(String),
    /// The save ran but did not do all it was asked.
    NotAsAsked(String),
    /// The settings file cannot be read, so the user has to decide before saving goes on.
    NeedsRecovery,
    /// The file that asked for a decision can be saved again.
    Resumed,
    /// The writer thread ended although nobody closed it: nothing is saved any more.
    Stopped,
}

/// Called on the writer thread with what a save has to tell.
type NewsHandler = Arc<dyn Fn(SaveNews) + Send + Sync>;

struct Mailbox {
    pending: Mutex<Pending>,
    wake: Condvar,
    on_news: Mutex<Option<NewsHandler>>,
}

impl Mailbox {
    fn new(initial: SettingsFile) -> Self {
        Self {
            pending: Mutex::new(Pending::new(initial)),
            wake: Condvar::new(),
            on_news: Mutex::new(None),
        }
    }

    /// Passes `news` to the news handler, if one is set. The handler runs outside every lock of
    /// the mailbox.
    fn tell(&self, news: SaveNews) {
        let handler = self
            .on_news
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(handler) = handler {
            handler(news);
        }
    }

    fn lock(&self) -> MutexGuard<'_, Pending> {
        self.pending.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn close(&self) {
        self.lock().shutdown.closing = true;
        self.wake.notify_one();
    }
}

struct WorkerLifetime(Arc<Mailbox>);

struct WorkerTask {
    path: PathBuf,
    worker: Worker,
    lifetime: WorkerLifetime,
}

impl WorkerTask {
    fn run(self) {
        worker_loop(&self.path, &self.lifetime.0, self.worker);
    }
}

impl Drop for WorkerLifetime {
    fn drop(&mut self) {
        let (abandoned, closing) = {
            let mut pending = self.0.lock();
            pending.alive = false;
            let closing = pending.shutdown.closing;
            (std::mem::take(&mut pending.barriers), closing)
        };
        drop(abandoned);
        if !closing {
            // This may run while the thread unwinds; a second panic would end the program.
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                self.0.tell(SaveNews::Stopped);
            }));
        }
    }
}

thread_local! {
    static INSTALLED: RefCell<Weak<SettingsPersister>> = const { RefCell::new(Weak::new()) };
}

/// Rewrites session-only settings on the way to disk. The remote endpoint is already durable
/// and follows its own transaction.
pub type DiskOverride = Arc<dyn Fn(&mut SettingsFile) + Send + Sync>;

#[derive(Clone)]
struct Snapshot {
    settings: SettingsFile,
    disk_override: Option<DiskOverride>,
}

impl Snapshot {
    fn into_disk(mut self) -> SettingsFile {
        if let Some(rewrite) = self.disk_override {
            let remote = self.settings.settings.remote.clone();
            rewrite(&mut self.settings);
            self.settings.settings.remote = remote;
        }
        let corrections = super::model::normalization::normalize(&mut self.settings);
        if !corrections.names().is_empty() {
            warn!(
                "Corrected settings before saving: {}",
                corrections.names().join(", ")
            );
        }
        self.settings
    }

    fn from_settings(settings: SettingsFile) -> Self {
        Self {
            settings,
            disk_override: None,
        }
    }
}

/// The sole owner of the writer. Shared clients hold an `Arc<Self>`.
pub struct SettingsPersister {
    mailbox: Arc<Mailbox>,
    /// Whether the endpoint at the start is what the settings file holds.
    remote_from_file: bool,
    /// Whether this session began with a file it could save into.
    began_writable: bool,
}

impl SettingsPersister {
    /// Loads the initial snapshot and seeds the worker's write permission from the same result.
    pub(crate) fn load_for_session(
        path: PathBuf,
    ) -> io::Result<(
        Self,
        SettingsLoadOutcome,
        super::model::normalization::Corrections,
    )> {
        let (initial, outcome, corrections) = store::load_for_session(&path);
        let mut persister = Self::spawn_with_access(path, initial, &outcome)?;
        persister.remote_from_file = matches!(outcome, SettingsLoadOutcome::Loaded)
            && !corrections
                .names()
                .iter()
                .any(|name| name == "settings.remote" || name.starts_with("settings.remote."));
        Ok((persister, outcome, corrections))
    }

    /// Whether the saved endpoint was read cleanly at the start. Defaults, and an endpoint
    /// that had to be corrected, do not say which certificate folder the file names.
    pub(crate) const fn remote_was_read(&self) -> bool {
        self.remote_from_file
    }

    #[cfg(test)]
    pub(crate) fn load(path: PathBuf) -> io::Result<(Self, SettingsLoadOutcome)> {
        let (persister, outcome, _) = Self::load_for_session(path)?;
        Ok((persister, outcome))
    }

    #[cfg(test)]
    #[must_use]
    pub fn spawn(path: PathBuf, initial: SettingsFile) -> Self {
        Self::spawn_with_access(path, initial, &SettingsLoadOutcome::New)
            .expect("test settings writer starts")
    }

    /// [`Self::spawn`] whose writer thread says on `ended` that it has ended.
    #[cfg(test)]
    pub(crate) fn spawn_reporting(
        path: PathBuf,
        initial: SettingsFile,
        ended: mpsc::Sender<()>,
    ) -> Self {
        Self::start(path, initial, &SettingsLoadOutcome::New, |worker| {
            start_thread("settings-writer", move || {
                worker.run();
                let _ = ended.send(());
            })?;
            Ok(())
        })
        .expect("test settings writer starts")
    }

    fn spawn_with_access(
        path: PathBuf,
        initial: SettingsFile,
        outcome: &SettingsLoadOutcome,
    ) -> io::Result<Self> {
        Self::start(path, initial, outcome, |worker| {
            start_thread("settings-writer", move || worker.run())?;
            Ok(())
        })
    }

    fn start(
        path: PathBuf,
        initial: SettingsFile,
        outcome: &SettingsLoadOutcome,
        launch: impl FnOnce(WorkerTask) -> io::Result<()>,
    ) -> io::Result<Self> {
        let worker = Worker::new(initial.clone(), outcome);
        let endpoint = initial.settings.remote.clone();
        let mailbox = Arc::new(Mailbox::new(initial));
        let lifetime = WorkerLifetime(Arc::clone(&mailbox));
        launch(WorkerTask {
            path,
            worker,
            lifetime,
        })?;
        publish_endpoint_route(None, endpoint.as_ref());
        Ok(Self {
            mailbox,
            remote_from_file: false,
            began_writable: outcome.permits_writes(),
        })
    }

    /// Applies a settings change synchronously and schedules a debounced commit.
    pub fn update(&self, f: impl FnOnce(&mut SettingsFile)) {
        let mut pending = self.mailbox.lock();
        if pending.shutdown.closing {
            return;
        }
        f(&mut pending.latest.settings);
        pending.changed();
        drop(pending);
        self.mailbox.wake.notify_one();
    }

    /// Pins values that are on loan, so changes in the controls remain session-only.
    pub fn set_disk_override(&self, rewrite: Option<DiskOverride>) {
        let mut pending = self.mailbox.lock();
        if pending.shutdown.closing {
            return;
        }
        pending.latest.disk_override = rewrite;
        pending.changed();
        drop(pending);
        self.mailbox.wake.notify_one();
    }

    /// Sets who is told about saves that failed or did not do all they were asked, so it
    /// reaches the user and not only the log. The handler runs on the writer thread.
    pub fn set_news_handler(&self, handler: impl Fn(SaveNews) + Send + Sync + 'static) {
        *self
            .mailbox
            .on_news
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(handler));
    }

    /// Reads one value of the current in-memory settings without copying the rest.
    ///
    /// `read` runs under the persister's lock: it must only take values out, never call the
    /// persister again.
    #[must_use]
    pub fn read<R>(&self, read: impl FnOnce(&SettingsFile) -> R) -> R {
        read(&self.mailbox.lock().latest.settings)
    }

    /// A copy of the current in-memory settings, including any values on loan.
    #[must_use]
    pub fn snapshot(&self) -> SettingsFile {
        self.read(SettingsFile::clone)
    }

    /// The active endpoint and its session revision are read under a single lock.
    #[must_use]
    pub(crate) fn remote_snapshot(&self) -> (u64, Option<RemoteEndpoint>) {
        let pending = self.mailbox.lock();
        (
            pending.remote_revision,
            pending.latest.settings.settings.remote.clone(),
        )
    }

    pub(crate) fn remote_revision(&self) -> u64 {
        self.mailbox.lock().remote_revision
    }

    /// Enqueue one endpoint transaction on the settings writer. The active endpoint
    /// stays in place until the writer confirms the replacement on disk.
    pub(crate) fn commit_remote(
        &self,
        expected_revision: u64,
        endpoint: Option<RemoteEndpoint>,
        complete: impl FnOnce(Result<u64, SettingsWriteError>) + Send + 'static,
    ) {
        let reply = RemoteReply(Some(Box::new(complete)));
        let barrier = Barrier::SetRemote(endpoint, reply);
        let result = {
            let mut pending = self.mailbox.lock();
            if pending.remote_revision != expected_revision {
                Err(Box::new((
                    SettingsWriteError::Conflict,
                    barrier,
                )))
            } else if pending.remote_committing {
                Err(Box::new((SettingsWriteError::WriterBusy, barrier)))
            } else {
                pending
                    .enqueue(barrier)
                    .map(|()| pending.remote_committing = true)
            }
        };
        match result {
            Ok(()) => self.mailbox.wake.notify_one(),
            Err(refused) => match *refused {
                (error, Barrier::SetRemote(_, reply)) => reply.resolve(Err(error)),
                _ => unreachable!("only a SetRemote barrier was enqueued"),
            },
        }
    }

    /// Flushes pending settings and logs any failure.
    pub fn flush(&self) {
        if let Err(error) = self.try_flush() {
            warn!("Failed to save settings: {error}");
        }
    }

    /// Saves again after the user repaired the file: whether the changes are on disk, held
    /// records aside. A session that began paused stays paused. Blocks; not for the window
    /// thread.
    #[must_use]
    pub(crate) fn resume(&self) -> bool {
        self.began_writable
            && matches!(
                self.try_flush(),
                Ok(()) | Err(SettingsWriteError::NotSaved(_))
            )
    }

    /// Commits the revision at this barrier, returning the worker's actual result.
    pub(crate) fn try_flush(&self) -> Result<(), SettingsWriteError> {
        self.flush_with_timeout(FLUSH_WAIT)
    }

    /// Writes every change that still waits and returns the text of the settings file at `path`.
    ///
    /// # Errors
    ///
    /// The write or the read failed, as one sentence.
    #[cfg(any(test, feature = "ui-harness"))]
    pub(crate) fn flushed_text(&self, path: &Path) -> Result<String, String> {
        self.try_flush()
            .map_err(|error| format!("the settings could not be written: {error}"))?;
        std::fs::read_to_string(path)
            .map_err(|error| format!("cannot read {}: {error}", path.display()))
    }

    fn flush_with_timeout(&self, timeout: Duration) -> Result<(), SettingsWriteError> {
        let (ack, result) = mpsc::channel();
        self.enqueue(Barrier::Flush(ack))
            .map_err(|refused| refused.0)?;
        result.recv_timeout(timeout).map_err(|error| match error {
            mpsc::RecvTimeoutError::Disconnected => SettingsWriteError::WriterDisconnected,
            mpsc::RecvTimeoutError::Timeout => SettingsWriteError::WriterTimedOut,
        })?
    }

    fn enqueue(&self, barrier: Barrier) -> Result<(), Refused> {
        self.mailbox.lock().enqueue(barrier)?;
        self.mailbox.wake.notify_one();
        Ok(())
    }

    /// Verifies a backup and commits the snapshot on the worker before enabling regular writes.
    pub(crate) fn back_up_and_enable(
        &self,
        backup: RecoveryBackup,
        on_done: impl FnOnce(Result<PathBuf, SettingsRecoveryError>) + Send + 'static,
    ) {
        let reply = RecoveryReply(Some(Box::new(on_done)));
        if let Err(refused) = self.enqueue(Barrier::Recover(backup, reply))
            && let (error, Barrier::Recover(_, reply)) = *refused
        {
            reply.resolve(Err(recovery_transport_error(error)));
        }
    }

    /// Writes the values that were adjusted while the file was read into the file, on the
    /// worker. The session's own values do not change.
    pub(crate) fn accept_corrections(
        &self,
        on_done: impl FnOnce(Result<(), SettingsWriteError>) + Send + 'static,
    ) {
        let reply = AcceptReply(Some(Box::new(on_done)));
        if let Err(refused) = self.enqueue(Barrier::AcceptCorrections(reply))
            && let (error, Barrier::AcceptCorrections(reply)) = *refused
        {
            reply.resolve(Err(error));
        }
    }

    /// Stops scheduling future settings writes after an explicit exit decision.
    pub(crate) fn close_without_flushing(&self) {
        let abandoned = {
            let mut pending = self.mailbox.lock();
            pending.shutdown = Shutdown {
                closing: true,
                abandon: true,
            };
            std::mem::take(&mut pending.barriers)
        };
        drop(abandoned);
        self.mailbox.wake.notify_one();
    }

    /// Registers the application's persister with callbacks on this thread.
    pub fn install_for_this_thread(handle: &Arc<Self>) {
        INSTALLED.with(|slot| *slot.borrow_mut() = Arc::downgrade(handle));
    }

    /// The handle [`Self::install_for_this_thread`] registered on this thread, if it is still alive.
    #[must_use]
    pub fn installed_for_this_thread() -> Option<Arc<Self>> {
        INSTALLED.with(|slot| slot.borrow().upgrade())
    }
}

impl Drop for SettingsPersister {
    fn drop(&mut self) {
        self.mailbox.close();
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod failure_tests;

#[cfg(test)]
mod lighting_tests;

#[cfg(test)]
mod two_windows_tests;

#[cfg(test)]
mod document_tests;

#[cfg(test)]
mod mailbox_tests;
