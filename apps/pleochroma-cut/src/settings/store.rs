//! Load/save the settings TOML file.
//!
//! Startup can use session defaults for every failure. Only a new or successfully
//! loaded settings file is writable until recovery verifies a backup.

mod merge;
mod publication;
mod reading;
mod records;
mod recovery;

use super::model::{
    AppSettings, DEFAULT_PATH_CACHE_DISK_LIMIT_GB, SettingsFile, clamp_path_cache_disk_limit_gb,
    normalization::Corrections,
};
pub use merge::SettingsWriteError;
#[cfg(test)]
pub(super) use merge::RecordList;
pub(super) use merge::{
    HeldRecord, RemoteSave, Saved, accept_corrections, base_after, commit, commit_remote,
};
use pleochroma::renderer::gpu_driver::user_folder;
use pleochroma_editor::preferences::normalize_ui_scale_percent;
use publication::{Destination, claim, publish};
use reading::{DocumentProblem, Reading, read_document};
pub use recovery::{RecoveryBackup, SettingsLoadOutcome};
use recovery::{confirmed_absent, load_from};
use std::{
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};
use tracing::{info, warn};

// This crate's own app folder. Kept apart from the older app's folder so the two binaries
// can be installed side by side without one silently overwriting the other's settings.
const APP_DIR_NAME: &str = "pleochroma-cut";
/// The app-dir name of the legacy `diagram-gui` viewer, read only by
/// [`migrate_legacy_settings_if_needed`]. Must differ from [`APP_DIR_NAME`]: equal names would
/// copy the file onto itself.
const LEGACY_APP_DIR_NAME: &str = "diagram-gui";
const SETTINGS_FILE_NAME: &str = "settings.toml";
/// The folder of persisted path caches, beside the settings file.
const RENDER_CACHE_DIR_NAME: &str = "render_cache";
/// The design library's file name.
const LIBRARY_FILE_NAME: &str = "facet_diagrams.sqlite";
/// Names a design library file to open instead of the default one.
pub const LIBRARY_PATH_ENV: &str = "PLEOCHROMA_LIBRARY";

/// Resolves `app_dir_name/settings.toml` inside the platform config directory (not
/// next to the executable, to avoid requiring write access to the install directory).
/// Shared by [`default_settings_path`] and [`legacy_settings_path`] so the two paths
/// can never disagree about where the platform config directory itself lives.
///
/// - Windows: `%APPDATA%\<app_dir_name>\settings.toml`
/// - macOS: `~/Library/Application Support/<app_dir_name>/settings.toml`
/// - Linux/other Unix: `$XDG_CONFIG_HOME/<app_dir_name>/settings.toml`, falling back to
///   `~/.config/<app_dir_name>/settings.toml`
///
/// When none of the expected environment variables names an absolute folder, uses
/// `<app_dir_name>/settings.toml` relative to the current working directory.
fn settings_path_under(app_dir_name: &str) -> PathBuf {
    platform_config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(app_dir_name)
        .join(SETTINGS_FILE_NAME)
}

/// The design library the app opens, first match wins:
///
/// 1. the file named by [`LIBRARY_PATH_ENV`];
/// 2. `facet_diagrams.sqlite` in the working directory, when that file exists (a library
///    kept beside a checkout or a portable install keeps working);
/// 3. `facet_diagrams.sqlite` beside `settings.toml` in the per-user app folder.
///
/// The working directory alone is never a place to create the library: an app started
/// from the Start menu or the Microsoft Store runs in a folder the user cannot write to
/// (the install folder or `System32`), and the library could not be created there.
#[must_use]
pub fn default_library_path() -> PathBuf {
    library_path(
        crate::harness_seams_active(),
        std::env::var_os(LIBRARY_PATH_ENV),
        std::env::current_dir().ok(),
        platform_config_dir(),
    )
}

/// [`default_library_path`] with its inputs passed in.
///
/// With the harness's seams armed the working directory's library is used and the environment is
/// ignored, so a harness run never reaches a real library.
fn library_path(
    seams_armed: bool,
    override_path: Option<OsString>,
    working_dir: Option<PathBuf>,
    config_dir: Option<PathBuf>,
) -> PathBuf {
    if seams_armed {
        return working_dir.map_or_else(
            || PathBuf::from(LIBRARY_FILE_NAME),
            |dir| dir.join(LIBRARY_FILE_NAME),
        );
    }
    library_path_from(override_path, working_dir, config_dir)
}

/// [`library_path`] for a run that the harness does not drive.
fn library_path_from(
    override_path: Option<OsString>,
    working_dir: Option<PathBuf>,
    config_dir: Option<PathBuf>,
) -> PathBuf {
    if let Some(path) = override_path.filter(|path| !path.is_empty()) {
        return PathBuf::from(path);
    }
    if let Some(local) = working_dir
        .map(|dir| dir.join(LIBRARY_FILE_NAME))
        .filter(|path| path.is_file())
    {
        return local;
    }
    config_dir.map_or_else(
        || PathBuf::from(LIBRARY_FILE_NAME),
        |dir| dir.join(APP_DIR_NAME).join(LIBRARY_FILE_NAME),
    )
}

/// This crate's own settings file path -- see [`settings_path_under`].
#[must_use]
pub fn default_settings_path() -> PathBuf {
    settings_path_under(APP_DIR_NAME)
}

/// The folder of the persisted path caches: `render_cache/` beside the settings file.
///
/// The folder is not created here; the path cache creates it when it writes its first cache.
#[must_use]
pub fn default_render_cache_dir() -> PathBuf {
    render_cache_dir_beside(&default_settings_path())
}

/// [`default_render_cache_dir`] for a given settings file (so tests can use a temp folder).
fn render_cache_dir_beside(settings_path: &Path) -> PathBuf {
    settings_path.parent().map_or_else(
        || PathBuf::from(RENDER_CACHE_DIR_NAME),
        |dir| dir.join(RENDER_CACHE_DIR_NAME),
    )
}

/// The older app's settings file, in the same platform config directory as this crate's.
/// It is the migration source for [`migrate_legacy_settings_if_needed`].
fn legacy_settings_path() -> PathBuf {
    settings_path_under(LEGACY_APP_DIR_NAME)
}

/// One-time carry-over of the older app's settings file into this crate's own file.
///
/// An existing install thus does not start blank (remote workers, cert directories, export
/// paths and presets all come across).
///
/// Call it before [`load_for_session`], with `new_path` this crate's settings path. It
/// is passed in so tests can use a temp directory.
///
/// The migration publishes a complete copy while holding the destination's writer claim.
/// A legacy file that cannot be read is left alone; the app then starts as a new install.
pub fn migrate_legacy_settings_if_needed(new_path: &Path) {
    copy_legacy_settings_if_absent(&legacy_settings_path(), new_path);
}

/// The actual copy logic behind [`migrate_legacy_settings_if_needed`], with `old_path`
/// passed in explicitly so this module's tests can exercise every branch with
/// temp-directory paths rather than touching a real `%APPDATA%`.
fn copy_legacy_settings_if_absent(old_path: &Path, new_path: &Path) {
    if !confirmed_absent(new_path) {
        return;
    }
    let bytes = match std::fs::read(old_path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return,
        Err(e) => {
            warn!(
                "Could not read legacy settings at {}: {e}",
                old_path.display()
            );
            return;
        }
    };
    if let Err(problem) = read_document(&bytes) {
        let reason = match problem {
            DocumentProblem::Corrupt => "is damaged".to_owned(),
            DocumentProblem::Incompatible(reason) => reason,
        };
        warn!(
            "The legacy settings at {} are left alone: {reason}",
            old_path.display()
        );
        return;
    }
    let result: io::Result<bool> = (|| {
        let _claim = claim(new_path)?;
        if !confirmed_absent(new_path) {
            return Ok(false);
        }
        publish::<io::Error>(new_path, &bytes, Destination::Absent, || Ok(()))?;
        Ok(true)
    })();
    match result {
        Ok(true) => info!(
            "Migrated settings from the legacy config at {} to {}.",
            old_path.display(),
            new_path.display()
        ),
        Ok(false) => (),
        Err(e) => warn!(
            "Could not copy legacy settings from {} to {}; starting with defaults \
             instead: {e}",
            old_path.display(),
            new_path.display()
        ),
    }
}

fn platform_config_dir() -> Option<PathBuf> {
    config_dir_from(
        std::env::consts::OS,
        std::env::var_os("APPDATA"),
        std::env::var_os("XDG_CONFIG_HOME"),
        std::env::var_os("HOME"),
    )
}

/// [`platform_config_dir`] of the system `os` (as [`std::env::consts::OS`] names it).
fn config_dir_from(
    os: &str,
    app_data: Option<OsString>,
    xdg_config_home: Option<OsString>,
    home: Option<OsString>,
) -> Option<PathBuf> {
    match os {
        "windows" => user_folder(app_data),
        "macos" => user_folder(home).map(|home| home.join("Library").join("Application Support")),
        _ => user_folder(xdg_config_home)
            .or_else(|| user_folder(home).map(|home| home.join(".config"))),
    }
}

/// The defaults for a settings file that EXISTED but could not be used (corrupt, or
/// unreadable): [`SettingsFile::default`], except that its owner is no newcomer, so they
/// keep the full interface and get no welcome tour. Only an absent file is a new install.
fn defaults_for_existing_install() -> SettingsFile {
    SettingsFile {
        settings: AppSettings::of_existing_install(),
        ..SettingsFile::default()
    }
}

/// The saved interface scale in percent (`0` = Automatic), read straight from the settings
/// file before anything else starts.
///
/// The scale must reach `SLINT_SCALE_FACTOR` before the first window is created, earlier
/// than [`load_for_session`]. This reads only that field, so it needs no model and never
/// fails: anything missing or unusable gives `0`.
#[must_use]
pub fn peek_ui_scale_percent() -> u16 {
    peek_ui_scale_percent_at(&default_settings_path())
}

/// [`peek_ui_scale_percent`] for an explicit `path`, so the tests can point it anywhere.
fn peek_ui_scale_percent_at(path: &Path) -> u16 {
    std::fs::read_to_string(path).map_or(0, |text| ui_scale_percent_in(&text))
}

/// The `[settings] ui_scale_percent` value in the settings document `text`, normalised
/// (`0` when absent or not an integer).
fn ui_scale_percent_in(text: &str) -> u16 {
    toml::from_str::<toml::Table>(text)
        .ok()
        .and_then(|document| {
            document
                .get("settings")
                .and_then(toml::Value::as_table)
                .and_then(|settings| settings.get("ui_scale_percent"))
                .and_then(toml::Value::as_integer)
        })
        .map_or(0, normalize_ui_scale_percent)
}

/// The stored RADV shader-workaround answer (`[settings] radv_scheduler_workaround`), read
/// before anything else starts.
///
/// Mesa reads `ACO_DEBUG` when the Vulkan device is created, so `main` must know the
/// answer before any thread or GPU call. Like [`peek_ui_scale_percent`] this reads one
/// field and never fails: anything missing or unfamiliar gives `None` ("not asked yet").
#[must_use]
pub fn peek_radv_choice() -> Option<super::model::RadvWorkaroundChoice> {
    peek_radv_choice_at(&default_settings_path())
}

/// [`peek_radv_choice`] for an explicit `path`, so the tests can point it anywhere.
fn peek_radv_choice_at(path: &Path) -> Option<super::model::RadvWorkaroundChoice> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| super::model::RadvWorkaroundChoice::in_document(&text))
}

/// The saved disk limit of the path caches in gigabytes, read straight from the file
/// (`[settings] path_cache_disk_limit_gb`).
///
/// For renders on the export thread, which has no handle on the `SettingsPersister`. Like
/// [`peek_ui_scale_percent`] it reads one field and never fails: anything missing or not a
/// whole number of gigabytes gives [`DEFAULT_PATH_CACHE_DISK_LIMIT_GB`]; a number is limited
/// to what the Preferences field offers. A change reaches
/// the file only after the persister's debounce, so a render started just after it still
/// reads the old limit.
#[must_use]
pub fn peek_path_cache_disk_limit_gb() -> u32 {
    peek_path_cache_disk_limit_gb_at(&default_settings_path())
}

/// [`peek_path_cache_disk_limit_gb`] for an explicit `path`, so the tests can point it anywhere.
fn peek_path_cache_disk_limit_gb_at(path: &Path) -> u32 {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| path_cache_disk_limit_gb_in(&text))
        .unwrap_or(DEFAULT_PATH_CACHE_DISK_LIMIT_GB)
}

/// The `[settings] path_cache_disk_limit_gb` value in the settings document `text`, when it is
/// there and fits a `u32`.
fn path_cache_disk_limit_gb_in(text: &str) -> Option<u32> {
    toml::from_str::<toml::Table>(text)
        .ok()?
        .get("settings")
        .and_then(toml::Value::as_table)
        .and_then(|settings| settings.get("path_cache_disk_limit_gb"))
        .and_then(toml::Value::as_integer)
        .and_then(|gb| u32::try_from(gb).ok())
        .map(clamp_path_cache_disk_limit_gb)
}

/// Loads and classifies settings without preventing startup if recovery is needed.
#[must_use]
pub fn load_for_session(
    path: &Path,
) -> (SettingsFile, SettingsLoadOutcome, Corrections) {
    let read = fs::read(path);
    let bytes = read.as_ref().ok().cloned();
    let (reading, outcome) = load_from(path, read, recovery::preserve_corruption);
    let Reading {
        mut file,
        unread,
        renamed,
        ..
    } = reading;
    for note in &unread {
        warn!(
            "Could not read {} of the settings at {}: {}",
            note.path,
            path.display(),
            note.reason
        );
    }
    let original = bytes.and_then(|bytes| {
        recovery::keep_original(path, &bytes, &unread, recovery::preserve_corruption)
    });
    let unread = unread.into_iter().map(|note| note.path).collect();
    let mut corrections = Corrections::from_reading(unread, renamed, original);
    corrections.append(prepare_settings(&mut file));
    if !corrections.names().is_empty() {
        warn!(
            "Corrected settings at {}: {}",
            path.display(),
            corrections.names().join(", ")
        );
    }
    (file, outcome, corrections)
}

#[cfg(test)]
#[must_use]
pub fn load_with_outcome(path: &Path) -> (SettingsFile, SettingsLoadOutcome) {
    let (file, outcome, _) = load_for_session(path);
    (file, outcome)
}

/// Checks the original again without changing the current session or discarding a verified copy.
pub fn retry_load_outcome(path: &Path, existing_backup: Option<&Path>) -> SettingsLoadOutcome {
    load_from(path, fs::read(path), |path, bytes| {
        if let Some(backup) = existing_backup
            && recovery::verify_backup(backup, bytes).is_ok()
        {
            return Ok(backup.to_owned());
        }
        recovery::preserve_corruption(path, bytes)
    })
    .1
}

fn prepare_settings(file: &mut SettingsFile) -> Corrections {
    // Migrate old worker values before checking the effective settings.
    let migration = file.settings.migrate_legacy_remote_workers();
    let mut corrections = super::model::normalization::normalize(file);
    if let Some(sentence) = migration.and_then(|migration| migration.notice()) {
        corrections.tell(sentence);
    }
    file.ensure_built_in_presets();
    corrections
}

/// Loads settings from `path` for tests that only need the settings.
#[cfg(test)]
#[must_use]
pub fn load_or_default(path: &Path) -> SettingsFile {
    load_with_outcome(path).0
}

/// Writes a fixture without participating in the app's interprocess claim. Tests also
/// use this to stand in for an external editor.
#[cfg(test)]
pub(super) fn save(path: &Path, settings: &SettingsFile) -> io::Result<()> {
    fs::create_dir_all(publication::parent_or_cwd(path))?;
    save_before_rename(path, settings, || Ok(()))
}

#[derive(Debug)]
pub enum SettingsRecoveryError {
    Backup(io::Error),
    Save { backup: PathBuf, error: io::Error },
}

/// Backs up the original, then checks the backup and live file again immediately before
/// the first replacement. Even a failed replacement can leave a usable verified backup.
pub(super) fn save_after_recovery(
    path: &Path,
    settings: &SettingsFile,
    backup: RecoveryBackup,
) -> Result<PathBuf, SettingsRecoveryError> {
    let _claim = claim(path).map_err(SettingsRecoveryError::Backup)?;
    let verified = backup.verify(path).map_err(SettingsRecoveryError::Backup)?;
    match save_before_rename(path, settings, || verified.revalidate(path)) {
        Ok(()) => Ok(verified.path),
        Err(error) if verified.is_preserved() => Err(SettingsRecoveryError::Save {
            backup: verified.path,
            error,
        }),
        Err(error) => Err(SettingsRecoveryError::Backup(error)),
    }
}

fn save_before_rename(
    path: &Path,
    settings: &SettingsFile,
    before_rename: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    let toml_str = toml::to_string_pretty(settings)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    publish(
        path,
        toml_str.as_bytes(),
        Destination::Replace,
        before_rename,
    )
}

fn unique_sibling(path: &Path, label: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let sequence = COUNTER.fetch_add(1, Ordering::Relaxed);
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let mut sibling = path.as_os_str().to_owned();
    sibling.push(format!("{label}-{}-{stamp}-{sequence}", std::process::id()));
    PathBuf::from(sibling)
}

#[cfg(test)]
mod folder_tests;
#[cfg(test)]
mod load_tests;
#[cfg(test)]
mod peek_tests;
#[cfg(test)]
mod tests;
