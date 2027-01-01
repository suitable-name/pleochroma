//! The coordinator's settings (`coordinator.toml`): the model, the process-wide store, the
//! encrypted backup, and the log (the ring the Log page shows and the daily files).

/// Encrypted backup and restore of the certificates and settings.
pub mod backup;
/// The log ring, the daily log files and the secret scrubber.
pub mod log;
/// `CoordinatorSettings` and its file format.
pub mod model;
/// The remote-administration switch and its helpers.
pub mod remote_admin;
/// The coordinators this computer manages remotely (`remotes.toml` and their credentials).
#[cfg(feature = "gui")]
pub mod remotes;
mod store;
#[cfg(test)]
mod structure_tests;

/// `YYYYMMDD-HHMMSS` in UTC: the stamp in the names of the files the settings code sets aside
/// (`*.broken-<stamp>`, `*.before-restore-<stamp>`).
#[must_use]
pub(crate) fn utc_stamp() -> String {
    let now = time::OffsetDateTime::now_utc();
    format!(
        "{:04}{:02}{:02}-{:02}{:02}{:02}",
        now.year(),
        u8::from(now.month()),
        now.day(),
        now.hour(),
        now.minute(),
        now.second()
    )
}

pub use model::{
    CoordinatorSettings, GeneralSwitches, Listen, LoadOutcome, RenderChoice, RunMode,
    SecuritySwitches, SharingSwitches, WizardSwitches, computer_name,
};
pub use store::{
    StorageOverrides, apply_patch, apply_patch_then, create_from_wizard, current, data_dir,
    default_data_dir, init, init_read_only, reload, replace, set_change_hook, set_data_dir,
    settings_file, storage_overrides, update, with_current,
};
#[cfg(test)]
pub(crate) use store::{empty_for_test, init_for_test};
// Only the server fixtures and the serve tests, which a `worker` build has.
#[cfg(all(test, feature = "worker"))]
pub(crate) use store::{LoadedForTest, absent_for_test};
