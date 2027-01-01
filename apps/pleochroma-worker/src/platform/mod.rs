//! Operating-system services for the coordinator.
//!
//! The five coordinator services are keeping the computer awake (`KeepAwake`), reporting the
//! read-only firewall and network-profile state (`firewall_state`, `network_profile`) for the
//! Overview, starting the coordinator at login ([`autostart`]), enforcing one window per data
//! folder ([`instance`]), and showing the tray icon ([`tray`], `gui` builds).
//! The platform also supplies the per-user application data path ([`user_data_dir`]).
//!
//! The window (the `gui` feature) is built for Windows, macOS and Linux. Any other target stops
//! with a plain message instead of a missing-item error from the Overview.

#[cfg(all(
    feature = "gui",
    not(any(windows, target_os = "macos", target_os = "linux"))
))]
compile_error!(
    "the coordinator window (the `gui` feature) is built for Windows, macOS and Linux only; \
     on this system build without it: --no-default-features --features worker"
);

use std::path::PathBuf;

pub mod autostart;
pub mod instance;
#[cfg(feature = "gui")]
pub mod tray;

pub mod common;
pub use common::{FirewallState, NetworkProfile, firewall_unknown_text, network_warnings};

#[cfg(any(target_os = "macos", target_os = "linux", test))]
mod firewall_text;
#[cfg(any(windows, test))]
mod run_key;
#[cfg(any(windows, test))]
mod windows_probe;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{KeepAwake, firewall_state, network_profile};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::{KeepAwake, firewall_state, network_profile};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::{KeepAwake, firewall_state, network_profile};

/// The product folder under the Windows folder variable `value`; an unset or empty variable
/// gives none, never a relative folder.
pub(crate) fn windows_folder(value: Option<std::ffi::OsString>) -> Option<PathBuf> {
    value
        .filter(|v| !v.is_empty())
        .map(|d| PathBuf::from(d).join("Pleochroma"))
}

/// The per-user data folder of the platform, with the product folder added.
#[must_use]
pub fn user_data_dir() -> Option<PathBuf> {
    if cfg!(target_os = "windows") {
        windows_folder(std::env::var_os("LOCALAPPDATA"))
    } else if cfg!(target_os = "macos") {
        home_dir().map(|h| h.join("Library/Application Support/Pleochroma"))
    } else if let Some(xdg) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        Some(PathBuf::from(xdg).join("pleochroma"))
    } else {
        home_dir().map(|h| h.join(".local/share/pleochroma"))
    }
}

/// The user's home folder.
pub(crate) fn home_dir() -> Option<PathBuf> {
    std::env::var_os(if cfg!(target_os = "windows") {
        "USERPROFILE"
    } else {
        "HOME"
    })
    .filter(|v| !v.is_empty())
    .map(PathBuf::from)
}
