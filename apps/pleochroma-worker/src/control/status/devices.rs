//! The Devices rows of the status: the allowlists merged with the live connections.

use super::identity::unix_seconds;
use crate::control::{devices::ListedDevice, table::ConnectionInfo};
use pleochroma_net::{
    admin::status::{DeviceStatus, UnixSeconds},
    tls::{Fingerprint, fingerprint_to_hex},
};
use std::collections::HashSet;

/// The peer's IP address as display text.
pub(super) fn peer_text(peer: std::net::SocketAddr) -> String {
    peer.ip().to_canonical().to_string()
}

/// Marks `row` online from its live connections (the first is the oldest).
fn apply_live(row: &mut DeviceStatus, connections: &[&ConnectionInfo], now: UnixSeconds) {
    let Some(first) = connections.first() else {
        return;
    };
    row.online = true;
    row.last_seen = Some(now);
    row.connected_since = connections
        .iter()
        .map(|c| unix_seconds(c.connected_since))
        .min();
    row.address = connections.iter().find_map(|c| c.peer.map(peer_text));
    if row.name.is_empty() {
        row.name.clone_from(&first.name);
    }
}

/// Merges the allowlists with the live connections: one row per device.
///
/// A listed device with no connection is offline; a live connection of a device that is on no list
/// (the "any certificate" mode, or a device removed while connected) gets a row of its own, with
/// the role of its certificate.
#[must_use]
pub fn merge_devices(
    listed: &[ListedDevice],
    live: &[ConnectionInfo],
    now: UnixSeconds,
) -> Vec<DeviceStatus> {
    let mut rows = Vec::with_capacity(listed.len());
    let mut seen: HashSet<Fingerprint> = HashSet::new();
    for device in listed {
        if !seen.insert(device.fingerprint) {
            continue;
        }
        let mut row = DeviceStatus::new(
            device.name.clone(),
            fingerprint_to_hex(&device.fingerprint),
            device.role,
        );
        let connections: Vec<&ConnectionInfo> = live
            .iter()
            .filter(|c| c.fingerprint == device.fingerprint)
            .collect();
        apply_live(&mut row, &connections, now);
        rows.push(row);
    }
    for connection in live {
        if !seen.insert(connection.fingerprint) {
            continue;
        }
        let mut row = DeviceStatus::new(
            connection.name.clone(),
            fingerprint_to_hex(&connection.fingerprint),
            connection.role,
        );
        let connections: Vec<&ConnectionInfo> = live
            .iter()
            .filter(|c| c.fingerprint == connection.fingerprint)
            .collect();
        apply_live(&mut row, &connections, now);
        rows.push(row);
    }
    rows
}

/// Says "Rendering ..." on the device whose job runs now. `running` is the running job's owner
/// key (`certificate:<hex>`) and label. Only a build with the render side has jobs to show.
#[cfg(feature = "worker")]
pub fn mark_activity(devices: &mut [DeviceStatus], running: Option<(&str, &str)>) {
    let Some((owner, label)) = running else {
        return;
    };
    let Some(hex) = owner.strip_prefix("certificate:") else {
        return;
    };
    for device in devices.iter_mut().filter(|d| d.fingerprint == hex) {
        device.activity = format!("Rendering {label}");
    }
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "worker")]
    use super::mark_activity;
    use super::{ListedDevice, merge_devices};
    use crate::control::table::ConnectionInfo;
    use pleochroma_net::{
        admin::status::DeviceStatus, messages::PeerRole, tls::fingerprint_to_hex,
    };
    use std::{
        net::SocketAddr,
        time::{Duration, SystemTime},
    };

    fn connection(
        id: u64,
        name: &str,
        fp: u8,
        role: PeerRole,
        peer: &str,
        since: u64,
    ) -> ConnectionInfo {
        ConnectionInfo {
            id,
            name: name.to_owned(),
            fingerprint: [fp; 32],
            role,
            peer: Some(peer.parse::<SocketAddr>().unwrap()),
            connected_since: SystemTime::UNIX_EPOCH + Duration::from_secs(since),
        }
    }

    fn listed(fp: u8, name: &str, role: PeerRole) -> ListedDevice {
        ListedDevice {
            fingerprint: [fp; 32],
            name: name.to_owned(),
            role,
            not_after: None,
        }
    }

    #[test]
    fn the_allowlist_and_the_table_give_online_and_offline_rows() {
        let list = [
            listed(1, "Niklas's S23", PeerRole::Viewer),
            listed(2, "Tablet", PeerRole::Viewer),
            listed(3, "garage-rig", PeerRole::Worker),
        ];
        let live = [
            connection(
                0,
                "Niklas's S23",
                1,
                PeerRole::Viewer,
                "192.168.178.42:5000",
                1_000,
            ),
            connection(
                1,
                "Niklas's S23",
                1,
                PeerRole::Viewer,
                "192.168.178.42:5001",
                900,
            ),
            connection(
                2,
                "garage-rig",
                3,
                PeerRole::Worker,
                "192.168.178.40:6000",
                800,
            ),
        ];
        let rows = merge_devices(&list, &live, 2_000);
        assert_eq!(rows.len(), 3);

        let phone = &rows[0];
        assert!(phone.online);
        assert_eq!(phone.role, PeerRole::Viewer);
        assert_eq!(
            phone.connected_since,
            Some(900),
            "the oldest connection counts"
        );
        assert_eq!(phone.address.as_deref(), Some("192.168.178.42"));
        assert_eq!(phone.last_seen, Some(2_000));
        assert_eq!(phone.fingerprint, fingerprint_to_hex(&[1; 32]));

        let tablet = &rows[1];
        assert!(!tablet.online);
        assert_eq!(tablet.connected_since, None);
        assert_eq!(tablet.address, None);
        assert_eq!(tablet.last_seen, None);

        let rig = &rows[2];
        assert_eq!(
            rig.role,
            PeerRole::Worker,
            "a worker row for the Render computers page"
        );
        assert!(rig.online);
        assert_eq!(rig.name, "garage-rig");
    }

    #[test]
    fn a_connection_that_is_on_no_list_still_gets_a_row() {
        let live = [connection(
            0,
            "guest",
            9,
            PeerRole::Viewer,
            "10.0.0.8:1234",
            5,
        )];
        let rows = merge_devices(&[], &live, 10);
        assert_eq!(rows.len(), 1);
        assert!(rows[0].online);
        assert_eq!(rows[0].name, "guest");
        assert_eq!(rows[0].fingerprint_short, fingerprint_to_hex(&[9; 32])[..8]);
        assert_eq!(merge_devices(&[], &[], 10), [] as [DeviceStatus; 0]);
    }

    #[test]
    fn a_device_on_two_lists_is_one_row() {
        let list = [
            listed(1, "laptop", PeerRole::Viewer),
            listed(1, "laptop", PeerRole::Viewer),
        ];
        assert_eq!(merge_devices(&list, &[], 0).len(), 1);
    }

    #[cfg(feature = "worker")]
    #[test]
    fn a_running_job_marks_its_owner_device() {
        let mut rows = vec![
            DeviceStatus::new("A", fingerprint_to_hex(&[1; 32]), PeerRole::Viewer),
            DeviceStatus::new("B", fingerprint_to_hex(&[2; 32]), PeerRole::Viewer),
        ];
        let owner = format!("certificate:{}", fingerprint_to_hex(&[2; 32]));
        mark_activity(&mut rows, Some((&owner, "Final render")));
        assert_eq!(rows[0].activity, "");
        assert_eq!(rows[1].activity, "Rendering Final render");
        mark_activity(&mut rows, None);
        mark_activity(&mut rows, Some(("address:10.0.0.1", "x")));
        assert_eq!(rows[0].activity, "");
        assert_eq!(rows[1].activity, "Rendering Final render");
    }
}
