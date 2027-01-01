//! The certificate bundles under the settings directory.
//!
//! Prefixes recognize old settings paths. Only v2 bundles made by a staging attempt have
//! deletion authority. Shared bundle leases protect current settings and staged attempts,
//! and cleanup needs the exclusive lease and the original ownership record.

use crate::{gui::thread_start::start_thread, live_marker::LiveMarker};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    thread::JoinHandle,
    time::{Duration, SystemTime},
};

mod owned;

use owned::{Directory, PREFIX, RANDOM_BYTES, generated_name, lock_legacy_marker};
pub(super) use owned::{Files, Ownership, regular};

/// The folder under the settings folder that holds the certificate folders.
pub(super) const BUNDLES_DIR_NAME: &str = "worker-certs";

/// How old an unused and unnamed bundle must be before the sweep removes it.
const ORPHAN_AGE: Duration = Duration::from_hours(24);

/// Whether the final part resembles a path this app has stored, including Windows short names.
/// This test has no authority to adopt or delete a directory.
pub(super) fn may_be_ours(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.get(..3))
        .is_some_and(|start| {
            start.eq_ignore_ascii_case("v1-") || start.eq_ignore_ascii_case(PREFIX)
        })
}

/// The folder name when `path` resembles a managed path, however it is spelled.
pub(super) fn managed_name(path: &Path, root: &Path) -> Option<String> {
    if !may_be_ours(path) {
        return None;
    }
    let last_part = |path: &Path| {
        path.file_name()
            .and_then(|name| name.to_str())
            .map(str::to_owned)
    };
    // The resolved name comes first: the typed one can differ in case or be a short name.
    if let (Ok(resolved), Ok(resolved_root)) = (fs::canonicalize(path), fs::canonicalize(root)) {
        let inside = resolved.parent() == Some(resolved_root.as_path()) && may_be_ours(&resolved);
        return if inside { last_part(&resolved) } else { None };
    }
    if path.parent() == Some(root) {
        last_part(path)
    } else {
        None
    }
}

pub(super) fn create_attempt(settings_dir: &Path) -> io::Result<(PathBuf, Ownership)> {
    let path = settings_dir.join(BUNDLES_DIR_NAME);
    fs::create_dir_all(&path)?;
    let root = Directory::open(&path)?;
    let mut builder = tempfile::Builder::new();
    builder.prefix(PREFIX).rand_bytes(RANDOM_BYTES);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        builder.permissions(fs::Permissions::from_mode(0o700));
    }
    // From creation onward only the owned-file cleanup may remove this folder.
    let attempt = builder.tempdir_in(&path)?.keep();
    root.check()?;
    let dir = Directory::open(&attempt)?;
    let ownership = Ownership::create(root, dir)?;
    Ok((attempt, ownership))
}

/// The id used by older builds to keep the bundle they use.
fn marker_id(name: &str) -> String {
    format!("{name}.{}", std::process::id())
}

fn lock_legacy_markers(root: &Directory, name: &str) -> io::Result<Vec<fs::File>> {
    root.check()?;
    let mut locks = Vec::new();
    let prefix = format!(".pleochroma-live-{name}.").to_ascii_lowercase();
    for entry in fs::read_dir(root.path())? {
        let entry = entry?;
        let file = entry.file_name();
        let file = file
            .to_str()
            .ok_or_else(|| io::Error::other("A certificate folder entry is not Unicode."))?;
        let lower = file.to_ascii_lowercase();
        let Some(file) = lower.strip_prefix(&prefix) else {
            continue;
        };
        let pid = file
            .strip_suffix(".lock")
            .and_then(|pid| pid.parse::<u32>().ok());
        if pid.is_none() {
            return Err(io::Error::other(
                "A legacy certificate marker is not recognized.",
            ));
        }
        locks.push(lock_legacy_marker(&entry.path())?);
    }
    root.check()?;
    Ok(locks)
}

// Failed protection must also stop cleanup by another window in this process.
static UNPROTECTED: Mutex<BTreeMap<PathBuf, usize>> = Mutex::new(BTreeMap::new());

struct Unprotected(PathBuf);

impl Unprotected {
    fn new(root: &Path) -> Self {
        let path = fs::canonicalize(root).unwrap_or_else(|_| root.to_owned());
        let mut roots = UNPROTECTED.lock().unwrap_or_else(PoisonError::into_inner);
        *roots.entry(path.clone()).or_default() += 1;
        drop(roots);
        Self(path)
    }
}

impl Drop for Unprotected {
    fn drop(&mut self) {
        let mut roots = UNPROTECTED.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(count) = roots.get_mut(&self.0) {
            *count -= 1;
            if *count == 0 {
                roots.remove(&self.0);
            }
        }
    }
}

struct Held {
    name: String,
    _ownership: Option<Ownership>,
    _legacy: Option<LiveMarker>,
    unprotected: Option<Unprotected>,
}

/// The certificate folders of one settings folder, as one window uses them.
/// Operations that ask the disk run on a worker or the settings writer.
pub struct BundleFolders {
    root: PathBuf,
    held: Mutex<Option<Held>>,
}

impl BundleFolders {
    /// The folders under `settings_dir`. Nothing is read or made.
    #[must_use]
    pub fn new(settings_dir: &Path) -> Self {
        Self {
            root: settings_dir.join(BUNDLES_DIR_NAME),
            held: Mutex::new(None),
        }
    }

    fn name_of(&self, cert_dir: &str) -> Option<String> {
        let path = Path::new(cert_dir);
        // An existing endpoint may use a link whose own name is unrelated to the bundle.
        // Resolve it for protection. Retirement still checks the original directory spelling.
        if let (Ok(real), Ok(root)) = (fs::canonicalize(path), fs::canonicalize(&self.root)) {
            if real.parent() == Some(root.as_path()) && may_be_ours(&real) {
                return real.file_name()?.to_str().map(str::to_owned);
            }
            return None;
        }
        managed_name(path, &self.root)
    }

    pub(super) fn staging_matches(&self, path: &Path, saved: &str) -> bool {
        let Some(name) = self.name_of(saved) else {
            return false;
        };
        managed_name(path, &self.root).as_deref() == Some(name.as_str())
    }

    pub(super) fn hold_staged(&self, ownership: Ownership) {
        *self.held.lock().unwrap_or_else(PoisonError::into_inner) = Some(Held {
            name: ownership.name().to_owned(),
            _ownership: Some(ownership),
            _legacy: None,
            unprotected: None,
        });
    }

    /// Holds the current folder before letting go of the preceding one.
    pub(super) fn hold(&self, cert_dir: Option<&str>) {
        let name = cert_dir.and_then(|dir| self.name_of(dir));
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        if held.as_ref().is_some_and(|held| {
            name.as_deref() == Some(held.name.as_str()) && held.unprotected.is_none()
        }) {
            return;
        }
        *held = name.map(|name| self.protect(name));
    }

    fn protect(&self, name: String) -> Held {
        let mut unprotected = None;
        if generated_name(&name) {
            let protection = Unprotected::new(&self.root);
            match Ownership::shared(&self.root, &self.root.join(&name)) {
                Ok(ownership) => {
                    return Held {
                        name,
                        _ownership: Some(ownership),
                        _legacy: None,
                        unprotected: None,
                    };
                }
                Err(error) => {
                    tracing::warn!(%error, "The active certificate bundle could not be locked. Automatic cleanup is paused.");
                    unprotected = Some(protection);
                }
            }
        }
        // Keep the older process marker where possible, including when a v2 lease was refused.
        let legacy = Directory::open(&self.root)
            .and_then(|_| Directory::open(&self.root.join(&name)))
            .and_then(|_| LiveMarker::hold(&self.root, &marker_id(&name)))
            .ok();
        Held {
            name,
            _ownership: None,
            _legacy: legacy,
            unprotected,
        }
    }

    fn delete(
        root: &Directory,
        name: &str,
        spelling: Option<&Path>,
        sweep_at: Option<SystemTime>,
    ) -> bool {
        if !generated_name(name) {
            return false;
        }
        let attempt = || {
            root.check()?;
            let canonical = fs::canonicalize(root.path())?;
            let unprotected = UNPROTECTED.lock().unwrap_or_else(PoisonError::into_inner);
            if unprotected.contains_key(&canonical) || unprotected.contains_key(root.path()) {
                return Err(io::Error::from(io::ErrorKind::WouldBlock));
            }
            let dir = Directory::open(&root.path().join(name))?;
            if let Some(other) = spelling
                && !dir.same_directory(&Directory::open(other)?)
            {
                return Err(io::Error::other("The selected certificate folder changed."));
            }
            let result = Ownership::remove_saved(root, &dir, sweep_at);
            drop(unprotected);
            result
        };
        match attempt() {
            Ok(()) => true,
            Err(error) => {
                tracing::debug!(%error, "The certificate bundle was kept because safe cleanup could not be confirmed.");
                false
            }
        }
    }

    /// Retires a recognized and proven bundle when no current setting or lease holds it.
    pub(super) fn retire(&self, old: &str, current: Option<&str>) {
        let Some(name) = self.name_of(old) else {
            return;
        };
        let still_named = current
            .and_then(|dir| self.name_of(dir))
            .is_some_and(|current| current.eq_ignore_ascii_case(&name));
        if !still_named && let Ok(root) = Directory::open(&self.root) {
            Self::delete(&root, &name, Some(Path::new(old)), None);
        }
    }

    /// Removes only proven bundles older than a day whose settings and leases are gone.
    pub(super) fn sweep(&self, saved: Option<&str>, now: SystemTime) -> usize {
        let named = saved.and_then(|dir| self.name_of(dir));
        let Ok(root) = Directory::open(&self.root) else {
            return 0;
        };
        let Ok(entries) =
            fs::read_dir(&self.root).and_then(Iterator::collect::<io::Result<Vec<_>>>)
        else {
            return 0;
        };
        if root.check().is_err() {
            return 0;
        }
        entries
            .iter()
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| {
                generated_name(name)
                    && !named.as_ref().is_some_and(|n| n.eq_ignore_ascii_case(name))
            })
            .filter(|name| Self::delete(&root, name, None, Some(now)))
            .count()
    }
}

/// Starts the upkeep on a worker, first holding any saved endpoint, then sweeping if asked.
///
/// # Errors
///
/// The system refused the thread.
pub fn start_upkeep(
    folders: Arc<BundleFolders>,
    saved: Option<String>,
    sweep_at: Option<SystemTime>,
) -> io::Result<JoinHandle<usize>> {
    start_thread("remote-certificates", move || {
        folders.hold(saved.as_deref());
        sweep_at.map_or(0, |now| folders.sweep(saved.as_deref(), now))
    })
}

#[cfg(test)]
mod tests {
    use super::{
        super::{StagedBundle, fixture::claimed_fixture, write_bundle},
        *,
    };
    use crate::harness_support::refuse_next_thread;

    const HOUR: Duration = Duration::from_hours(1);

    fn owned(settings: &Path) -> PathBuf {
        let bundle = write_bundle(&claimed_fixture(), settings).unwrap();
        let path = bundle.path().to_owned();
        bundle.keep();
        path
    }

    fn text(path: &Path) -> &str {
        path.to_str().unwrap()
    }

    fn name(path: &Path) -> &str {
        path.file_name().unwrap().to_str().unwrap()
    }

    fn legacy_marker(root: &Path, path: &Path) -> LiveMarker {
        // The real lock is held on the marker of another process.
        LiveMarker::hold(root, &format!("{}.1", name(path))).unwrap()
    }

    #[test]
    fn a_folder_another_window_uses_is_spared_until_it_closes() {
        let settings = tempfile::tempdir().unwrap();
        let root = settings.path().join(BUNDLES_DIR_NAME);
        let old = owned(settings.path());
        let marker = legacy_marker(&root, &old);
        let folders = BundleFolders::new(settings.path());
        folders.retire(text(&old), None);
        assert!(old.is_dir());
        drop(marker);
        let first = BundleFolders::new(settings.path());
        let second = BundleFolders::new(settings.path());
        first.hold(Some(text(&old)));
        second.hold(Some(text(&old)));
        first.hold(None);
        folders.retire(text(&old), None);
        assert!(old.is_dir(), "the second holder has the same process ID");
        second.hold(None);
        folders.retire(text(&old), None);
        assert!(!old.exists());
    }

    #[test]
    fn the_sweep_removes_only_old_folders_nobody_names() {
        let settings = tempfile::tempdir().unwrap();
        let root = settings.path().join(BUNDLES_DIR_NAME);
        let saved = owned(settings.path());
        let held = owned(settings.path());
        let legacy_held = owned(settings.path());
        let orphan = owned(settings.path());
        let other = root.join("worker");
        fs::create_dir(&other).unwrap();
        let file = root.join("v2-file");
        fs::write(&file, "a file").unwrap();
        let folders = BundleFolders::new(settings.path());
        folders.hold(Some(text(&held)));
        let _marker = legacy_marker(&root, &legacy_held);
        let attempt = StagedBundle::prepare(settings.path()).unwrap();
        let all = [&saved, &held, &legacy_held, &orphan, &other];
        for now in [SystemTime::now() + 23 * HOUR, SystemTime::now() - HOUR] {
            assert_eq!(folders.sweep(Some(text(&saved)), now), 0);
            assert!(all.iter().all(|path| path.is_dir()));
        }
        assert_eq!(
            folders.sweep(Some(text(&saved)), SystemTime::now() + 25 * HOUR),
            1
        );
        assert!(!orphan.exists());
        for kept in [&saved, &held, &legacy_held, &other] {
            assert!(kept.is_dir(), "{kept:?}");
        }
        assert!(attempt.path().is_dir());
        assert!(file.is_file());
    }

    #[test]
    fn a_refused_upkeep_is_an_error_and_the_next_one_runs() {
        let settings = tempfile::tempdir().unwrap();
        let saved = owned(settings.path());
        let orphan = owned(settings.path());
        let folders = Arc::new(BundleFolders::new(settings.path()));
        let late = SystemTime::now() + 25 * HOUR;
        let start = |sweep_at| {
            start_upkeep(
                Arc::clone(&folders),
                Some(text(&saved).to_owned()),
                sweep_at,
            )
        };
        let fault = refuse_next_thread("remote-certificates");
        assert!(start(Some(late)).is_err());
        assert!(fault.reached());
        assert!(saved.is_dir() && orphan.is_dir());
        assert_eq!(start(None).unwrap().join().unwrap(), 0);
        let other = BundleFolders::new(settings.path());
        other.retire(text(&saved), None);
        assert!(saved.is_dir() && orphan.is_dir());
        assert_eq!(start(Some(late)).unwrap().join().unwrap(), 1);
        assert!(saved.is_dir());
        assert!(!orphan.exists());
    }

    #[test]
    fn a_path_spelled_another_way_still_names_the_folder_in_use() {
        let settings = tempfile::tempdir().unwrap();
        let plain = owned(settings.path());
        let other_way = plain
            .with_file_name("..")
            .join(BUNDLES_DIR_NAME)
            .join(name(&plain));
        let folders = BundleFolders::new(settings.path());
        folders.retire(text(&plain), Some(text(&other_way)));
        folders.retire(text(&other_way), Some(text(&plain)));
        let late = SystemTime::now() + 25 * HOUR;
        assert_eq!(folders.sweep(Some(text(&other_way)), late), 0);
        folders.hold(Some(text(&other_way)));
        assert_eq!(folders.sweep(None, late), 0);
        folders.hold(None);
        folders.retire(text(&other_way), Some("/home/a/certs"));
        assert!(!plain.exists());
    }

    #[test]
    fn cleanup_preserves_unmarked_versions_and_inventories_with_extras() {
        let settings = tempfile::tempdir().unwrap();
        let root = settings.path().join(BUNDLES_DIR_NAME);
        let donor = owned(settings.path());
        let marked_with_file = owned(settings.path());
        let marked_with_dir = owned(settings.path());
        fs::write(marked_with_file.join("notes.txt"), "keep this").unwrap();
        fs::create_dir(marked_with_dir.join("notes")).unwrap();
        fs::write(marked_with_dir.join("notes/keep.txt"), "keep this too").unwrap();
        let legacy = root.join("v1-legacy");
        let impostor = root.join("v2-0123456789abcdef");
        let copied = root.join("v2-abcdefghijklmnop");
        let unknown_version = root.join("v3-abcdefghijklmnop");
        for path in [&legacy, &impostor, &copied, &unknown_version] {
            fs::create_dir(path).unwrap();
            for member in owned::CERTIFICATES {
                fs::copy(donor.join(member), path.join(member)).unwrap();
            }
        }
        fs::copy(donor.join(owned::OWNER), copied.join(owned::OWNER)).unwrap();
        assert_eq!(
            super::super::check_cert_folder(&legacy, None, settings.path()),
            Ok(super::super::FolderUse::Other),
            "an unmarked legacy folder remains usable"
        );
        let folders = BundleFolders::new(settings.path());
        let preserved = [
            &legacy,
            &impostor,
            &copied,
            &unknown_version,
            &marked_with_file,
            &marked_with_dir,
        ];
        for path in preserved {
            folders.retire(text(path), None);
            assert!(path.join("client.key").is_file(), "{path:?}");
        }
        assert_eq!(
            folders.sweep(Some(text(&donor)), SystemTime::now() + 25 * HOUR),
            0
        );
        for path in preserved {
            assert!(path.join("client.key").is_file(), "{path:?}");
        }
        assert_eq!(
            fs::read_to_string(marked_with_file.join("notes.txt")).unwrap(),
            "keep this"
        );
        assert_eq!(
            fs::read_to_string(marked_with_dir.join("notes/keep.txt")).unwrap(),
            "keep this too"
        );
    }

    #[test]
    fn a_recreated_path_cannot_reuse_the_original_ownership_record() {
        let settings = tempfile::tempdir().unwrap();
        let path = owned(settings.path());
        let original = path.with_file_name("original");
        fs::rename(&path, &original).unwrap();
        fs::create_dir(&path).unwrap();
        for entry in fs::read_dir(&original).unwrap() {
            let entry = entry.unwrap();
            fs::copy(entry.path(), path.join(entry.file_name())).unwrap();
        }
        let folders = BundleFolders::new(settings.path());
        folders.retire(text(&path), None);
        assert_eq!(folders.sweep(None, SystemTime::now() + 25 * HOUR), 0);
        assert!(path.join("client.key").is_file());
        assert!(original.join("client.key").is_file());
    }

    #[test]
    fn unverified_lock_ownership_defers_cleanup_until_the_active_view_releases_it() {
        let settings = tempfile::tempdir().unwrap();
        let path = owned(settings.path());
        let root = path.parent().unwrap();
        let mut locks = fs::read_dir(root).unwrap().filter_map(|entry| {
            let path = entry.unwrap().path();
            path.is_file().then_some(path)
        });
        let lock = locks.next().unwrap();
        assert!(locks.next().is_none());
        let held = BundleFolders::new(settings.path());
        let cleanup = BundleFolders::new(settings.path());
        let aside = root.join("lock-aside");
        fs::rename(&lock, &aside).unwrap();
        held.hold(Some(text(&path)));
        fs::rename(&aside, &lock).unwrap();
        cleanup.retire(text(&path), None);
        assert_eq!(cleanup.sweep(None, SystemTime::now() + 25 * HOUR), 0);
        assert!(path.join("client.key").is_file());
        held.hold(None);
        cleanup.retire(text(&path), None);
        assert!(!path.exists());
    }

    #[cfg(unix)]
    #[test]
    fn cleanup_refuses_links_in_a_bundle_and_keeps_a_bundle_used_through_an_alias() {
        use std::os::unix::fs::symlink;

        let settings = tempfile::tempdir().unwrap();
        let path = owned(settings.path());
        let alias = settings.path().join("office");
        symlink(&path, &alias).unwrap();
        let active = BundleFolders::new(settings.path());
        let other = BundleFolders::new(settings.path());
        let late = SystemTime::now() + 25 * HOUR;
        assert_eq!(other.sweep(Some(text(&alias)), late), 0);
        active.hold(Some(text(&alias)));
        assert_eq!(other.sweep(None, late), 0);
        active.hold(None);
        other.retire(text(&alias), None);
        assert!(path.is_dir(), "an alias does not grant deletion authority");
        let outside = settings.path().join("outside");
        fs::write(&outside, "original").unwrap();
        fs::remove_file(path.join("ca.pem")).unwrap();
        symlink(&outside, path.join("ca.pem")).unwrap();
        other.retire(text(&path), None);
        assert_eq!(other.sweep(None, late), 0);
        assert!(path.join("client.key").is_file());
        assert_eq!(fs::read_to_string(outside).unwrap(), "original");
    }

    #[cfg(unix)]
    #[test]
    fn cleanup_refuses_linked_bundles_and_a_linked_root() {
        use std::os::unix::fs::symlink;

        let settings = tempfile::tempdir().unwrap();
        let path = owned(settings.path());
        let root = path.parent().unwrap();
        let moved = root.join("moved");
        fs::rename(&path, &moved).unwrap();
        symlink(&moved, &path).unwrap();
        let folders = BundleFolders::new(settings.path());
        folders.retire(text(&path), None);
        assert_eq!(folders.sweep(None, SystemTime::now() + 25 * HOUR), 0);
        assert!(moved.join("client.key").is_file());
        fs::remove_file(&path).unwrap();
        fs::rename(&moved, &path).unwrap();

        let relocated = settings.path().join("relocated");
        fs::rename(root, &relocated).unwrap();
        symlink(&relocated, root).unwrap();
        folders.retire(text(&path), None);
        assert_eq!(folders.sweep(None, SystemTime::now() + 25 * HOUR), 0);
        assert!(relocated.join(name(&path)).join("client.key").is_file());
    }
}
