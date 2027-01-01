//! The remote-administration switch.
//!
//! Whether monitors and administrators on other computers may look after this coordinator is
//! one setting, `allow_remote_admin` of [`CoordinatorSettings`](super::CoordinatorSettings) (off by
//! default; `serve --allow-remote-admin` is the same switch on the command line). It is a
//! **never-remote** setting: only this computer's window changes it, through [`set_enabled`].
//! The settings patch a remote administrator sends has no field for it
//! (`pleochroma_net::admin::status::SettingsPatch`), and the permission table refuses the
//! requests that could reach monitor and administrator codes
//! (`pleochroma_net::admin::permissions`).
//!
//! The switch is read when the coordinator starts: it takes effect at the next (re)start, and
//! the status reports what the running coordinator does
//! (`CoordinatorStatus::remote_admin_enabled`). Switching it **off** must not wait for that:
//! live sessions stay open and codes can still be claimed until the coordinator restarts. The
//! Settings page therefore restarts the coordinator at once after `set_enabled(false)`, through
//! its own restart path while the coordinator is starting or running.

use super::{current, update};

/// Whether the saved settings allow remote administration.
#[must_use]
pub fn enabled() -> bool {
    current().sharing.allow_remote_admin
}

/// Switches remote administration on or off in the saved settings. Local only: nothing a
/// remote administrator can send reaches this.
///
/// # Errors
///
/// A message in plain words when the settings cannot be saved.
pub fn set_enabled(on: bool) -> Result<(), String> {
    update(|settings| settings.sharing.allow_remote_admin = on)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_switch_is_off_until_it_is_set() {
        // The settings store may hold anything another test saved; the default is off.
        assert!(
            !crate::settings::CoordinatorSettings::default()
                .sharing
                .allow_remote_admin
        );
    }

    /// The helpers nobody called are gone; this fails to compile only if the module is
    /// given them back with a caller, and fails here if the module grows past its two functions.
    #[test]
    fn the_module_holds_only_the_switch() {
        let text = include_str!("remote_admin.rs");
        let code = text.split("#[cfg(test)]").next().unwrap_or_default();
        assert_eq!(
            code.matches("pub fn ").count(),
            2,
            "enabled and set_enabled only"
        );
        assert!(!code.contains("pub const"));
    }
}
