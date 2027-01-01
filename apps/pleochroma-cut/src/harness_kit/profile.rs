//! Pleochroma's side of the throw-away profile.
//!
//! The profile itself (fresh directory, environment redirect, working directory, the
//! guard that proves the settings file and the database lie inside it) is `uiprobe`'s
//! [`ProfileDir`], configured in `main.rs`. This module adds what is Pleochroma-specific on top
//! of it: what `settings.toml` looks like when a scenario starts ([`SettingsSeed`],
//! [`ProfileExt::seed_settings`]) and how the app's persisted data is wiped between launches
//! ([`ProfileExt::wipe_app_data`], including the move to a fresh working directory when an
//! earlier launch left the design library database locked).

use crate::{
    bridge::remote::hdr_asset::finish_hdr_queue, harness_effects::seed_text, harness_support,
};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};
use uiprobe::profile::{ProfileDir, abort_run};

/// The live throw-away profile of the run.
pub type Profile = ProfileDir;

/// How many times [`ProfileExt::wipe_app_data`] had to move to a fresh working directory.
static FRESH_CWDS: AtomicUsize = AtomicUsize::new(0);

/// The working directory name the crate's profile starts in; fresh ones are `cwd-N`.
const CWD_DIR: &str = "cwd";

/// What `settings.toml` looks like when a scenario starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsSeed {
    /// A file holding `[settings]` and the answered update question: an existing install
    /// (Advanced UI, tour done, new-version check declined).
    ExistingInstall,
    /// No settings file: a first run (Simple UI, Welcome dialog).
    FirstRun,
    /// This exact file content.
    Raw(String),
}

impl SettingsSeed {
    /// The file the seed writes; `None` for no file.
    #[must_use]
    pub const fn text(&self) -> Option<&str> {
        match self {
            Self::FirstRun => None,
            Self::ExistingInstall => Some(seed_text::EXISTING_INSTALL),
            Self::Raw(text) => Some(text.as_str()),
        }
    }

    /// The seed with `table` at the end of its file; a first run has none and stays one.
    #[must_use]
    pub fn with_table(&self, table: &str) -> Self {
        self.text().map_or(Self::FirstRun, |text| {
            Self::Raw(seed_text::with_table(text, table))
        })
    }
}

/// Settings seeding and app-data wiping on the crate's [`ProfileDir`].
pub trait ProfileExt {
    /// Writes (or removes) `settings.toml` as `seed` says.
    fn seed_settings(&self, seed: &SettingsSeed);

    /// Deletes everything the app persisted (settings dir with autosaves and caches, the design
    /// library with its `-wal`/`-shm` files) so the next launch starts from nothing. The app must
    /// be shut down first. Only paths inside the profile are ever touched.
    fn wipe_app_data(&self);
}

impl ProfileExt for ProfileDir {
    fn seed_settings(&self, seed: &SettingsSeed) {
        let path = harness_support::settings_path();
        if !self.contains(&path) {
            abort_run(&format!(
                "refusing to seed settings outside the profile: {}",
                path.display()
            ));
        }
        // The existing install answers the new-version question with "Don't Check": no dialog,
        // and no network request in a test run.
        let Some(content) = seed.text() else {
            // A file that cannot be removed would give the next launch an old install, so
            // only "already gone" is fine.
            if let Err(e) = fs::remove_file(&path)
                && e.kind() != std::io::ErrorKind::NotFound
            {
                abort_run(&format!("cannot remove {}: {e}", path.display()));
            }
            return;
        };
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap_or_else(|e| {
                abort_run(&format!("cannot create {}: {e}", parent.display()));
            });
        }
        fs::write(&path, content)
            .unwrap_or_else(|e| abort_run(&format!("cannot write {}: {e}", path.display())));
    }

    fn wipe_app_data(&self) {
        let settings = harness_support::settings_path();
        if let Some(dir) = settings.parent() {
            // Refuses a directory outside the profile and the profile root itself.
            self.wipe_dir(dir);
            // A wipe that left the settings folder behind is a dirty profile; the next
            // scenario would inherit its autosaves and caches.
            if self.contains(dir)
                && dir != self.root()
                && let Err(message) = left_behind(&[dir.to_path_buf()])
            {
                abort_run(&message);
            }
        }
        let database = harness_support::database_path();
        if self.contains(&database) {
            for suffix in ["", "-wal", "-shm", "-journal"] {
                let mut name = database.clone().into_os_string();
                name.push(suffix);
                let _ = self.wipe_file(&PathBuf::from(name));
            }
            // A connection a previous launch leaked (a thread or a timer still holding it) keeps
            // the file locked on Windows, and the next scenario would silently inherit its rows.
            // Move to a fresh working directory instead, so the next launch opens a new, empty
            // database, and say so.
            if database.exists() {
                let n = FRESH_CWDS.fetch_add(1, Ordering::Relaxed) + 1;
                let fresh = self.root().join(format!("{CWD_DIR}-{n}"));
                match fs::create_dir_all(&fresh).and_then(|()| std::env::set_current_dir(&fresh)) {
                    // Said once; `print_shutdown_summary` counts the later moves.
                    Ok(()) if n == 1 => println!(
                        "uiprobe:   the database {} is still locked by an earlier launch; \
                         continuing in {} (later moves are counted at the end)",
                        database.display(),
                        fresh.display()
                    ),
                    Ok(()) => {}
                    Err(e) => abort_run(&format!(
                        "the database {} is locked and no fresh working directory could be \
                         entered: {e}",
                        database.display()
                    )),
                }
            }
        }
    }
}

/// `Err` naming the first of `paths` that still exists after a wipe (the harness fails
/// on a dirty profile instead of tolerating the failed delete).
///
/// # Errors
///
/// The first path that still exists.
pub fn left_behind(paths: &[PathBuf]) -> Result<(), String> {
    paths
        .iter()
        .find(|path| path.exists())
        .map_or(Ok(()), |path| {
            Err(format!(
                "the wipe left {} in the profile; the next launch would inherit it",
                path.display()
            ))
        })
}

/// Joins the process HDR decoder and prints the survivor and locked-database summary.
/// Called once at final harness teardown, before the profile restores the environment.
pub fn print_shutdown_summary() {
    if let Err(why) = finish_hdr_queue() {
        // Exit before the profile restores the process environment under a surviving thread.
        abort_run(why);
    }
    let survivors = harness_support::shutdowns_with_survivors();
    if survivors > 0 {
        println!(
            "uiprobe: {survivors} shutdown(s) left the main window or the design library \
             handle alive (see the 'after shutdown' lines above for the first ones)"
        );
    }
    let moves = FRESH_CWDS.load(Ordering::Relaxed);
    if moves > 0 {
        println!(
            "uiprobe: the database was still locked after {moves} shutdown(s); each time \
             the run continued in a fresh working directory"
        );
    }
    #[cfg(target_os = "linux")]
    linux_tasks::require_caller_alone();
}

#[cfg(target_os = "linux")]
mod linux_tasks {
    use std::{
        collections::BTreeMap,
        ffi::OsStr,
        fmt, fs, io,
        num::NonZeroU32,
        thread,
        time::{Duration, Instant},
    };

    use uiprobe::profile::abort_run;

    const TASKS: &str = "/proc/self/task";
    const WAIT_LIMIT: Duration = Duration::from_secs(2);
    const POLL_INTERVAL: Duration = Duration::from_millis(20);

    #[derive(Debug)]
    struct Snapshot {
        listed: usize,
        caller_present: bool,
        kernel_count: usize,
        categories: BTreeMap<&'static str, usize>,
    }

    impl Snapshot {
        const fn caller_only(&self) -> bool {
            self.caller_present && self.listed == 1 && self.kernel_count == 1
        }
    }

    impl fmt::Display for Snapshot {
        fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
            let others = self.listed - usize::from(self.caller_present);
            write!(
                out,
                "{others} other listed task(s), {} task(s) listed, caller present: {}, kernel count: {}",
                self.listed, self.caller_present, self.kernel_count,
            )?;
            for (category, count) in &self.categories {
                write!(out, ", {category}: {count}")?;
            }
            Ok(())
        }
    }

    pub(super) fn require_caller_alone() {
        let caller = caller_id().unwrap_or_else(|why| {
            abort_run(&format!(
                "profile restoration refused: cannot identify the calling task from /proc/thread-self: {why}"
            ))
        });
        let start = Instant::now();
        match wait_for_caller(|| snapshot(caller), || start.elapsed(), thread::sleep) {
            Ok((initial, final_snapshot)) => {
                println!(
                    "uiprobe: final Linux task check (initial: {initial}; final: {final_snapshot})"
                );
            }
            Err(why) => abort_run(&format!(
                "profile restoration refused: {why}. Check /proc access or join the surviving worker owners before final teardown."
            )),
        }
    }

    fn wait_for_caller(
        mut observe: impl FnMut() -> io::Result<Snapshot>,
        mut elapsed: impl FnMut() -> Duration,
        mut pause: impl FnMut(Duration),
    ) -> Result<(String, Snapshot), String> {
        let mut current = observe().map_err(|why| {
            format!("cannot read the initial Linux task census (initial and final counts unavailable): {why}")
        })?;
        let initial = current.to_string();
        let mut previous_ready = false;
        loop {
            let ready = current.caller_only();
            // The final sample is a fresh census. A task disappearing during the preceding
            // scan or a partial list with a disagreeing kernel count cannot open the gate.
            if ready && previous_ready {
                return Ok((initial, current));
            }
            let remaining = WAIT_LIMIT.saturating_sub(elapsed());
            if remaining.is_zero() {
                return Err(format!(
                    "Linux tasks did not quiesce within {} ms (initial: {initial}; final: {current})",
                    WAIT_LIMIT.as_millis()
                ));
            }
            if !ready {
                pause(remaining.min(POLL_INTERVAL));
            }
            previous_ready = ready;
            current = observe().map_err(|why| {
                format!("cannot read the final Linux task census (initial: {initial}; last complete: {current}; final count unavailable): {why}")
            })?;
        }
    }

    fn caller_id() -> io::Result<NonZeroU32> {
        let link = fs::read_link("/proc/thread-self")?;
        parse_task_id(link.file_name().and_then(OsStr::to_str))
    }

    fn parse_task_id(name: Option<&str>) -> io::Result<NonZeroU32> {
        name.and_then(|name| name.parse().ok())
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "invalid Linux task ID"))
    }

    fn snapshot(caller: NonZeroU32) -> io::Result<Snapshot> {
        let entries = fs::read_dir(TASKS)?.map(|entry| {
            let name = entry?.file_name();
            parse_task_id(name.to_str())
        });
        census(entries, caller, task_category, || {
            // Cross-check after reading the directory. Keep an entry that exits while its
            // name is read in the census and take a new census on the next poll.
            parse_thread_count(&fs::read_to_string("/proc/self/status")?)
        })
    }

    fn census(
        entries: impl Iterator<Item = io::Result<NonZeroU32>>,
        caller: NonZeroU32,
        mut category_of: impl FnMut(NonZeroU32) -> &'static str,
        kernel_count: impl FnOnce() -> io::Result<usize>,
    ) -> io::Result<Snapshot> {
        let mut listed = 0;
        let mut caller_present = false;
        let mut categories = BTreeMap::new();
        for entry in entries {
            let tid = entry?;
            listed += 1;
            if tid == caller {
                caller_present = true;
            } else {
                *categories.entry(category_of(tid)).or_default() += 1;
            }
        }
        Ok(Snapshot {
            listed,
            caller_present,
            kernel_count: kernel_count()?,
            categories,
        })
    }

    fn parse_thread_count(status: &str) -> io::Result<usize> {
        status
            .lines()
            .find_map(|line| line.strip_prefix("Threads:"))
            .and_then(|value| value.trim().parse().ok())
            .filter(|&count| count > 0)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "missing or invalid Threads count",
                )
            })
    }

    fn task_category(tid: NonZeroU32) -> &'static str {
        match fs::read_to_string(format!("{TASKS}/{tid}/comm")) {
            Ok(name) => known_category(name.strip_suffix('\n').unwrap_or(&name)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => "exited during scan",
            Err(_) => "name unreadable",
        }
    }

    // Linux limits comm to 15 bytes. These labels classify observed names only and
    // disclose neither arbitrary thread names nor task IDs.
    fn known_category(name: &str) -> &'static str {
        match name {
            "optimize-search" | "optimize-progre" => "optimize worker",
            "compare-pattern" | "compare-tilt" => "compare worker",
            "preview-image-d" | "history-thumbna" => "preview worker",
            "hdr-decode" => "HDR worker",
            "settings-writer" => "settings writer",
            "render" | "display" => "viewport worker",
            _ => "other worker",
        }
    }

    #[cfg(test)]
    mod tests {
        use std::cell::Cell;

        use super::*;

        const CALLER: NonZeroU32 = NonZeroU32::new(23).unwrap();

        fn sample(ids: &[u32], kernel_count: usize) -> io::Result<Snapshot> {
            census(
                ids.iter().map(|&id| Ok(NonZeroU32::new(id).unwrap())),
                CALLER,
                |_| known_category("optimize-search"),
                || Ok(kernel_count),
            )
        }

        fn simulate(
            observe: impl FnMut() -> io::Result<Snapshot>,
        ) -> (Result<(String, Snapshot), String>, Duration) {
            let time = Cell::new(Duration::ZERO);
            let result =
                wait_for_caller(observe, || time.get(), |pause| time.set(time.get() + pause));
            (result, time.get())
        }

        #[test]
        fn verifies_the_only_caller_twice_without_waiting() {
            let mut scans = 0;
            let (result, elapsed) = simulate(|| {
                scans += 1;
                sample(&[23], 1)
            });
            assert!(result.unwrap().1.caller_only());
            assert_eq!(scans, 2);
            assert_eq!(elapsed, Duration::ZERO);
        }

        #[test]
        fn waits_for_exiting_workers_and_reports_initial_and_final_counts() {
            let mut scans =
                [(&[23, 24][..], 2), (&[23, 24], 1), (&[23], 1), (&[23], 1)].into_iter();
            let (result, elapsed) = simulate(|| {
                let (ids, count) = scans.next().unwrap();
                sample(ids, count)
            });
            let (initial, end) = result.unwrap();
            assert!(initial.contains("1 other listed task(s)"));
            assert!(initial.contains("optimize worker: 1"));
            assert!(end.to_string().contains("0 other listed task(s)"));
            assert_eq!(elapsed, POLL_INTERVAL * 2);
            assert_eq!(scans.count(), 0);
        }

        #[test]
        fn live_workers_time_out_with_the_latest_counts() {
            let (result, elapsed) = simulate(|| sample(&[23, 24, 25], 3));
            let message = result.unwrap_err();
            assert_eq!(elapsed, WAIT_LIMIT);
            assert!(message.contains("initial: 2 other listed task(s)"));
            assert!(message.contains("final: 2 other listed task(s)"));
        }

        #[test]
        fn empty_or_mismatched_censuses_never_establish_quiescence() {
            for ids in [&[][..], &[24]] {
                let (result, elapsed) = simulate(|| sample(ids, 1));
                assert!(result.unwrap_err().contains("caller present: false"));
                assert_eq!(elapsed, WAIT_LIMIT);
            }
        }

        #[test]
        fn the_safety_recheck_rejects_an_incomplete_singleton() {
            let mut counts = [1, 2, 1, 1].into_iter();
            let (result, elapsed) = simulate(|| sample(&[23], counts.next().unwrap()));
            assert!(result.unwrap().1.caller_only());
            assert_eq!(elapsed, POLL_INTERVAL);
            assert_eq!(counts.count(), 0);
        }

        #[test]
        fn unreadable_census_refuses_even_during_the_safety_recheck() {
            let unreadable = || io::Error::from(io::ErrorKind::PermissionDenied);
            let (result, elapsed) = simulate(|| Err(unreadable()));
            assert!(
                result
                    .unwrap_err()
                    .contains("initial and final counts unavailable")
            );
            assert_eq!(elapsed, Duration::ZERO);

            let mut scans = [
                sample(&[23], 1),
                census(
                    [Ok(CALLER), Err(unreadable())].into_iter(),
                    CALLER,
                    |_| unreachable!("only the calling task was readable"),
                    || unreachable!("a partial enumeration must fail before checking the count"),
                ),
            ]
            .into_iter();
            let (result, elapsed) = simulate(|| scans.next().unwrap());
            assert!(result.unwrap_err().contains("final count unavailable"));
            assert_eq!(elapsed, Duration::ZERO);
        }

        #[test]
        fn task_metadata_requires_positive_counts_and_does_not_disclose_unknown_names() {
            assert_eq!(parse_task_id(Some("23")).unwrap(), CALLER);
            assert!(parse_task_id(Some("0")).is_err());
            assert!(parse_task_id(None).is_err());
            assert_eq!(parse_thread_count("Tgid:\t1\nThreads:\t2\n").unwrap(), 2);
            for status in ["", "Threads:\t0", "Threads:\t?"] {
                assert!(parse_thread_count(status).is_err());
            }
            assert_eq!(known_category("history-thumbna"), "preview worker");
            assert_eq!(known_category("arbitrary name"), "other worker");
        }
    }
}
