//! The Settings page's "Can phones reach this computer?" card.
//!
//! It asks the firewall and the network profile on a thread of its own (each can take up to
//! three seconds) and says in words whether other devices can reach this computer, and when
//! the last device connected.

use crate::{
    blocks::thread_start::spawn_named,
    control::{
        backend::{CoordinatorStatus, PeerRole},
        status::unix_now,
    },
    gui::{
        app::{ActiveBackend, AppWindow, SettingsState},
        util::text::ago,
    },
    platform::{self, FirewallState, NetworkProfile},
    settings,
};
use slint::{ComponentHandle, SharedString};

/// The texts of the network card.
#[derive(Debug, Clone, PartialEq, Eq)]
struct NetworkText {
    /// The network profile line.
    profile: String,
    /// 0 fine, 1 attention, 2 not known.
    profile_level: i32,
    /// The firewall line.
    firewall: String,
    /// 0 fine, 1 attention, 2 not known.
    firewall_level: i32,
    /// What to do about a problem, in the wording of this system; empty when nothing is wrong.
    advice: String,
}

/// Words for a firewall and network-profile reading.
fn describe_network(
    firewall: FirewallState,
    profile: NetworkProfile,
    warnings: &[String],
) -> NetworkText {
    let (profile_text, profile_level) = match profile {
        NetworkProfile::Private => ("Private network", 0),
        NetworkProfile::Public => (
            "Public network: other devices may not reach this computer",
            1,
        ),
        NetworkProfile::Unknown => ("Not known on this system", 2),
    };
    let (firewall_text, firewall_level) = match firewall {
        FirewallState::Open => ("Pleochroma is allowed", 0),
        FirewallState::Blocked => ("The firewall may block other devices", 1),
        FirewallState::Unknown => (platform::firewall_unknown_text(), 2),
    };
    NetworkText {
        profile: profile_text.to_owned(),
        profile_level,
        firewall: firewall_text.to_owned(),
        firewall_level,
        advice: warnings.join(" "),
    }
}

/// The last device that connected, in words, and its level (0 found, 2 none yet).
fn last_contact(status: &CoordinatorStatus, now: u64) -> (String, i32) {
    let best = status
        .devices
        .iter()
        .filter(|d| d.role != PeerRole::Worker)
        .filter_map(|d| {
            let when = if d.online {
                Some(u64::MAX)
            } else {
                d.last_seen
            };
            when.map(|w| (w, d))
        })
        .max_by_key(|(when, _)| *when);
    match best {
        Some((u64::MAX, device)) => (format!("{}, connected now", device.name), 0),
        Some((when, device)) => (
            format!("{}, {}", device.name, ago(now.saturating_sub(when))),
            0,
        ),
        None => ("No device has connected yet".to_owned(), 2),
    }
}

/// Starts the firewall and profile check on a thread and shows "Checking…" meanwhile.
pub(super) fn start_network_check(window: &AppWindow, backend: &ActiveBackend) {
    let state = window.global::<SettingsState>();
    state.set_net_profile("Checking…".into());
    state.set_net_profile_level(2);
    state.set_net_firewall("Checking…".into());
    state.set_net_firewall_level(2);
    state.set_net_advice(SharedString::new());
    let (contact, contact_level) = last_contact(&backend.get().status(), unix_now());
    state.set_net_contact(contact.into());
    state.set_net_contact_level(contact_level);

    let ports = settings::current()
        .effective_ports()
        .map_or_default(|p| p.all().to_vec());
    let weak = window.as_weak();
    let spawned = spawn_named("settings-network-check", move || {
        let firewall = platform::firewall_state(&ports);
        let profile = platform::network_profile();
        let warnings = platform::network_warnings(firewall, profile, &ports);
        let text = describe_network(firewall, profile, &warnings);
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(window) = weak.upgrade() {
                let state = window.global::<SettingsState>();
                state.set_net_profile(text.profile.into());
                state.set_net_profile_level(text.profile_level);
                state.set_net_firewall(text.firewall.into());
                state.set_net_firewall_level(text.firewall_level);
                state.set_net_advice(text.advice.into());
            }
        });
    });
    if let Err(e) = spawned {
        tracing::warn!("could not start the network check: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control::backend::{CoordinatorState, DeviceStatus};

    #[test]
    fn the_network_card_names_a_blocked_firewall() {
        let warnings =
            platform::network_warnings(FirewallState::Blocked, NetworkProfile::Public, &[7878]);
        let text = describe_network(FirewallState::Blocked, NetworkProfile::Public, &warnings);
        assert_eq!(text.profile_level, 1);
        assert_eq!(text.firewall_level, 1);
        assert_ne!(text.advice, "");
        let fine = describe_network(FirewallState::Open, NetworkProfile::Private, &[]);
        assert_eq!((fine.profile_level, fine.firewall_level), (0, 0));
        assert_eq!(fine.advice, "");
    }

    #[test]
    fn the_last_contact_is_the_newest_device() {
        let mut status =
            CoordinatorStatus::minimal("Studio", "0.12.0", 49, CoordinatorState::Running);
        assert_eq!(last_contact(&status, 1000).1, 2);
        let mut old = DeviceStatus::new("Tablet", "aa".repeat(32), PeerRole::Viewer);
        old.last_seen = Some(100);
        let mut newer = DeviceStatus::new("Phone", "bb".repeat(32), PeerRole::Viewer);
        newer.last_seen = Some(700);
        status.devices.push(old);
        status.devices.push(newer);
        assert_eq!(
            last_contact(&status, 1000),
            ("Phone, 5 min ago".to_owned(), 0)
        );
        status.devices[0].online = true;
        assert_eq!(
            last_contact(&status, 1000),
            ("Tablet, connected now".to_owned(), 0)
        );
    }
}
