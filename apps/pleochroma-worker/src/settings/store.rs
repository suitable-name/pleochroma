//! The process-wide current settings.
//!
//! Loaded once by [`init`], read with [`current`], changed with [`apply_patch`] (the safe fields,
//! also reachable from another computer) or [`update`] (everything, local only). Every change is
//! validated, written to disk atomically, and then announced through the hook set with
//! [`set_change_hook`].
//!
//! The storage choices (job folder, retention, cache) have no `serve` flag. The code that
//! opens the job folder and the asset cache asks [`storage_overrides`] after it has looked at
//! its environment variable, so an environment variable still wins.

use super::model::{CoordinatorSettings, LoadOutcome};
use pleochroma_net::admin::status::SettingsPatch;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, RwLock},
};

/// The loaded settings and where they live.
struct Store {
    /// The settings file.
    path: PathBuf,
    /// The folder `pki/` is in when the settings choose no data folder.
    data_dir: PathBuf,
    /// The live settings.
    settings: CoordinatorSettings,
}

/// A function told about every successful change, with the new settings and the summary of what
/// the change touched ("performance, storage").
type ChangeHook = Arc<dyn Fn(&CoordinatorSettings, &str) + Send + Sync>;

/// The live store; `None` until [`init`].
static STORE: Mutex<Option<Store>> = Mutex::new(None);

/// The function told about changes.
static HOOK: RwLock<Option<ChangeHook>> = RwLock::new(None);

/// Where the job folder and the asset cache are, from the settings. Used when the matching
/// environment variable is not set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageOverrides {
    /// The folder durable jobs are kept in (`<data>/jobs`).
    pub job_dir: PathBuf,
    /// Hours a finished job is kept.
    pub job_retention_hours: u64,
    /// The asset cache folder (`<data>/asset-cache`).
    pub cache_dir: PathBuf,
    /// The asset cache size cap, in MiB.
    pub cache_mib: u64,
}

impl Store {
    /// The overrides these settings give the job folder and cache.
    fn storage_overrides(&self) -> StorageOverrides {
        let data = self.settings.data_dir(&self.data_dir);
        StorageOverrides {
            job_dir: data.join("jobs"),
            job_retention_hours: u64::from(self.settings.job_retention_days) * 24,
            cache_dir: data.join("asset-cache"),
            cache_mib: u64::from(self.settings.cache_size_mib),
        }
    }
}

/// The writer lock: one change at a time, from reading the live settings to saving the new
/// ones. It is always taken before the store's own lock and released before the hook runs.
static WRITER: Mutex<()> = Mutex::new(());

/// Locks the process-wide settings store.
fn lock() -> MutexGuard<'static, Option<Store>> {
    crate::blocks::lock::lock(&STORE)
}

/// Makes one change in the store cell `cell` while holding `writer`: `make` builds the new
/// settings from the live ones, and the result is saved and made live. `Ok(None)` when nothing
/// changed. Two changes made at the same time run one after the other, and each one sees the
/// other's result, so neither is lost and neither fails.
fn change_in(
    cell: &Mutex<Option<Store>>,
    writer: &Mutex<()>,
    make: impl FnOnce(&CoordinatorSettings) -> Result<CoordinatorSettings, String>,
) -> Result<Option<(CoordinatorSettings, String)>, String> {
    change_then(cell, writer, make, |_| {})
}

/// Writes `next` to the settings file at `path`.
fn save_to_disk(next: &CoordinatorSettings, path: &Path) -> Result<(), String> {
    next.save(path)
}

/// [`change_in`] that also runs `then` with the settings as they are after the change (the
/// unchanged live settings when nothing changed), while the writer lock is still held: a change
/// made at the same time waits, so what `then` applies to the running program is always what the
/// file holds, and the changes reach the program in the order they reached the file. `then` runs
/// only when the change was saved, and it must not call [`update`], [`apply_patch`] or
/// [`reload`] (that would wait for itself).
fn change_then(
    cell: &Mutex<Option<Store>>,
    writer: &Mutex<()>,
    make: impl FnOnce(&CoordinatorSettings) -> Result<CoordinatorSettings, String>,
    then: impl FnOnce(&CoordinatorSettings),
) -> Result<Option<(CoordinatorSettings, String)>, String> {
    change_saving(cell, writer, make, then, save_to_disk)
}

/// [`change_then`] with the way the file is written given. The store's lock is held only to read
/// the live settings and to swap the new ones in, never across the disk: the writer lock alone
/// keeps other changes out, so a slow or network folder stalls the change, not every reader of
/// the settings.
fn change_saving(
    cell: &Mutex<Option<Store>>,
    writer: &Mutex<()>,
    make: impl FnOnce(&CoordinatorSettings) -> Result<CoordinatorSettings, String>,
    then: impl FnOnce(&CoordinatorSettings),
    save: impl FnOnce(&CoordinatorSettings, &Path) -> Result<(), String>,
) -> Result<Option<(CoordinatorSettings, String)>, String> {
    let _writer = crate::blocks::lock::lock(writer);
    let (base, path) = {
        let guard = crate::blocks::lock::lock(cell);
        let store = guard.as_ref().ok_or_else(not_loaded)?;
        let copy = (store.settings.clone(), store.path.clone());
        drop(guard);
        copy
    };
    // Outside the store's lock, so `make` may read the live settings itself.
    let next = make(&base)?;
    if next == base {
        then(&base);
        return Ok(None);
    }
    // Written first; the live settings change only when the file did.
    save(&next, &path)?;
    let summary = base.summary_of_change(&next);
    crate::blocks::lock::lock(cell)
        .as_mut()
        .ok_or_else(not_loaded)?
        .settings = next.clone();
    then(&next);
    Ok(Some((next, summary)))
}

/// Makes `next` the live settings and the content of the settings file, under the writer lock,
/// and runs `then` as [`change_then`] does. `Ok(None)` when `next` is what is live already.
fn replace_in(
    cell: &Mutex<Option<Store>>,
    writer: &Mutex<()>,
    next: CoordinatorSettings,
    then: impl FnOnce(&CoordinatorSettings),
) -> Result<Option<(CoordinatorSettings, String)>, String> {
    change_then(
        cell,
        writer,
        |_| {
            next.validate()?;
            Ok(next)
        },
        then,
    )
}

/// Loads the settings file at `path` and makes it the live settings. Call once at start-up.
/// The data folder defaults to the folder the file is in until [`set_data_dir`] says otherwise.
///
/// An invalid file is renamed and the defaults are used; a file that cannot be read at all is
/// left as it is and the defaults are used for this run. The outcome's notice is the sentence
/// for the banner.
#[must_use]
pub fn init(path: PathBuf) -> LoadOutcome {
    let outcome = CoordinatorSettings::load(&path);
    install(path, outcome.settings.clone());
    outcome
}

/// Makes the settings in the file at `path` the live settings for a command-line tool that only
/// reads them (`cert issue-token --config`): nothing is renamed or logged.
///
/// Returns whether the file held valid settings; when it did not, the store stays as it was.
#[must_use]
pub fn init_read_only(path: PathBuf) -> bool {
    CoordinatorSettings::peek(&path).is_some_and(|settings| {
        install(path, settings);
        true
    })
}

/// The one lock of the tests that use the process-wide store. A test that loads a store, or may
/// load one, holds it exclusively ([`init_for_test`], [`empty_for_test`]); a test that only needs
/// NO store (it starts a server, reads the status, ...) holds it shared ([`absent_for_test`]), so
/// many of those run together and none ever runs beside a test that has a store loaded, whatever
/// order the runner starts them in.
#[cfg(test)]
static TEST_STORE: TestStoreLock = TestStoreLock::new();

/// Who holds a [`TestStoreLock`] right now.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Holders {
    /// How many shared claims are held.
    readers: usize,
    /// Whether an exclusive claim is held.
    writer: bool,
    /// How many exclusive claims are waiting for the lock.
    waiting_writers: usize,
}

/// A reader/writer lock for the tests that holds no guard between its calls.
///
/// A claim is only a count in [`Holders`], so the value that stands for a claim ([`Claim`]) owns
/// no lock guard, and a test fixture that keeps it for the whole test is never asked to drop
/// early. The claim is released by [`LoadedForTest`] when it drops, also while a test panics.
#[cfg(test)]
struct TestStoreLock {
    /// Who holds the lock.
    state: Mutex<Holders>,
    /// Signalled every time a claim is released.
    freed: std::sync::Condvar,
}

#[cfg(test)]
impl TestStoreLock {
    /// A free lock.
    const fn new() -> Self {
        Self {
            state: Mutex::new(Holders {
                readers: 0,
                writer: false,
                waiting_writers: 0,
            }),
            freed: std::sync::Condvar::new(),
        }
    }

    /// Locks the holders, recovering from a lock poisoned by a test that panicked.
    fn holders(&self) -> MutexGuard<'_, Holders> {
        crate::blocks::lock::lock(&self.state)
    }

    /// Waits until nobody holds the lock, then holds it exclusively.
    fn acquire_exclusive(&self) {
        let mut state = self.holders();
        state.waiting_writers += 1;
        while state.writer || state.readers > 0 {
            state = crate::blocks::lock::wait(&self.freed, state);
        }
        state.waiting_writers -= 1;
        state.writer = true;
    }

    /// Waits while an exclusive claim is held, then holds the lock shared. A waiting exclusive
    /// claim does NOT hold new shared claims back: a test that holds a shared claim often takes
    /// a second one (a second server fixture), and holding that one back behind a waiting
    /// exclusive claim would deadlock both. An exclusive claim waits at most until the shared
    /// tests running beside it end.
    fn acquire_shared(&self) {
        let mut state = self.holders();
        while state.writer {
            state = crate::blocks::lock::wait(&self.freed, state);
        }
        state.readers += 1;
    }

    /// Releases an exclusive claim and wakes the waiters.
    fn release_exclusive(&self) {
        self.holders().writer = false;
        self.freed.notify_all();
    }

    /// Releases a shared claim and wakes the waiters.
    fn release_shared(&self) {
        let mut state = self.holders();
        state.readers = state.readers.saturating_sub(1);
        drop(state);
        self.freed.notify_all();
    }
}

/// How a [`LoadedForTest`] holds [`TEST_STORE`].
#[cfg(test)]
#[derive(Debug)]
enum Claim {
    /// Alongside other tests that need no store.
    Shared,
    /// Alone: this test loads, or may load, a store.
    Exclusive,
    /// This thread already holds an exclusive claim (a test that holds the store and then starts
    /// a fixture): nothing more to take, and waiting for the shared lock would never end.
    Inherited,
}

#[cfg(test)]
thread_local! {
    /// Whether this thread holds an exclusive [`LoadedForTest`].
    static HOLDS_EXCLUSIVE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The settings store as one test needs it. An exclusive guard owns the process-wide store until
/// it drops and unloads it then, so a test that needs a saved coordinator does not leave a store
/// behind for the tests that need none. Get one from [`init_for_test`] (a store loaded from a
/// file), [`empty_for_test`] (no store, exclusive) or [`absent_for_test`] (no store, shared).
#[cfg(test)]
#[derive(Debug)]
pub struct LoadedForTest {
    /// Held until the store is unloaded (a field drops after the `Drop` body).
    claim: Claim,
}

/// Takes the test lock exclusively, recovering from a lock poisoned by a test that panicked.
#[cfg(test)]
fn claim_exclusive() -> Claim {
    TEST_STORE.acquire_exclusive();
    HOLDS_EXCLUSIVE.with(|held| held.set(true));
    Claim::Exclusive
}

/// Loads the settings file at `path` for one test (see [`LoadedForTest`]); waits while another
/// test holds the store.
#[cfg(test)]
pub fn init_for_test(path: PathBuf) -> LoadedForTest {
    let claim = claim_exclusive();
    let _ = init(path);
    LoadedForTest { claim }
}

/// An empty store for one test that may load one itself (see [`LoadedForTest`]): no settings
/// file is loaded while the guard lives, and a store the test loads (through `init`) is unloaded
/// again when the guard drops.
#[cfg(test)]
pub fn empty_for_test() -> LoadedForTest {
    let claim = claim_exclusive();
    *lock() = None;
    LoadedForTest { claim }
}

/// A test that only relies on NO store being loaded (it never loads one): held shared with the
/// other such tests, and never beside a test that has a store. The store is unloaded when the
/// guard is taken only if no store was left (an exclusive guard unloads its own on drop).
#[cfg(test)]
pub fn absent_for_test() -> LoadedForTest {
    let claim = if HOLDS_EXCLUSIVE.with(std::cell::Cell::get) {
        Claim::Inherited
    } else {
        TEST_STORE.acquire_shared();
        Claim::Shared
    };
    LoadedForTest { claim }
}

#[cfg(test)]
impl Drop for LoadedForTest {
    fn drop(&mut self) {
        match self.claim {
            Claim::Exclusive => {
                {
                    let _writer = crate::blocks::lock::lock(&WRITER);
                    *lock() = None;
                }
                HOLDS_EXCLUSIVE.with(|held| held.set(false));
                // Last: the store is unloaded before the next test may load one.
                TEST_STORE.release_exclusive();
            }
            Claim::Shared => TEST_STORE.release_shared(),
            Claim::Inherited => {}
        }
    }
}

/// Stores `settings` as the live settings read from `path`.
fn install(path: PathBuf, settings: CoordinatorSettings) {
    let _writer = crate::blocks::lock::lock(&WRITER);
    install_in(&STORE, path, settings);
}

/// [`install`] into the store cell `cell`, for a caller that holds the writer lock already.
fn install_in(cell: &Mutex<Option<Store>>, path: PathBuf, settings: CoordinatorSettings) {
    let mut guard = crate::blocks::lock::lock(cell);
    // A second call (after the wizard wrote the file) replaces the live settings and keeps the
    // data folder an earlier `set_data_dir` chose.
    let data_dir = guard.as_ref().map_or_else(
        || {
            path.parent()
                .filter(|p| !p.as_os_str().is_empty())
                .map_or_else(|| PathBuf::from("."), std::path::Path::to_path_buf)
        },
        |s| s.data_dir.clone(),
    );
    *guard = Some(Store {
        path,
        data_dir,
        settings,
    });
}

/// Makes the first-run wizard's settings live in one step, under the writer lock.
///
/// It validates `next`, runs `write` (which puts the settings file at `path` and whatever belongs with it on
/// disk) and, only when that worked, makes `next` the live settings read from `path`. A change
/// made at the same time waits and starts from the result; nothing is live that is not on disk,
/// and nothing is changed when the settings are not valid or `write` fails.
///
/// # Errors
///
/// The reason in plain words when `next` is not valid or `write` fails.
pub fn create_from_wizard(
    path: PathBuf,
    next: CoordinatorSettings,
    write: impl FnOnce(&CoordinatorSettings) -> Result<(), String>,
) -> Result<(), String> {
    create_in(&STORE, &WRITER, path, next, write)
}

/// [`create_from_wizard`] in the store cell `cell` under `writer`.
fn create_in(
    cell: &Mutex<Option<Store>>,
    writer: &Mutex<()>,
    path: PathBuf,
    next: CoordinatorSettings,
    write: impl FnOnce(&CoordinatorSettings) -> Result<(), String>,
) -> Result<(), String> {
    let _writer = crate::blocks::lock::lock(writer);
    next.validate()?;
    write(&next)?;
    install_in(cell, path, next);
    Ok(())
}

/// A clone of the live settings; the defaults before [`init`].
#[must_use]
pub fn current() -> CoordinatorSettings {
    lock()
        .as_ref()
        .map_or_else(CoordinatorSettings::default, |s| s.settings.clone())
}

/// Reads the live settings with `read`, without cloning them (the defaults before [`init`]).
/// `read` runs under the store's lock: keep it short and do not call back into the store.
pub fn with_current<R>(read: impl FnOnce(&CoordinatorSettings) -> R) -> R {
    match lock().as_ref() {
        Some(store) => read(&store.settings),
        None => read(&CoordinatorSettings::default()),
    }
}

/// The settings file in use, or `None` before [`init`].
#[must_use]
pub fn settings_file() -> Option<PathBuf> {
    lock().as_ref().map(|s| s.path.clone())
}

/// Tells the store which folder holds `pki/` when the settings choose no data folder: the
/// per-user data folder in the window.
pub fn set_data_dir(dir: PathBuf) {
    if let Some(store) = lock().as_mut() {
        store.data_dir = dir;
    }
}

/// The data folder in use: the chosen one, or the one given to [`set_data_dir`] (the folder of
/// the settings file by default). `None` before [`init`].
#[must_use]
pub fn data_dir() -> Option<PathBuf> {
    lock().as_ref().map(|s| s.settings.data_dir(&s.data_dir))
}

/// The folder `pki/` is in when no data folder is chosen, or `None` before [`init`].
#[must_use]
pub fn default_data_dir() -> Option<PathBuf> {
    lock().as_ref().map(|s| s.data_dir.clone())
}

/// The job folder, retention and cache chosen by the settings; `None` before [`init`] (a
/// headless run that never loads the settings file).
#[must_use]
pub fn storage_overrides() -> Option<StorageOverrides> {
    lock().as_ref().map(Store::storage_overrides)
}

/// Registers the function told about every successful change.
///
/// It gets the new settings and the summary of that change ("performance, storage"; the activity
/// line says "Settings changed: performance"). A second call replaces the first. The function runs on the thread that made
/// the change, outside the settings lock, and is the only announcement of a change.
pub fn set_change_hook(f: impl Fn(&CoordinatorSettings, &str) + Send + Sync + 'static) {
    *crate::blocks::lock::write(&HOOK) = Some(Arc::new(f));
}

/// Announces a change to the hook, with that change's own summary.
fn announce(next: &CoordinatorSettings, summary: &str) {
    let hook = crate::blocks::lock::read(&HOOK).clone();
    call_hook(hook.as_ref(), next, summary);
}

/// Calls `hook`, when there is one.
fn call_hook(hook: Option<&ChangeHook>, next: &CoordinatorSettings, summary: &str) {
    if let Some(hook) = hook {
        hook(next, summary);
    }
}

/// Applies a change of the safe settings: validates it, saves it, and announces it.
///
/// # Errors
///
/// A message in plain words when a value is out of range, when the settings are not loaded,
/// or when the file cannot be written. Nothing changes on an error.
pub fn apply_patch(patch: &SettingsPatch) -> Result<(), String> {
    apply_patch_then(patch, |_| {})
}

/// [`apply_patch`] that also runs `then` with the settings as they are saved.
///
/// It runs under the writer lock: the running program takes its live values from the file's content, in the order the
/// changes reached the file, so two changes made at the same time cannot leave the program
/// different from the file. `then` runs also when the patch changed nothing (the settings it
/// gets are the live ones), and not when the patch is refused or cannot be saved.
///
/// # Errors
///
/// As [`apply_patch`].
pub fn apply_patch_then(
    patch: &SettingsPatch,
    then: impl FnOnce(&CoordinatorSettings),
) -> Result<(), String> {
    if patch.is_empty() {
        return Ok(());
    }
    let made = change_then(&STORE, &WRITER, |live| live.with_patch(patch), then)?;
    if let Some((next, summary)) = made {
        announce(&next, &summary);
    }
    Ok(())
}

/// Makes `next` the live settings and the settings file, as one change under the writer lock.
///
/// This is a restore of a backup. A change made at the same time waits for it and starts
/// from its result, so neither the file nor the live settings can end up as a mix of the two.
///
/// # Errors
///
/// A message when `next` is not valid, when the settings are not loaded, or when the file cannot
/// be written. Nothing changes on an error.
pub fn replace(next: CoordinatorSettings) -> Result<(), String> {
    if let Some((live, summary)) = replace_in(&STORE, &WRITER, next, |_| {})? {
        announce(&live, &summary);
    }
    Ok(())
}

/// Changes the settings with `f` (network, ports, certificate names and the other fields no
/// remote computer may change): the result is validated, saved and announced.
///
/// # Errors
///
/// A message in plain words when the result is not valid, when the settings are not loaded, or
/// when the file cannot be written. Nothing changes on an error.
///
/// Changes are made one at a time: a change made while another one is running waits for it and
/// then starts from its result, so two quick changes both land. `f` runs on a copy outside the
/// store's lock, so it may read the settings itself; it must not call [`update`],
/// [`apply_patch`] or [`reload`] (that would wait for itself).
pub fn update(f: impl FnOnce(&mut CoordinatorSettings)) -> Result<(), String> {
    let made = change_in(&STORE, &WRITER, |live| {
        let mut next = live.clone();
        f(&mut next);
        next.validate()?;
        Ok(next)
    })?;
    if let Some((next, summary)) = made {
        announce(&next, &summary);
    }
    Ok(())
}

/// Reads the settings file again and makes it the live settings (after a restore). A file that
/// cannot be used is handled exactly as in [`init`].
///
/// # Errors
///
/// A message when the settings are not loaded yet.
pub fn reload() -> Result<LoadOutcome, String> {
    let (outcome, summary) = reload_in(&STORE, &WRITER, CoordinatorSettings::load)?;
    announce(&outcome.settings, &summary);
    Ok(outcome)
}

/// [`reload`] in the store cell `cell`, reading the file with `load`. The file is read outside
/// the store's lock (under the writer lock), which is taken only for the swap.
fn reload_in(
    cell: &Mutex<Option<Store>>,
    writer: &Mutex<()>,
    load: impl FnOnce(&Path) -> LoadOutcome,
) -> Result<(LoadOutcome, String), String> {
    let _writer = crate::blocks::lock::lock(writer);
    let (path, before) = {
        let guard = crate::blocks::lock::lock(cell);
        let store = guard.as_ref().ok_or_else(not_loaded)?;
        let copy = (store.path.clone(), store.settings.clone());
        drop(guard);
        copy
    };
    let outcome = load(&path);
    let summary = before.summary_of_change(&outcome.settings);
    crate::blocks::lock::lock(cell)
        .as_mut()
        .ok_or_else(not_loaded)?
        .settings = outcome.settings.clone();
    Ok((outcome, summary))
}

/// The refusal before [`init`] has run.
fn not_loaded() -> String {
    "The settings are not loaded yet.".to_owned()
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod lock_tests {
    use super::{Holders, TestStoreLock, empty_for_test};

    /// What the lock holds right now.
    fn held(lock: &TestStoreLock) -> Holders {
        *lock.holders()
    }

    #[test]
    fn shared_claims_coexist() {
        let lock = TestStoreLock::new();
        lock.acquire_shared();
        lock.acquire_shared();
        assert_eq!(held(&lock).readers, 2);
        assert!(!held(&lock).writer);
        lock.release_shared();
        lock.release_shared();
        assert_eq!(held(&lock).readers, 0);
    }

    #[test]
    fn exclusive_claim_waits_for_every_shared_claim() {
        let lock = TestStoreLock::new();
        lock.acquire_shared();
        lock.acquire_shared();
        std::thread::scope(|scope| {
            let taker = scope.spawn(|| {
                lock.acquire_exclusive();
                let seen = held(&lock);
                lock.release_exclusive();
                seen
            });
            // Until the taker is waiting, then while a shared claim is left, it holds nothing.
            while held(&lock).waiting_writers == 0 {
                std::thread::yield_now();
            }
            assert!(!held(&lock).writer);
            lock.release_shared();
            assert!(!held(&lock).writer);
            assert_eq!(held(&lock).readers, 1);
            lock.release_shared();
            let seen = taker.join().expect("the taker finished");
            assert!(seen.writer);
            assert_eq!(seen.readers, 0);
        });
        assert_eq!(
            held(&lock),
            Holders {
                readers: 0,
                writer: false,
                waiting_writers: 0
            }
        );
    }

    /// A test that holds a shared claim and takes a second one (a second server fixture) gets
    /// it at once even while an exclusive claim waits: holding it back would deadlock the two.
    #[test]
    fn a_second_shared_claim_is_granted_while_an_exclusive_claim_waits() {
        let lock = TestStoreLock::new();
        lock.acquire_shared();
        std::thread::scope(|scope| {
            let taker = scope.spawn(|| {
                lock.acquire_exclusive();
                let seen = held(&lock);
                lock.release_exclusive();
                seen
            });
            while held(&lock).waiting_writers == 0 {
                std::thread::yield_now();
            }
            // On this thread, while the taker waits: returns at once (no deadlock).
            lock.acquire_shared();
            let nested = held(&lock);
            assert_eq!(nested.readers, 2);
            assert_eq!(nested.waiting_writers, 1, "the taker is still waiting");
            assert!(!nested.writer);
            lock.release_shared();
            lock.release_shared();
            let seen = taker.join().expect("the taker finished");
            assert!(seen.writer);
            assert_eq!(seen.readers, 0);
        });
    }

    #[test]
    fn claim_is_released_when_the_test_panics() {
        let outcome = std::panic::catch_unwind(|| {
            let _store = empty_for_test();
            panic!("a test panics while it holds the store");
        });
        assert!(outcome.is_err());
        // Would wait forever if the panicking test had kept its claim.
        let _again = empty_for_test();
    }
}
