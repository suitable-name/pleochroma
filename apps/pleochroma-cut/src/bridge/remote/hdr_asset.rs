//! HDR environment maps as protocol assets, viewer side.
//!
//! Every HDR map the viewer loads goes through [`load_hdr_file`]: it reads the file,
//! hashes the exact bytes (SHA-256, `pleochroma_net::messages::content_hash`), decodes
//! them with the one shared builder (`environment_from_hdr_bytes` in
//! `pleochroma::renderer::env_map`, the same function a render worker uses on the bytes it
//! is sent), and attaches an [`HdrAsset`] to the decoded map. From then on:
//!
//! - [`scene_environment`] names the map in an outgoing `SceneState` by hash;
//! - when a server answers a request with `NEED_ASSET`, the connection thread finds the
//!   asset by hash ([`asset_by_hash`]) and sends its bytes ([`HdrAsset::upload_bytes`]):
//!   kept in memory up to [`KEEP_IN_MEMORY_MAX`], otherwise re-read from the file and
//!   re-verified -- a file that changed since it was loaded fails the request clearly
//!   rather than sending a different map under the old hash.
//!
//! A decoded map carries its asset, so the render context, scene snapshots and export paths
//! pass the plain `Arc<EnvironmentMap>`, and the source bytes live exactly as long as somebody
//! holds the map.
//!
//! One file with one content is one map: a load finds the map somebody holds, and two loads of
//! one file at the same time decode it once.

use crate::gui::thread_start::{refusal_sentence, start_thread};
use pleochroma::renderer::env_map::{EnvironmentMap, HdrLimits, environment_from_hdr_bytes};
use pleochroma_net::{
    messages::{ContentHash, MAX_ASSET_LEN, content_hash, hash_hex},
    scene::{HdrEnvironment, SceneEnvironment},
};
use std::{
    any::Any,
    collections::{BTreeSet, VecDeque},
    io::{ErrorKind, Read as _},
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak},
};
#[cfg(any(test, feature = "ui-harness"))]
use std::{
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// Files up to this size keep their bytes in memory for uploads (64 MiB); larger ones
/// are re-read (and re-verified) when a server asks.
pub const KEEP_IN_MEMORY_MAX: usize = 64 * 1024 * 1024;

/// The largest `.hdr` file that is read: the most the coordinator accepts ([`MAX_ASSET_LEN`]).
/// No usable map is refused by it: a picture within the decode limit has at most 44.7 million
/// texels, and a file stores 4 bytes per texel plus about one percent.
const MAX_HDR_FILE_BYTES: u64 = MAX_ASSET_LEN as u64;

/// One loaded HDR map's identity as an asset: its hash, size and where its bytes are.
#[derive(Debug)]
pub struct HdrAsset {
    content_hash: ContentHash,
    width: u32,
    height: u32,
    path: PathBuf,
    /// The canonical file behind `path`, or `path` itself when it has none.
    file: PathBuf,
    len: usize,
    /// The file's bytes, in the buffer they were read into; `None` above
    /// [`KEEP_IN_MEMORY_MAX`].
    bytes: Option<Arc<Vec<u8>>>,
}

impl HdrAsset {
    /// The SHA-256 of the file's bytes.
    #[must_use]
    pub const fn content_hash(&self) -> &ContentHash {
        &self.content_hash
    }

    /// The file this map was loaded from.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The `SceneState` environment naming this map.
    #[must_use]
    pub const fn environment(&self) -> HdrEnvironment {
        HdrEnvironment {
            content_hash: self.content_hash,
            width: self.width,
            height: self.height,
        }
    }

    /// Whether the protocol can carry this map at all (`MAX_ASSET_LEN`).
    #[must_use]
    pub fn transferable(&self) -> bool {
        u32::try_from(self.len).is_ok_and(|len| len <= MAX_ASSET_LEN)
    }

    /// The exact bytes this asset was loaded from, for an `ASSET` upload: from memory,
    /// else re-read from the file and verified against the hash.
    ///
    /// # Errors
    ///
    /// A human-readable reason when the file cannot be read, or no longer has the
    /// content it was loaded with (edited or replaced since).
    pub fn upload_bytes(&self) -> Result<Arc<Vec<u8>>, String> {
        if let Some(bytes) = &self.bytes {
            return Ok(Arc::clone(bytes));
        }
        // Bounded like the first load: a file grown past the limit is refused before anything
        // is allocated for it.
        let (bytes, _) = read_snapshot(&self.path)?;
        if content_hash(&bytes) != self.content_hash {
            return Err(format!(
                "The HDR map {} changed since it was loaded. Load it again to render with the \
                 coordinator.",
                self.path.display()
            ));
        }
        Ok(Arc::new(bytes))
    }
}

/// Whose map a request loads. In each use only the newest request counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapUse {
    /// The Lighting tab and the saved lightings: the map the cutter chose for the picture.
    Choice,
    /// The view of a render job: the job's own map, or one picked while the view shows.
    JobView,
    /// The check of a map located for Edit Render Job.
    JobCheck,
    /// The map of the last session, once at the start.
    Start,
}

/// Called with `true` to do the work, with `false` when a newer request took its place.
type HdrWork = Box<dyn FnOnce(bool) + Send>;

/// What a replaced request is answered with; no reader shows it, each asks first whether its
/// request is still the newest.
const REPLACED: &str = "A newer map was asked for.";

static WORKER: HdrQueue = HdrQueue::new();

#[cfg(any(test, feature = "ui-harness"))]
const QUEUE_CLOSED: &str = "The HDR decoder is shutting down.";
#[cfg(any(test, feature = "ui-harness"))]
const DRAIN_TIMED_OUT: &str = "The HDR decoder did not finish its accepted work during shutdown.";
#[cfg(any(test, feature = "ui-harness"))]
const WORKER_PANICKED: &str = "The HDR decoder thread panicked during the profile lifetime.";
#[cfg(any(test, feature = "ui-harness"))]
const WORKER_NOT_DRAINED: &str = "The previous HDR decoder has not been drained.";
#[cfg(feature = "ui-harness")]
const HDR_DRAIN_LIMIT: Duration = Duration::from_mins(2);

/// Stops the current harness launch's decoder before the scenario reports shutdown.
#[cfg(feature = "ui-harness")]
pub fn stop_hdr_queue() -> Result<(), &'static str> {
    WORKER.shutdown(HDR_DRAIN_LIMIT)
}

/// Checks whether the retired queue allows a new launch or a profile wipe.
#[cfg(feature = "ui-harness")]
pub fn require_hdr_queue_drained() -> Result<(), &'static str> {
    WORKER.lock().drain.require_restartable()
}

/// Reopens a clean queue for a new harness launch, before any window work starts.
#[cfg(feature = "ui-harness")]
pub fn reopen_hdr_queue() -> Result<(), &'static str> {
    WORKER.reopen()
}

/// Makes final environment restoration safe, even after a reported shutdown failure.
#[cfg(feature = "ui-harness")]
pub fn finish_hdr_queue() -> Result<(), &'static str> {
    WORKER.drain(Admission::Final, HDR_DRAIN_LIMIT)
}

/// Runs HDR work serially on one thread, which starts with the first request.
///
/// The request of each use is answered once. Besides the running request, at most one waits for
/// each [`MapUse`]: a newer one takes its place.
///
/// For loads the cutter waits for: the Lighting tab, saved lightings, a job view, the start-up
/// reload. A picture that waits in a queue uses `render_export::preset_maps::decode_map`.
///
/// # Errors
///
/// The system refused the thread, as a sentence. Neither `work` nor `finish` runs then, and the
/// next request tries again.
pub fn queue_hdr_work<T: Send + 'static>(
    purpose: MapUse,
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
    finish: impl FnOnce(Result<T, String>) + Send + 'static,
) -> Result<(), String> {
    WORKER.submit(purpose, work, finish)
}

/// One worker thread and the requests that wait for it.
pub struct HdrQueue {
    waiting: Mutex<Waiting>,
    there: Condvar,
}

/// The requests in the order they run, and whether the thread was started.
struct Waiting {
    requests: VecDeque<(MapUse, HdrWork)>,
    runs: bool,
    #[cfg(any(test, feature = "ui-harness"))]
    drain: Drain,
}

#[cfg(any(test, feature = "ui-harness"))]
struct Drain {
    admission: Admission,
    worker: Option<JoinHandle<()>>,
    failure: Option<&'static str>,
    replacing: usize,
}

#[cfg(any(test, feature = "ui-harness"))]
#[derive(Clone, Copy, PartialEq, Eq)]
enum Admission {
    Open,
    Retired,
    Final,
}

#[cfg(any(test, feature = "ui-harness"))]
impl Drain {
    fn require_restartable(&self) -> Result<(), &'static str> {
        if let Some(problem) = self.failure {
            return Err(problem);
        }
        if self.admission == Admission::Final {
            return Err(QUEUE_CLOSED);
        }
        if self.worker.is_some() || self.replacing != 0 {
            return Err(WORKER_NOT_DRAINED);
        }
        Ok(())
    }
}

#[cfg(any(test, feature = "ui-harness"))]
struct ReplacementReply<'a>(&'a HdrQueue);

#[cfg(any(test, feature = "ui-harness"))]
impl Drop for ReplacementReply<'_> {
    fn drop(&mut self) {
        self.0.lock().drain.replacing -= 1;
        self.0.there.notify_all();
    }
}

impl HdrQueue {
    /// A queue without a thread.
    pub(crate) const fn new() -> Self {
        Self {
            waiting: Mutex::new(Waiting {
                requests: VecDeque::new(),
                runs: false,
                #[cfg(any(test, feature = "ui-harness"))]
                drain: Drain {
                    admission: Admission::Open,
                    worker: None,
                    failure: None,
                    replacing: 0,
                },
            }),
            there: Condvar::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Waiting> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Queues `work` in place of a waiting request of the same `purpose`, which is answered
    /// with [`REPLACED`] at once.
    pub(crate) fn submit<T: Send + 'static>(
        &'static self,
        purpose: MapUse,
        work: impl FnOnce() -> Result<T, String> + Send + 'static,
        finish: impl FnOnce(Result<T, String>) + Send + 'static,
    ) -> Result<(), String> {
        let request: HdrWork = Box::new(move |run| {
            let result = if run {
                catch_unwind(AssertUnwindSafe(work))
                    .unwrap_or_else(|_| Err("The HDR decoder stopped unexpectedly.".to_owned()))
            } else {
                Err(REPLACED.to_owned())
            };
            finish(result);
        });
        let replaced = {
            let mut waiting = self.lock();
            #[cfg(any(test, feature = "ui-harness"))]
            if waiting.drain.admission != Admission::Open {
                return Err(QUEUE_CLOSED.to_owned());
            }
            if !waiting.runs {
                let worker = start_thread("hdr-decode", move || self.serve()).map_err(|error| {
                    refusal_sentence("The HDR map could not be loaded", &error)
                })?;
                #[cfg(any(test, feature = "ui-harness"))]
                { waiting.drain.worker = Some(worker); }
                #[cfg(not(any(test, feature = "ui-harness")))]
                drop(worker);
                waiting.runs = true;
            }
            let same = waiting
                .requests
                .iter()
                .position(|(other, _)| *other == purpose);
            let replaced = same.and_then(|at| waiting.requests.remove(at));
            #[cfg(any(test, feature = "ui-harness"))]
            if replaced.is_some() {
                waiting.drain.replacing += 1;
            }
            waiting.requests.push_back((purpose, request));
            replaced
        };
        self.there.notify_one();
        if let Some((_, older)) = replaced {
            #[cfg(any(test, feature = "ui-harness"))]
            let _reply = ReplacementReply(self);
            older(false);
        }
        Ok(())
    }

    #[cfg(any(test, feature = "ui-harness"))]
    fn reopen(&self) -> Result<(), &'static str> {
        let mut waiting = self.lock();
        waiting.drain.require_restartable()?;
        waiting.runs = false;
        waiting.drain.admission = Admission::Open;
        drop(waiting);
        Ok(())
    }

    /// Closes admission and joins the decoder after its queue and replacement replies drain.
    #[cfg(any(test, feature = "ui-harness"))]
    fn shutdown(&self, timeout: Duration) -> Result<(), &'static str> {
        self.drain(Admission::Retired, timeout)
    }

    #[cfg(any(test, feature = "ui-harness"))]
    fn drain(&self, close: Admission, timeout: Duration) -> Result<(), &'static str> {
        let began = Instant::now();
        let mut waiting = self.lock();
        if waiting.drain.admission != Admission::Final {
            waiting.drain.admission = close;
        }
        self.there.notify_all();
        if close != Admission::Final && let Some(problem) = waiting.drain.failure {
            return Err(problem);
        }
        while waiting.drain.replacing != 0
            || waiting.drain.worker.as_ref().is_some_and(|worker| !worker.is_finished())
        {
            let time_left = timeout.saturating_sub(began.elapsed());
            if time_left.is_zero() {
                waiting.drain.failure.get_or_insert(DRAIN_TIMED_OUT);
                return Err(DRAIN_TIMED_OUT);
            }
            // A thread cannot send a notification after it exits. Recheck the join handle
            // periodically, or sooner when an outstanding replacement reply finishes.
            waiting = self.there.wait_timeout(waiting, time_left.min(Duration::from_millis(10)))
                .unwrap_or_else(PoisonError::into_inner).0;
        }
        // Only a finished handle is taken. Joining under the lock serializes repeat callers
        // without blocking the worker, which can no longer be using the queue.
        if let Some(worker) = waiting.drain.worker.take()
            && worker.join().is_err()
        {
            let already_reported = waiting.drain.failure.is_some();
            waiting.drain.failure.get_or_insert(WORKER_PANICKED);
            if close != Admission::Final || !already_reported {
                return Err(WORKER_PANICKED);
            }
        }
        drop(waiting);
        Ok(())
    }

    /// Runs requests serially. Only the harness can close the process queue.
    fn serve(&'static self) {
        loop {
            let next = self
                .there
                .wait_while(self.lock(), |waiting| {
                    #[cfg(any(test, feature = "ui-harness"))]
                    if waiting.drain.admission != Admission::Open {
                        return false;
                    }
                    waiting.requests.is_empty()
                })
                .unwrap_or_else(PoisonError::into_inner)
                .requests
                .pop_front();
            let Some((_, request)) = next else {
                return;
            };
            #[cfg(feature = "ui-harness")]
            crate::harness_support::wait_hdr_work_gate();
            if catch_unwind(AssertUnwindSafe(|| request(true))).is_err() {
                tracing::error!("HDR work panicked");
            }
        }
    }
}

/// The loaded maps, to find one by its hash. It owns nothing: the asset belongs to the map.
static REGISTRY: Mutex<Vec<Weak<EnvironmentMap>>> = Mutex::new(Vec::new());

/// Lets one load at a time work on a file; loads of other files go on beside it.
struct LoadTurns {
    busy: Mutex<BTreeSet<PathBuf>>,
    freed: Condvar,
}

impl LoadTurns {
    const fn new() -> Self {
        Self {
            busy: Mutex::new(BTreeSet::new()),
            freed: Condvar::new(),
        }
    }

    /// Waits until nobody loads `file`. Worker threads only.
    fn take(&self, file: PathBuf) -> LoadTurn<'_> {
        let busy = self.busy.lock().unwrap_or_else(PoisonError::into_inner);
        let mut busy = self
            .freed
            .wait_while(busy, |busy| busy.contains(&file))
            .unwrap_or_else(PoisonError::into_inner);
        busy.insert(file.clone());
        drop(busy);
        LoadTurn { turns: self, file }
    }
}

/// The turn on one file; its drop, also in a panic, wakes the loads that wait.
struct LoadTurn<'a> {
    turns: &'a LoadTurns,
    file: PathBuf,
}

impl Drop for LoadTurn<'_> {
    fn drop(&mut self) {
        self.turns
            .busy
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.file);
        self.turns.freed.notify_all();
    }
}

/// The files being loaded now.
static LOADING: LoadTurns = LoadTurns::new();

/// The maps somebody still holds. The registry is unlocked again when this returns.
fn alive_maps() -> Vec<Arc<EnvironmentMap>> {
    REGISTRY
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .filter_map(Weak::upgrade)
        .collect()
}

/// The map of exactly this content of `file`, when somebody still holds it.
fn held_map(file: &Path, hash: &ContentHash) -> Option<(Arc<EnvironmentMap>, Arc<HdrAsset>)> {
    alive_maps().into_iter().rev().find_map(|map| {
        let asset = asset_for(&map)?;
        (asset.file == file && asset.content_hash == *hash).then_some((map, asset))
    })
}

/// Refuses a file that is no longer the one `before` was read from.
fn check_unchanged(path: &Path, before: &std::fs::Metadata) -> Result<(), String> {
    let shown = path.display();
    let current = std::fs::metadata(path).map_err(|error| {
        format!("The HDR map {shown} changed while it was being loaded: {error}")
    })?;
    if !same_file_stamp(before, &current) {
        return Err(format!(
            "The HDR map {shown} changed while it was being loaded."
        ));
    }
    Ok(())
}

/// Reads, hashes and decodes the `.hdr` file at `path` (see the module doc comment) and
/// registers its asset. A map that is still held for this content of the file is returned
/// without a second decode.
///
/// # Errors
///
/// A human-readable message when the file cannot be read or does not decode (malformed,
/// or over `HdrLimits::DEFAULT`).
///
/// # Panics
///
/// Never in practice: a decoded map is bounded by `HdrLimits::DEFAULT`, far below `u32::MAX`
/// pixels per edge.
pub fn load_hdr_file(path: &Path) -> Result<(Arc<EnvironmentMap>, Arc<HdrAsset>), String> {
    load_verified_hdr_file(path, None)
}

/// Reads a bounded snapshot and, when supplied, checks its digest before decoding.
pub fn load_verified_hdr_file(
    path: &Path,
    expected: Option<&str>,
) -> Result<(Arc<EnvironmentMap>, Arc<HdrAsset>), String> {
    load_verified_hdr_with(path, expected, read_snapshot, content_hash)
}

/// The refusal of a file longer than [`MAX_HDR_FILE_BYTES`].
fn too_large(path: &Path) -> String {
    format!(
        "The HDR map {} is larger than {} MiB.",
        path.display(),
        MAX_HDR_FILE_BYTES / (1024 * 1024)
    )
}

/// Refuses what is not a file, and a file too long to be read.
fn check_file(path: &Path, metadata: &std::fs::Metadata) -> Result<(), String> {
    if !metadata.is_file() {
        return Err(format!("The HDR map {} is not a file.", path.display()));
    }
    if metadata.len() > MAX_HDR_FILE_BYTES {
        return Err(too_large(path));
    }
    Ok(())
}

fn read_snapshot(path: &Path) -> Result<(Vec<u8>, std::fs::Metadata), String> {
    let shown = path.display();
    let failure = |error: std::io::Error| {
        if error.kind() == ErrorKind::NotFound {
            format!("The HDR map {shown} is missing.")
        } else {
            format!("The HDR map {shown} could not be read: {error}")
        }
    };
    let before_open = std::fs::metadata(path).map_err(failure)?;
    check_file(path, &before_open)?;
    let file = std::fs::File::open(path).map_err(failure)?;
    let metadata = file.metadata().map_err(failure)?;
    check_file(path, &metadata)?;
    // One byte to spare: the end of the file is seen without the buffer growing.
    let mut bytes = Vec::with_capacity(usize::try_from(metadata.len()).unwrap_or(0) + 1);
    file.take(MAX_HDR_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(failure)?;
    if bytes.len() as u64 > MAX_HDR_FILE_BYTES {
        return Err(too_large(path));
    }
    Ok((bytes, metadata))
}

fn load_verified_hdr_with(
    path: &Path,
    expected: Option<&str>,
    read: impl FnOnce(&Path) -> Result<(Vec<u8>, std::fs::Metadata), String>,
    digest: impl FnOnce(&[u8]) -> ContentHash,
) -> Result<(Arc<EnvironmentMap>, Arc<HdrAsset>), String> {
    let shown = path.display();
    let file = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let _turn = LOADING.take(file.clone());
    let (bytes, metadata) = read(path)?;
    let hash = digest(&bytes);
    if expected.is_some_and(|expected| hash_hex(&hash) != expected) {
        return Err(format!(
            "The HDR map {shown} changed since the job was added."
        ));
    }
    if let Some(held) = held_map(&file, &hash) {
        check_unchanged(path, &metadata)?;
        return Ok(held);
    }
    let decoded =
        environment_from_hdr_bytes(&bytes, HdrLimits::DEFAULT).map_err(|e| e.to_string())?;
    check_unchanged(path, &metadata)?;
    let len = bytes.len();
    let asset = Arc::new(HdrAsset {
        content_hash: hash,
        width: u32::try_from(decoded.width()).expect("HDR width is bounded by HdrLimits"),
        height: u32::try_from(decoded.height()).expect("HDR height is bounded by HdrLimits"),
        path: path.to_path_buf(),
        file,
        len,
        bytes: (len <= KEEP_IN_MEMORY_MAX).then(|| Arc::new(bytes)),
    });
    tracing::debug!(
        "HDR map {} is asset {}",
        path.display(),
        hash_hex(asset.content_hash())
    );
    let map = Arc::new(decoded.with_origin(Arc::clone(&asset) as Arc<dyn Any + Send + Sync>));
    register(&map);
    Ok((map, asset))
}

fn same_file_stamp(before: &std::fs::Metadata, after: &std::fs::Metadata) -> bool {
    if before.len() != after.len() || before.modified().ok() != after.modified().ok() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        if (
            before.dev(),
            before.ino(),
            before.ctime(),
            before.ctime_nsec(),
        ) != (after.dev(), after.ino(), after.ctime(), after.ctime_nsec())
        {
            return false;
        }
    }
    before.created().ok() == after.created().ok()
}

/// Lists `map` for [`asset_by_hash`], dropping the entries whose map is gone.
fn register(map: &Arc<EnvironmentMap>) {
    let mut registry = REGISTRY.lock().unwrap_or_else(PoisonError::into_inner);
    registry.retain(|weak| weak.strong_count() > 0);
    registry.push(Arc::downgrade(map));
}

/// The asset `map` was loaded from, if it was loaded by [`load_hdr_file`] (a synthetic
/// map built in memory has none and cannot be sent to a server).
#[must_use]
pub fn asset_for(map: &Arc<EnvironmentMap>) -> Option<Arc<HdrAsset>> {
    Arc::clone(map.origin()?).downcast::<HdrAsset>().ok()
}

/// The path of the file `map` was loaded from; `None` without a map or for one built in memory.
#[must_use]
pub fn file_path(map: Option<&Arc<EnvironmentMap>>) -> Option<String> {
    let asset = asset_for(map?)?;
    Some(asset.path().to_string_lossy().into_owned())
}

/// The asset with `hash` among the loaded maps still alive -- what the connection
/// thread uploads when a server sends `NEED_ASSET`.
#[must_use]
pub fn asset_by_hash(hash: &ContentHash) -> Option<Arc<HdrAsset>> {
    let mut registry = REGISTRY.lock().unwrap_or_else(PoisonError::into_inner);
    registry.retain(|weak| weak.strong_count() > 0);
    registry
        .iter()
        .rev()
        .filter_map(Weak::upgrade)
        .filter_map(|map| asset_for(&map))
        .find(|asset| asset.content_hash() == hash)
}

/// The environment an outgoing `SceneState` carries for a scene lit by `env_map`
/// (`None` = the studio rig).
///
/// A map with no asset (built in memory, never loaded from a file) is named by an
/// all-zero hash no server can resolve: such a scene must be refused before dispatch
/// (`super::guard::remote_can_render`), and if it ever reaches a server the request
/// fails with `ASSET_FAILED` -- never renders with the studio rig in its place.
///
/// # Panics
///
/// Never in practice: a loaded map is bounded by `HdrLimits::DEFAULT`, far below `u32::MAX`
/// pixels per edge.
#[must_use]
pub fn scene_environment(env_map: Option<&Arc<EnvironmentMap>>) -> SceneEnvironment {
    let Some(map) = env_map else {
        return SceneEnvironment::Studio;
    };
    SceneEnvironment::Hdr(asset_for(map).map_or_else(
        || HdrEnvironment {
            content_hash: [0; 32],
            width: u32::try_from(map.width()).expect("HDR width is bounded by HdrLimits"),
            height: u32::try_from(map.height()).expect("HDR height is bounded by HdrLimits"),
        },
        |asset| asset.environment(),
    ))
}

#[cfg(test)]
pub(in crate::bridge) mod tests;
