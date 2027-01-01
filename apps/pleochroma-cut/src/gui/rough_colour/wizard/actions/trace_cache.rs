//! The disk cache of the traces: where it lives, how old and how large it may get, and the
//! "Clear rough-color cache" button.

use super::{
    Duration, Host, Path, PathBuf, Rc, SystemTime, refuse_while_busy, set_error, set_status,
    spawn_commit_job,
};
use pleochroma_editor::material_reference::text::count_text;

/// The name of the folder of the disk cache of the traces, inside the app's per-user data folder
/// (the one that holds `settings.toml`).
const TRACE_CACHE_FOLDER: &str = "rough_colour_cache";

/// Cached traces not used for this long are deleted before the next fit.
pub(super) const TRACE_CACHE_MAX_AGE: Duration = Duration::from_hours(14 * 24);

/// The folder of the disk cache of the traces, beside the app's `settings.toml` in the per-user
/// data folder: users do not share it and the operating system's temp cleaners leave it alone.
/// If the settings path has no parent folder, the working directory is used.
pub(super) fn trace_cache_dir() -> PathBuf {
    let settings = crate::settings::store::default_settings_path();
    trace_cache_dir_in(settings.parent().unwrap_or_else(|| Path::new(".")))
}

/// [`trace_cache_dir`] with the data folder passed in.
fn trace_cache_dir_in(data_dir: &Path) -> PathBuf {
    data_dir.join(TRACE_CACHE_FOLDER)
}

/// Deletes the files of `dir` (not its subfolders) not used for `max_age`. Returns how many
/// went; a folder that does not exist yet holds nothing.
pub(super) fn sweep_trace_cache(dir: &Path, max_age: Duration) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let now = SystemTime::now();
    entries
        .flatten()
        .filter(|entry| {
            entry.metadata().is_ok_and(|meta| {
                meta.is_file()
                    && last_used(&meta)
                        .and_then(|used| now.duration_since(used).ok())
                        .is_some_and(|age| age >= max_age)
            })
        })
        .filter(|entry| std::fs::remove_file(entry.path()).is_ok())
        .count()
}

/// The most the trace cache may hold (2 GiB); the least recently used files go first beyond it.
pub(super) const TRACE_CACHE_MAX_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// When a cache file was last used: its modification time, where the cache marks every use. The
/// access time of the file system is often switched off and a backup program changes it.
fn last_used(meta: &std::fs::Metadata) -> Option<SystemTime> {
    meta.modified().ok()
}

/// Deletes the least recently used files of `dir` (not its subfolders) until the files left
/// total at most `max_bytes`. Returns how many went and how many bytes that freed; a folder that
/// does not exist yet holds nothing. A file that cannot be deleted stays and the next one goes.
pub(super) fn evict_trace_cache(dir: &Path, max_bytes: u64) -> (usize, u64) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return (0, 0);
    };
    let mut files: Vec<(SystemTime, u64, PathBuf)> = entries
        .flatten()
        .filter_map(|entry| {
            let meta = entry.metadata().ok().filter(std::fs::Metadata::is_file)?;
            Some((
                last_used(&meta).unwrap_or(SystemTime::UNIX_EPOCH),
                meta.len(),
                entry.path(),
            ))
        })
        .collect();
    let mut total: u64 = files.iter().map(|(_, len, _)| *len).sum();
    if total <= max_bytes {
        return (0, 0);
    }
    // Oldest use first; the path breaks ties so the order is deterministic.
    files.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.2.cmp(&b.2)));
    let (mut removed, mut freed) = (0_usize, 0_u64);
    for (_, len, path) in files {
        if total <= max_bytes {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total -= len;
            freed += len;
            removed += 1;
        }
    }
    (removed, freed)
}

/// A trace-cache age sweep: removes stale files under the folder it is given, returning how
/// many went.
type SweepFn = Box<dyn Fn(&Path) -> usize + Send>;

/// A trace-cache size eviction: removes the least recently used files under the folder it is
/// given, returning how many went and how many bytes that freed.
type EvictFn = Box<dyn Fn(&Path) -> (usize, u64) + Send>;

/// The trace-cache bounding a job's worker runs before its own step: the age sweep, then the
/// size-cap eviction, on the worker's thread. The sweep and eviction are carried as closures:
/// production passes [`sweep_trace_cache`] and [`evict_trace_cache`] through
/// [`CacheBound::for_dir`]; the UI thread only names the folder, and a test can count the
/// calls and the thread they run on.
pub(super) struct CacheBound {
    dir: PathBuf,
    sweep: SweepFn,
    evict: EvictFn,
}

impl CacheBound {
    /// Bounds `dir` with the real age sweep ([`TRACE_CACHE_MAX_AGE`]) and size eviction
    /// ([`TRACE_CACHE_MAX_BYTES`]).
    #[must_use]
    pub(super) fn for_dir(dir: PathBuf) -> Self {
        Self::with(
            dir,
            |dir| sweep_trace_cache(dir, TRACE_CACHE_MAX_AGE),
            |dir| evict_trace_cache(dir, TRACE_CACHE_MAX_BYTES),
        )
    }

    /// Bounds `dir` with the given sweep and eviction closures: the seam a test counts.
    #[must_use]
    pub(super) fn with(
        dir: PathBuf,
        sweep: impl Fn(&Path) -> usize + Send + 'static,
        evict: impl Fn(&Path) -> (usize, u64) + Send + 'static,
    ) -> Self {
        Self {
            dir,
            sweep: Box::new(sweep),
            evict: Box::new(evict),
        }
    }

    /// The folder it bounds.
    #[must_use]
    pub(super) fn dir(&self) -> &Path {
        self.dir.as_path()
    }

    /// Runs the sweep and then the eviction, logging what was removed. Runs on the job's
    /// worker thread, never on the UI thread that built the setup.
    pub(super) fn bound(&self) {
        let removed = (self.sweep)(&self.dir);
        if removed > 0 {
            tracing::info!(
                "Rough color: removed {removed} old cached trace(s) from {}",
                self.dir.display()
            );
        }
        let (evicted, freed) = (self.evict)(&self.dir);
        if evicted > 0 {
            tracing::info!(
                "Rough color: removed {evicted} least recently used cached trace(s) ({freed} bytes) \
                 to stay under the {TRACE_CACHE_MAX_BYTES} byte cap in {}",
                self.dir.display()
            );
        }
    }
}

/// "Clear rough-color cache": deletes every cached trace of this user on a worker thread,
/// never on the UI thread. Nothing is lost but time: the next fit
/// traces again.
pub(super) fn clear_trace_cache(host: &Rc<Host>) {
    if refuse_while_busy(host) {
        return;
    }
    let dir = trace_cache_dir();
    let worker_dir = dir.clone();
    spawn_commit_job(
        host,
        "Clearing the rough-color cache...",
        move |_cancel, _sink| Ok::<_, String>(clear_trace_cache_in(&worker_dir)),
        |_, _| {},
        move |host, result| match result {
            Ok((removed, freed)) => set_status(host, &cleared_message(removed, freed, &dir)),
            Err(message) => set_error(host, &message),
        },
    );
}

/// Deletes every file in `dir` (not its subfolders); returns how many went and how many
/// bytes that freed.
fn clear_trace_cache_in(dir: &Path) -> (usize, u64) {
    let mut freed = 0_u64;
    let removed = std::fs::read_dir(dir).map_or(0, |entries| {
        entries
            .flatten()
            .filter(|entry| {
                let meta = entry.metadata().ok().filter(std::fs::Metadata::is_file);
                let len = meta.as_ref().map_or(0, std::fs::Metadata::len);
                let gone = meta.is_some() && std::fs::remove_file(entry.path()).is_ok();
                if gone {
                    freed += len;
                }
                gone
            })
            .count()
    });
    (removed, freed)
}

/// The status line after [`clear_trace_cache_in`].
fn cleared_message(removed: usize, freed: u64, dir: &Path) -> String {
    format!(
        "Rough-color cache cleared: {}, {:.1} MiB freed ({}).",
        count_text(removed, "file", "files"),
        freed as f64 / (1024.0 * 1024.0),
        dir.display()
    )
}

#[cfg(test)]
mod tests {
    use super::{
        super::zones::{job_setup, plain_setup},
        *,
    };
    use crate::gui::rough_colour::wizard::{
        fitwork::SurfaceChoice,
        state::State,
        test_fixtures::{image, ready_state},
        typed::TypedInputs,
        work::PreparedView,
    };
    use std::sync::{Arc, Mutex};

    /// Building a job's setup copies no picture: it shares the views and the scene.
    #[test]
    fn a_setup_shares_the_prepared_views_and_the_scene() {
        let mut state = ready_state();
        state.prepared[2] = Some(Arc::new(PreparedView::from_cache(2, "view", image(4, 3))));
        let cache = CacheBound::with(
            PathBuf::from("trace-cache-of-the-test"),
            |_dir| 0,
            |_dir| (0, 0),
        );
        let job = job_setup(&mut state, None, cache).expect("a setup");
        assert_eq!(job.setup.views.len(), 2, "the cached view is not fitted");
        for (slot, shared) in state.prepared.iter().flatten().zip(&job.setup.views) {
            assert!(Arc::ptr_eq(slot, shared));
        }
        let scene = state.scene_data().expect("aligned");
        assert!(Arc::ptr_eq(&scene, &job.setup.data));
    }

    /// Building a job's setup names the trace-cache folder without
    /// sweeping it on the UI thread; the sweep and the eviction run once, on the job's worker
    /// thread, before the job's own work.
    #[test]
    fn the_trace_cache_is_bounded_on_the_job_worker_and_not_while_the_setup_is_built() {
        use std::{
            sync::atomic::{AtomicUsize, Ordering},
            thread::ThreadId,
        };

        let dir = std::env::temp_dir().join(format!(
            "pleochroma-actions-test-job-bound-{}",
            std::process::id()
        ));
        let sweeps = Arc::new(AtomicUsize::new(0));
        let evictions = Arc::new(AtomicUsize::new(0));
        let swept_on = Arc::new(Mutex::new(None::<ThreadId>));
        let cache = {
            let count = Arc::clone(&sweeps);
            let thread = Arc::clone(&swept_on);
            let evictions = Arc::clone(&evictions);
            CacheBound::with(
                dir.clone(),
                move |_dir| {
                    *thread.lock().expect("not poisoned") = Some(std::thread::current().id());
                    count.fetch_add(1, Ordering::SeqCst)
                },
                move |_dir| {
                    evictions.fetch_add(1, Ordering::SeqCst);
                    (0, 0)
                },
            )
        };
        let mut state = ready_state();
        let job = job_setup(&mut state, None, cache)
            .expect("the prepared state builds a setup");
        assert_eq!(job.setup.cache_dir.as_deref(), Some(dir.as_path()));
        assert_eq!(
            sweeps.load(Ordering::SeqCst),
            0,
            "building the setup must not sweep the cache on the UI thread"
        );
        assert_eq!(
            evictions.load(Ordering::SeqCst),
            0,
            "building the setup must not evict from the cache on the UI thread"
        );
        assert!(swept_on.lock().expect("not poisoned").is_none());

        let worker_count = Arc::clone(&sweeps);
        let handle = std::thread::spawn(move || {
            let mut swept_before_work = None;
            let swept_during = Arc::clone(&worker_count);
            job.on_worker(|| {
                swept_before_work = Some(swept_during.load(Ordering::SeqCst));
            });
            (swept_before_work, std::thread::current().id())
        });
        let (swept_before_work, worker) = handle.join().expect("the job worker finishes");
        assert_eq!(
            swept_before_work,
            Some(1),
            "the worker runs the sweep before the job's own work"
        );
        assert_eq!(sweeps.load(Ordering::SeqCst), 1, "the worker sweeps once");
        assert_eq!(
            evictions.load(Ordering::SeqCst),
            1,
            "the worker evicts once"
        );
        assert_eq!(
            *swept_on.lock().expect("not poisoned"),
            Some(worker),
            "the sweep runs on the job's worker thread"
        );
        assert_ne!(worker, std::thread::current().id(), "a thread of its own");
    }

    /// The production bounding of a job sweeps the stale traces of
    /// the cache folder and keeps the fresh ones.
    #[test]
    fn the_production_cache_bound_sweeps_the_stale_traces_of_the_folder() {
        let folder = tempfile::tempdir().unwrap();
        let dir = folder.path().to_path_buf();
        let old = dir.join("old.trace");
        std::fs::write(&old, b"x").unwrap();
        {
            let when = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
            let file = std::fs::File::options().write(true).open(&old).unwrap();
            file.set_times(
                std::fs::FileTimes::new()
                    .set_accessed(when)
                    .set_modified(when),
            )
            .unwrap();
        }
        std::fs::write(dir.join("fresh.trace"), b"y").unwrap();
        CacheBound::for_dir(dir.clone()).bound();
        assert!(!old.exists(), "a trace older than the age limit is swept");
        assert!(dir.join("fresh.trace").exists(), "a fresh trace stays");
    }

    #[test]
    fn the_sweep_removes_old_files_only_and_leaves_folders_alone() {
        let folder = tempfile::tempdir().unwrap();
        let dir = folder.path().to_path_buf();
        std::fs::write(dir.join("a.trace"), b"x").unwrap();
        std::fs::write(dir.join("b.trace"), b"y").unwrap();
        std::fs::create_dir(dir.join("keep")).unwrap();
        // Nothing is two weeks old yet.
        assert_eq!(sweep_trace_cache(&dir, TRACE_CACHE_MAX_AGE), 0);
        assert!(dir.join("a.trace").exists());
        // With no age to wait for both files go, the folder stays.
        assert_eq!(sweep_trace_cache(&dir, Duration::ZERO), 2);
        assert!(!dir.join("a.trace").exists() && dir.join("keep").is_dir());
        // A folder that does not exist holds nothing.
        assert_eq!(sweep_trace_cache(&dir.join("missing"), Duration::ZERO), 0);
    }

    #[test]
    fn the_cache_cap_evicts_the_least_recently_used_files_first() {
        let folder = tempfile::tempdir().unwrap();
        let dir = folder.path().to_path_buf();
        for (name, secs) in [("old.trace", 1_u64), ("mid.trace", 2), ("new.trace", 3)] {
            let path = dir.join(name);
            std::fs::write(&path, [0_u8; 100]).unwrap();
            let when = SystemTime::UNIX_EPOCH + Duration::from_secs(secs * 1_000_000);
            let file = std::fs::File::options().write(true).open(&path).unwrap();
            file.set_times(
                std::fs::FileTimes::new()
                    .set_accessed(when)
                    .set_modified(when),
            )
            .unwrap();
        }
        std::fs::create_dir(dir.join("keep")).unwrap();
        // Under the cap nothing goes.
        assert_eq!(evict_trace_cache(&dir, 300), (0, 0));
        // 300 bytes held, cap 150: the two oldest go, the newest stays.
        assert_eq!(evict_trace_cache(&dir, 150), (2, 200));
        assert!(!dir.join("old.trace").exists() && !dir.join("mid.trace").exists());
        assert!(dir.join("new.trace").exists() && dir.join("keep").is_dir());
        // A folder that does not exist holds nothing.
        assert_eq!(evict_trace_cache(&dir.join("missing"), 0), (0, 0));
    }

    /// A 100 byte file with the given times of last read and last write.
    fn traced(dir: &Path, name: &str, accessed: SystemTime, modified: SystemTime) {
        let path = dir.join(name);
        std::fs::write(&path, [0_u8; 100]).unwrap();
        let file = std::fs::File::options().write(true).open(&path).unwrap();
        file.set_times(
            std::fs::FileTimes::new()
                .set_accessed(accessed)
                .set_modified(modified),
        )
        .unwrap();
    }

    #[test]
    fn the_age_limit_counts_from_the_last_use() {
        let long_ago = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        let fill = |dir: &Path| {
            let now = SystemTime::now();
            traced(dir, "a.trace", now + Duration::from_secs(3600), long_ago);
            traced(dir, "b.trace", SystemTime::UNIX_EPOCH, now);
        };
        let swept = tempfile::tempdir().unwrap();
        fill(swept.path());
        assert_eq!(sweep_trace_cache(swept.path(), TRACE_CACHE_MAX_AGE), 1);
        assert!(!swept.path().join("a.trace").exists());
        assert!(swept.path().join("b.trace").exists());

        let evicted = tempfile::tempdir().unwrap();
        fill(evicted.path());
        assert_eq!(evict_trace_cache(evicted.path(), 100), (1, 100));
        assert!(!evicted.path().join("a.trace").exists());
        assert!(evicted.path().join("b.trace").exists());
    }

    #[test]
    fn only_a_step_that_traces_knows_the_cache() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let dir = PathBuf::from("trace-cache-of-the-test");
        let sweeps = Arc::new(AtomicUsize::new(0));
        let evictions = Arc::new(AtomicUsize::new(0));
        let counting = || {
            let (swept, evicted) = (Arc::clone(&sweeps), Arc::clone(&evictions));
            CacheBound::with(
                dir.clone(),
                move |_dir| swept.fetch_add(1, Ordering::SeqCst),
                move |_dir| {
                    evicted.fetch_add(1, Ordering::SeqCst);
                    (0, 0)
                },
            )
        };
        let mut state = ready_state();
        let plain = plain_setup(&mut state, None).expect("a setup");
        assert_eq!(plain.cache_dir, None);
        let job = job_setup(&mut state, None, counting()).expect("a setup");
        assert_eq!(job.setup.cache_dir.as_deref(), Some(dir.as_path()));
        job.on_worker(|| ());
        assert_eq!(sweeps.load(Ordering::SeqCst), 1);
        assert_eq!(evictions.load(Ordering::SeqCst), 1);

        assert_eq!(
            plain_setup(&mut State::new(), None).err(),
            Some("Align the mesh to the rig first.".to_owned())
        );
    }

    #[test]
    fn a_setup_reads_the_numbers_of_the_state_and_judges_none() {
        let unbounded = || {
            CacheBound::with(
                PathBuf::from("trace-cache-of-the-test"),
                |_dir| 0,
                |_dir| (0, 0),
            )
        };
        let mut state = ready_state();
        state.inputs = TypedInputs {
            panel_setback_mm: 0.0,
            panel_size_mm: 80.0,
            planned_mm: 6.5,
            ..TypedInputs::default()
        };
        let plain = plain_setup(&mut state, None).expect("a setup");
        let job = job_setup(&mut state, None, unbounded()).expect("a setup");
        for setup in [&plain, &job.setup] {
            assert_eq!(
                (setup.panel_setback_mm, setup.panel_size_mm, setup.planned_mm),
                (0.0, 80.0, 6.5)
            );
        }
        state.inputs.panel_setback_mm = -5.0;
        assert!(plain_setup(&mut state, None).is_ok());
        assert!(job_setup(&mut state, None, unbounded()).is_ok());
    }

    #[test]
    fn a_job_gets_the_numbers_of_the_state() {
        let mut state = ready_state();
        state.inputs = TypedInputs {
            panel_setback_mm: 55.0,
            panel_size_mm: 150.0,
            roughness: 0.45,
            planned_mm: 6.5,
            ..TypedInputs::default()
        };
        state.surface = SurfaceChoice::Frosted(0.45);
        let cache = CacheBound::with(
            PathBuf::from("trace-cache-of-the-test"),
            |_dir| 0,
            |_dir| (0, 0),
        );
        let job = job_setup(&mut state, None, cache).expect("a setup");
        let plain = plain_setup(&mut state, None).expect("a setup");
        for setup in [&job.setup, &plain] {
            assert_eq!(
                (setup.panel_setback_mm, setup.panel_size_mm, setup.planned_mm),
                (55.0, 150.0, 6.5)
            );
            assert_eq!(setup.surface, SurfaceChoice::Frosted(0.45));
        }
        assert!(job.setup.cache_dir.is_some() && plain.cache_dir.is_none());
    }

    #[test]
    fn files_are_counted_in_words() {
        let dir = Path::new("c");
        assert_eq!(
            cleared_message(1, 0, dir),
            "Rough-color cache cleared: 1 file, 0.0 MiB freed (c)."
        );
        assert_eq!(
            cleared_message(3, 1_572_864, dir),
            "Rough-color cache cleared: 3 files, 1.5 MiB freed (c)."
        );
        assert_eq!(
            cleared_message(0, 0, dir),
            "Rough-color cache cleared: 0 files, 0.0 MiB freed (c)."
        );
    }

    /// The hint of the button that clears the cache states the two limits.
    #[test]
    fn the_hint_states_the_limits_of_the_cache() {
        let window = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/ui/rough_colour_window/accept.slint"
        ));
        let age = format!(
            "files unused for {} days",
            TRACE_CACHE_MAX_AGE.as_secs() / 86_400
        );
        let size = format!("up to {} GiB", TRACE_CACHE_MAX_BYTES >> 30);
        assert!(window.contains(&age), "{age}");
        assert!(window.contains(&size), "{size}");
    }

    #[test]
    fn the_trace_cache_folder_sits_beside_the_settings_not_in_the_temp_folder() {
        let dir = trace_cache_dir();
        assert_eq!(dir.file_name().unwrap(), TRACE_CACHE_FOLDER);
        let settings = crate::settings::store::default_settings_path();
        assert_eq!(dir.parent(), settings.parent());
        // The data folder decides the place.
        let data = PathBuf::from("data-dir");
        assert_eq!(trace_cache_dir_in(&data), data.join(TRACE_CACHE_FOLDER));
    }
}
