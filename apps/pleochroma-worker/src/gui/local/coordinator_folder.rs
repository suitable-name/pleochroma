//! The folder the coordinator of this computer keeps its settings file and its data in
//! ([`CoordinatorFolder`]), and the per-user locations it is looked up from.

use crate::{
    pki,
    platform::{home_dir, user_data_dir},
};
pub(super) use crate::platform::windows_folder;
use std::{
    path::{Path, PathBuf},
    sync::OnceLock,
};

/// The name of the settings file inside the per-user configuration folder.
pub const SETTINGS_FILE: &str = "coordinator.toml";

/// The coordinator folder the window opened, set once by [`set_folder`].
static FOLDER: OnceLock<CoordinatorFolder> = OnceLock::new();

/// Records the coordinator folder for the whole window (called once at start-up).
pub fn set_folder(folder: CoordinatorFolder) {
    let _ = FOLDER.set(folder);
}

/// The coordinator folder of this run: where the settings file and the certificate folder
/// are. `None` before the window has opened it. The wizard writes into it.
#[must_use]
pub fn folder() -> Option<&'static CoordinatorFolder> {
    FOLDER.get()
}

/// Where a coordinator keeps its settings file and its data.
///
/// # First run
///
/// A run is the **first run** when the settings file does not exist **and** the data folder
/// has no certificate authority (`pki/ca.pem`). A headless setup that was moved here (the
/// wizard's "Use an existing coordinator folder") has a CA, so it is not a first run. The
/// wizard ends by writing the settings file, which ends the first run.
///
/// # Layout
///
/// - Settings file: `%APPDATA%\Pleochroma\coordinator.toml`,
///   `~/Library/Application Support/Pleochroma/coordinator.toml` or
///   `$XDG_CONFIG_HOME/pleochroma/coordinator.toml` (`~/.config/pleochroma`).
/// - Data folder (`pki/`, `jobs/`, `asset-cache/`, `logs/`): `%LOCALAPPDATA%\Pleochroma`,
///   `~/Library/Application Support/Pleochroma` or `$XDG_DATA_HOME/pleochroma`
///   (`~/.local/share/pleochroma`).
/// - With `--config <file>` the file is the settings file and its folder is the data folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoordinatorFolder {
    settings_file: PathBuf,
    data_dir: PathBuf,
}

impl CoordinatorFolder {
    /// The folder for this user, or the one `--config` names. `None` when the platform
    /// gives no home or application-data folder.
    #[must_use]
    pub fn locate(config_override: Option<&Path>) -> Option<Self> {
        if let Some(file) = config_override {
            let dir = file
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
            return Some(Self::new(file.to_path_buf(), dir));
        }
        let config = user_config_dir()?;
        let data = user_data_dir()?;
        Some(Self::new(config.join(SETTINGS_FILE), data))
    }

    /// A folder with explicit locations ([`Self::locate`] and the tests).
    #[must_use]
    pub const fn new(settings_file: PathBuf, data_dir: PathBuf) -> Self {
        Self {
            settings_file,
            data_dir,
        }
    }

    /// The settings file (it may not exist yet).
    #[must_use]
    pub fn settings_file(&self) -> &Path {
        &self.settings_file
    }

    /// The data folder.
    #[must_use]
    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    /// The certificate folder: `<data>/pki`, where the data folder is the one the settings
    /// chose (`settings::data_dir()`), or this folder's own data folder before they are loaded.
    #[must_use]
    pub fn pki_dir(&self) -> PathBuf {
        self.pki_under(crate::settings::data_dir().as_deref())
    }

    /// `<data>/pki` for the data folder `chosen`, or this folder's own when there is none.
    pub(super) fn pki_under(&self, chosen: Option<&Path>) -> PathBuf {
        chosen.unwrap_or(&self.data_dir).join("pki")
    }

    /// Whether nothing has been set up yet (see the type's first-run rule).
    #[must_use]
    pub fn is_first_run(&self) -> bool {
        self.first_run_under(crate::settings::data_dir().as_deref())
    }

    /// [`Self::is_first_run`] for the data folder `chosen` (or this folder's own).
    pub(super) fn first_run_under(&self, chosen: Option<&Path>) -> bool {
        !self.settings_file.exists() && !self.pki_under(chosen).join(pki::CA_CERT_FILE).exists()
    }
}

/// The per-user configuration folder of the platform, with the product folder added.
fn user_config_dir() -> Option<PathBuf> {
    if cfg!(target_os = "windows") {
        windows_folder(std::env::var_os("APPDATA"))
    } else if cfg!(target_os = "macos") {
        home_dir().map(|h| h.join("Library/Application Support/Pleochroma"))
    } else if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        Some(PathBuf::from(xdg).join("pleochroma"))
    } else {
        home_dir().map(|h| h.join(".config/pleochroma"))
    }
}

