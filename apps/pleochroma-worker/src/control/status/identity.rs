//! Who this coordinator is: the clock, its names and the build, and the settings that decide how
//! it presents itself.

use pleochroma_net::admin::status::UnixSeconds;
use std::time::SystemTime;

/// Now, in unix seconds (0 if the clock is before the epoch).
#[must_use]
pub fn unix_now() -> UnixSeconds {
    unix_seconds(SystemTime::now())
}

/// A [`SystemTime`] as unix seconds (0 for a time before the epoch).
#[must_use]
pub fn unix_seconds(time: SystemTime) -> UnixSeconds {
    time.duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// The name the coordinator shows for this computer: its real host name
/// ([`crate::settings::computer_name`]), or "This computer".
#[must_use]
pub fn default_display_name() -> String {
    crate::settings::computer_name().unwrap_or_else(|| "This computer".to_string())
}

/// The build identity both sides must share (the `pleochroma` build hash, 16 hex
/// characters); empty on a build without render support, which has no physics build.
#[cfg(feature = "worker")]
#[must_use]
pub fn build_identity() -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(16);
    for b in pleochroma_net::handshake::local_build_hash() {
        let _ = write!(out, "{b:02x}");
    }
    out
}

/// The build identity both sides must share; empty on this build, which has no render support
/// and so no physics build.
#[cfg(not(feature = "worker"))]
#[must_use]
pub const fn build_identity() -> String {
    String::new()
}

/// The name this coordinator goes by: the display name of the live settings, or this computer's
/// name when it is empty.
///
/// The live settings are the window's, or the file a `serve --config` loaded, in every build; a
/// `serve` that loaded no file reads the defaults, whose empty name is this computer's name.
#[must_use]
pub fn configured_display_name() -> String {
    crate::settings::with_current(crate::settings::CoordinatorSettings::display_name)
}

/// The extra names (VPN or DNS) the server certificate lists besides the LAN addresses.
///
/// They are the `extra_cert_names` of the live settings (the window's, or the file a
/// `serve --config` loaded), none for a `serve` that loaded no file.
#[must_use]
pub fn extra_certificate_names() -> Vec<String> {
    crate::settings::with_current(|settings| settings.extra_cert_names.clone())
}

/// Whether the discovery setting is on: the coordinator then announces itself on the network.
///
/// This is the one place that reads the setting. It comes from the coordinator window's
/// settings (`crate::settings::current()`), so a `serve` that never loaded a settings file
/// (headless, or a test) never announces: before the file is loaded the settings are only the
/// defaults, and those must not switch the announcement on.
#[cfg(feature = "gui")]
#[must_use]
pub fn discovery_setting() -> bool {
    crate::settings::settings_file().is_some()
        && crate::settings::with_current(|settings| settings.security.discovery)
}

/// The discovery setting: always off on a build without the window.
#[cfg(not(feature = "gui"))]
#[must_use]
pub const fn discovery_setting() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::{default_display_name, unix_now, unix_seconds};
    use std::time::SystemTime;

    #[test]
    fn unix_seconds_of_epoch_is_zero() {
        assert_eq!(unix_seconds(SystemTime::UNIX_EPOCH), 0);
        assert!(unix_now() > 1_600_000_000);
    }

    #[test]
    fn display_name_is_never_empty() {
        assert_ne!(default_display_name(), "");
    }
}
