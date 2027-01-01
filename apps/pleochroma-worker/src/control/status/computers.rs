//! The joined render computers as the status shows them: one row per certificate.

use super::{devices::peer_text, identity::unix_seconds};
use crate::{
    control::table::ConnectionInfo,
    coordinator::{SlotState, WorkerInfo},
};
use pleochroma_net::{
    admin::status::{RenderComputerStatus, RenderHardware, WorkerId},
    messages::{Backend, PeerRole},
    tls::{Fingerprint, fingerprint_to_hex},
};
use std::{collections::HashMap, hash::BuildHasher};

/// The name a joined render computer is shown under: the certificate's label, else a
/// placeholder with its registry id. The name is for display only; two computers can carry the
/// same one.
#[must_use]
pub fn worker_display_name(info: &WorkerInfo) -> String {
    info.label
        .clone()
        .filter(|label| !label.is_empty())
        .unwrap_or_else(|| format!("Render computer {}", info.worker_id))
}

/// The name a computer is shown and audited under.
///
/// That is what the device names say for its certificate (the allowlist name, so a rename
/// shows), else the certificate label of the registry entry ([`worker_display_name`]).
#[must_use]
pub fn computer_name<S: BuildHasher>(
    names: &HashMap<String, String, S>,
    fingerprint: Option<&Fingerprint>,
    info: &WorkerInfo,
) -> String {
    fingerprint
        .and_then(|fp| names.get(&fingerprint_to_hex(fp)))
        .filter(|name| !name.is_empty())
        .cloned()
        .unwrap_or_else(|| worker_display_name(info))
}

/// The id of a computer's row: derived from its certificate fingerprint, so it is the same
/// whenever the computer reconnects (a connection id changes with every join). Never 0, which is
/// the own lane's id.
#[must_use]
pub fn computer_id(fp: &Fingerprint) -> WorkerId {
    WorkerId(u32::from_be_bytes([fp[0], fp[1], fp[2], fp[3]]).max(1))
}

/// The connections of one computer: its registry entries and the table entries they matched.
struct Computer<'a> {
    /// The certificate; `None` while no table entry matched (not listed yet, or no TLS).
    fingerprint: Option<Fingerprint>,
    members: Vec<&'a (WorkerInfo, SlotState)>,
    connections: Vec<&'a ConnectionInfo>,
}

/// What a row says its computer is doing. Only a slot a job holds is rendering; a slot the
/// liveness thread is pinging is not working, so it never shows its computer as busy, but a
/// computer whose every slot is out of answer is `Not answering`.
fn activity_of(members: &[&(WorkerInfo, SlotState)]) -> &'static str {
    let any = |wanted: SlotState| members.iter().any(|(_, state)| *state == wanted);
    if any(SlotState::Busy) {
        "Rendering"
    } else if any(SlotState::NotAnswering) && !any(SlotState::Idle) {
        "Not answering"
    } else {
        ""
    }
}

/// One row per joined computer.
///
/// The connections a `join --slots K` computer opens share its certificate and become one
/// row: `slots` counts them and `busy` the ones a job holds. The certificate fingerprint is the
/// identity, not the label, so two computers with the same name stay two rows; the row id is
/// derived from it ([`computer_id`]) and survives a reconnect. The fingerprint is the table's
/// when `live` lists the connection (matched by peer address, which also supplies the join
/// time), else the one the registry entry carries; only an entry with neither is a row of its
/// own. `names` are the device names by
/// fingerprint ([`computer_name`]), `rate_of` gives the measured speed.
#[must_use]
pub fn group_render_computers<S: BuildHasher>(
    workers: &[(WorkerInfo, SlotState)],
    live: &[ConnectionInfo],
    names: &HashMap<String, String, S>,
    rate_of: impl Fn(&WorkerInfo) -> Option<f64>,
) -> Vec<RenderComputerStatus> {
    let mut groups: Vec<Computer<'_>> = Vec::new();
    for entry in workers {
        let connection = live
            .iter()
            .find(|c| c.role == PeerRole::Worker && c.peer.is_some() && c.peer == entry.0.peer);
        // The table's certificate when the connection is listed, else the one the registry
        // entry carries: a computer that joined a moment ago has its identity before the table
        // lists it.
        let identity = connection.map(|c| c.fingerprint).or(entry.0.fingerprint);
        let existing = identity.and_then(|fp| {
            groups
                .iter_mut()
                .find(|group| group.fingerprint == Some(fp))
        });
        match existing {
            Some(group) => {
                group.members.push(entry);
                group.connections.extend(connection);
            }
            None => groups.push(Computer {
                fingerprint: identity,
                members: vec![entry],
                connections: connection.into_iter().collect(),
            }),
        }
    }
    groups
        .iter()
        .filter_map(|group| row_of(group, names, &rate_of))
        .collect()
}

/// The row of one computer, shown from its first registry entry.
fn row_of<S: BuildHasher>(
    group: &Computer<'_>,
    names: &HashMap<String, String, S>,
    rate_of: &impl Fn(&WorkerInfo) -> Option<f64>,
) -> Option<RenderComputerStatus> {
    let first = &group.members.first()?.0;
    let busy = group
        .members
        .iter()
        .filter(|(_, state)| *state == SlotState::Busy)
        .count();
    let (hardware, hardware_name, threads) = match &first.capability.backend {
        Backend::Cpu { threads } => (RenderHardware::Cpu, String::new(), *threads),
        Backend::Gpu { adapter } => (RenderHardware::Gpu, adapter.clone(), 0),
        Backend::Coordinator { threads, .. } => (
            RenderHardware::GpuAndCpu,
            "Another coordinator".to_owned(),
            *threads,
        ),
    };
    Some(RenderComputerStatus {
        id: group
            .fingerprint
            .map_or(WorkerId(first.worker_id), |fp| computer_id(&fp)),
        name: computer_name(names, group.fingerprint.as_ref(), first),
        fingerprint: group
            .fingerprint
            .map_or_default(|fp| fingerprint_to_hex(&fp)),
        own_lane: false,
        hardware,
        hardware_name,
        threads,
        slots: u32::try_from(group.members.len()).unwrap_or(u32::MAX),
        busy: u32::try_from(busy).unwrap_or(u32::MAX),
        rate: rate_of(first),
        platform: String::new(),
        connected_since: group
            .connections
            .iter()
            .map(|c| unix_seconds(c.connected_since))
            .min(),
        activity: activity_of(&group.members).to_owned(),
        address: first.peer.map(peer_text),
        source_differs: group.members.iter().any(|(info, _)| info.source_differs),
    })
}

#[cfg(test)]
mod tests {
    use super::{computer_id, computer_name, group_render_computers};
    use crate::{
        control::table::ConnectionInfo,
        coordinator::{SlotState, WorkerInfo},
    };
    use pleochroma_net::{
        admin::status::{RenderComputerStatus, RenderHardware, WorkerId},
        messages::{Backend, PayloadEncoding, PeerRole, RenderCapability},
        tls::fingerprint_to_hex,
    };
    use std::{
        collections::HashMap,
        net::SocketAddr,
        time::{Duration, SystemTime},
    };

    fn connection(id: u64, name: &str, fp: u8, peer: &str, since: u64) -> ConnectionInfo {
        ConnectionInfo {
            id,
            name: name.to_owned(),
            fingerprint: [fp; 32],
            role: PeerRole::Worker,
            peer: Some(peer.parse::<SocketAddr>().unwrap()),
            connected_since: SystemTime::UNIX_EPOCH + Duration::from_secs(since),
        }
    }

    fn worker(id: u32, label: Option<&str>, peer: &str, backend: Backend) -> WorkerInfo {
        WorkerInfo {
            worker_id: id,
            capability: RenderCapability {
                backend,
                max_pixels: 1_000_000,
                min_cadence_ms: 50,
                hdr: false,
            },
            peer: Some(peer.parse().unwrap()),
            label: label.map(str::to_owned),
            fingerprint: label.map(crate::coordinator::test_fingerprint),
            payload_encoding: PayloadEncoding::Raw,
            source_differs: false,
            batch_credits: 0,
        }
    }

    /// A slot the liveness thread is pinging is not a slot a job holds, so a computer
    /// that is only being checked is not shown busy; a slot a job holds is.
    #[test]
    fn only_a_slot_a_job_holds_counts_as_busy() {
        let cpu = || Backend::Cpu { threads: 4 };
        let slots = vec![
            (worker(1, Some("a"), "10.0.0.1:1", cpu()), SlotState::Idle),
            (
                worker(2, Some("a"), "10.0.0.1:2", cpu()),
                SlotState::Checking,
            ),
            (worker(3, Some("a"), "10.0.0.1:3", cpu()), SlotState::Busy),
        ];
        let live = [
            connection(0, "a", 9, "10.0.0.1:1", 1),
            connection(1, "a", 9, "10.0.0.1:2", 1),
            connection(2, "a", 9, "10.0.0.1:3", 1),
        ];
        let rows = group_render_computers(&slots, &live, &HashMap::new(), |_| None);
        assert_eq!((rows[0].slots, rows[0].busy), (3, 1));

        let checking_only = vec![(
            worker(4, Some("b"), "10.0.0.2:1", cpu()),
            SlotState::Checking,
        )];
        let rows = group_render_computers(&checking_only, &[], &HashMap::new(), |_| None);
        assert_eq!(rows[0].busy, 0);
        assert!(rows[0].activity.is_empty(), "a ping is not rendering");
    }

    /// What the module doc of `status` names as never filled: a device's `added` and
    /// `platform`, a joined computer's `platform` and the `last_seen` of an offline device.
    /// Fails when one of them is filled and the doc still says it is not.
    #[test]
    fn the_fields_nothing_records_stay_empty() {
        use crate::control::{devices::ListedDevice, status::merge_devices};
        let listed = [ListedDevice {
            fingerprint: [2; 32],
            name: "Tablet".to_owned(),
            role: PeerRole::Viewer,
            not_after: None,
        }];
        let live = [connection(0, "a", 9, "10.0.0.1:1", 1)];
        let devices = merge_devices(&listed, &live, 2_000);
        assert_eq!(
            (devices[0].online, devices[0].last_seen),
            (false, None),
            "an offline device has no last-seen time"
        );
        assert!(
            devices
                .iter()
                .all(|row| row.added.is_none() && row.platform.is_empty()),
            "{devices:?}"
        );

        let workers = [(
            worker(1, Some("a"), "10.0.0.1:1", Backend::Cpu { threads: 4 }),
            SlotState::Idle,
        )];
        let computers = group_render_computers(&workers, &live, &HashMap::new(), |_| None);
        assert_eq!(computers[0].platform, "");
    }

    /// A computer whose slots are all out of answer says "Not answering" in its
    /// activity (a text, no wire field); one answering slot, or a job, takes it back.
    #[test]
    fn a_computer_that_does_not_answer_its_ping_says_so() {
        let cpu = || Backend::Cpu { threads: 4 };
        let row_of = |states: &[SlotState]| {
            let workers: Vec<_> = (1u16..)
                .zip(states)
                .map(|(n, state)| {
                    let peer = format!("10.0.0.9:{n}");
                    (worker(u32::from(n), Some("a"), &peer, cpu()), *state)
                })
                .collect();
            let live: Vec<_> = (1u16..)
                .zip(states)
                .map(|(n, _)| connection(u64::from(n), "a", 9, &format!("10.0.0.9:{n}"), 1))
                .collect();
            group_render_computers(&workers, &live, &HashMap::new(), |_| None)
                .remove(0)
                .activity
        };
        assert_eq!(row_of(&[SlotState::NotAnswering]), "Not answering");
        assert_eq!(
            row_of(&[SlotState::NotAnswering, SlotState::NotAnswering]),
            "Not answering"
        );
        assert_eq!(row_of(&[SlotState::NotAnswering, SlotState::Idle]), "");
        assert_eq!(row_of(&[SlotState::Checking]), "");
        assert_eq!(
            row_of(&[SlotState::NotAnswering, SlotState::Busy]),
            "Rendering"
        );
    }

    #[test]
    fn slots_of_one_computer_become_one_row() {
        let gpu = Backend::Gpu {
            adapter: "RTX 4070".to_owned(),
        };
        let workers = vec![
            (
                worker(3, Some("garage-rig"), "192.168.178.40:6000", gpu.clone()),
                SlotState::Idle,
            ),
            (
                worker(4, Some("garage-rig"), "192.168.178.40:6001", gpu),
                SlotState::Busy,
            ),
            (
                worker(5, None, "192.168.178.41:6000", Backend::Cpu { threads: 12 }),
                SlotState::Idle,
            ),
        ];
        let live = [
            connection(0, "garage-rig", 7, "192.168.178.40:6000", 500),
            connection(1, "garage-rig", 7, "192.168.178.40:6001", 400),
        ];
        let rows = group_render_computers(&workers, &live, &HashMap::new(), |_| Some(2.5));
        assert_eq!(rows.len(), 2);

        let rig = &rows[0];
        assert_eq!(rig.id, computer_id(&[7; 32]));
        assert_eq!(rig.name, "garage-rig");
        assert_eq!((rig.slots, rig.busy), (2, 1));
        assert_eq!(rig.hardware, RenderHardware::Gpu);
        assert_eq!(rig.hardware_name, "RTX 4070");
        assert_eq!(rig.fingerprint, fingerprint_to_hex(&[7; 32]));
        assert_eq!(rig.connected_since, Some(400));
        assert_eq!(rig.address.as_deref(), Some("192.168.178.40"));
        assert_eq!(rig.rate, Some(2.5));
        assert_eq!(rig.activity, "Rendering");
        assert!(!rig.own_lane);

        let anonymous = &rows[1];
        assert_eq!(anonymous.name, "Render computer 5");
        assert_eq!(
            (anonymous.slots, anonymous.busy, anonymous.threads),
            (1, 0, 12)
        );
        assert_eq!(anonymous.hardware, RenderHardware::Cpu);
        assert!(
            anonymous.fingerprint.is_empty(),
            "no live connection matched"
        );
        assert_eq!(anonymous.id, WorkerId(5), "no certificate: the registry id");
        assert_eq!(anonymous.activity, "");
    }

    /// Two computers carry the same certificate label (the default pairing name is the
    /// same twice). They are two rows, each with its own certificate; before, the label made
    /// them one row and "Disconnect" hit both.
    #[test]
    fn two_computers_with_the_same_label_stay_two_rows() {
        let cpu = Backend::Cpu { threads: 4 };
        let workers = vec![
            (
                worker(1, Some("rig"), "10.0.0.2:1", cpu.clone()),
                SlotState::Idle,
            ),
            (worker(2, Some("rig"), "10.0.0.3:1", cpu), SlotState::Busy),
        ];
        let live = [
            connection(0, "rig", 1, "10.0.0.2:1", 10),
            connection(1, "rig", 2, "10.0.0.3:1", 20),
        ];
        let rows = group_render_computers(&workers, &live, &HashMap::new(), |_| None);
        assert_eq!(rows.len(), 2, "one row per certificate");
        assert_eq!(rows[0].fingerprint, fingerprint_to_hex(&[1; 32]));
        assert_eq!(rows[1].fingerprint, fingerprint_to_hex(&[2; 32]));
        assert_ne!(rows[0].id, rows[1].id);
        assert_eq!((rows[0].slots, rows[0].busy), (1, 0));
        assert_eq!((rows[1].slots, rows[1].busy), (1, 1));
        assert_eq!(rows[0].connected_since, Some(10));
        assert_eq!(rows[1].connected_since, Some(20));
    }

    /// The row id belongs to the certificate, not to a connection: the computer joins
    /// again under a new registry id and keeps the id a window row was clicked with.
    #[test]
    fn a_row_keeps_its_id_when_the_computer_reconnects() {
        let cpu = Backend::Cpu { threads: 4 };
        let before = group_render_computers(
            &[(
                worker(3, Some("rig"), "10.0.0.2:1", cpu.clone()),
                SlotState::Idle,
            )],
            &[connection(0, "rig", 9, "10.0.0.2:1", 10)],
            &HashMap::new(),
            |_| None,
        );
        let after = group_render_computers(
            &[(worker(8, Some("rig"), "10.0.0.2:2", cpu), SlotState::Idle)],
            &[connection(5, "rig", 9, "10.0.0.2:2", 90)],
            &HashMap::new(),
            |_| None,
        );
        assert_eq!(before[0].id, after[0].id);
        assert_ne!(before[0].id, WorkerId(0), "0 is the own lane");
        assert_eq!(computer_id(&[0; 32]), WorkerId(1));
    }

    /// Connections that name no certificate (no table entry, none in the registry) never merge,
    /// and neither do two computers whose certificates differ, whatever they are called.
    #[test]
    fn connections_the_table_does_not_know_never_merge() {
        let cpu = Backend::Cpu { threads: 4 };
        let mut third = worker(3, Some("rig"), "10.0.0.2:3", cpu.clone());
        let mut fourth = worker(4, Some("rig"), "10.0.0.2:4", cpu.clone());
        third.fingerprint = Some([3; 32]);
        fourth.fingerprint = Some([4; 32]);
        let workers = vec![
            (worker(1, None, "10.0.0.2:1", cpu.clone()), SlotState::Idle),
            (worker(2, None, "10.0.0.2:2", cpu), SlotState::Idle),
            (third, SlotState::Idle),
            (fourth, SlotState::Idle),
        ];
        let none = HashMap::new();
        assert_eq!(
            group_render_computers(&workers, &[], &none, |_| None).len(),
            4
        );
        assert_eq!(
            group_render_computers(&[], &[], &none, |_| None),
            [] as [RenderComputerStatus; 0]
        );
    }

    /// A computer that joined but is not in the connection table yet shows the certificate its
    /// registry entry carries, and its slots are one row; one with no certificate anywhere has
    /// none to show.
    #[test]
    fn a_joined_computer_the_table_does_not_list_yet_carries_its_fingerprint() {
        let cpu = Backend::Cpu { threads: 4 };
        let mut first = worker(1, Some("rig"), "10.0.0.2:1", cpu.clone());
        let mut second = worker(2, Some("rig"), "10.0.0.2:2", cpu.clone());
        first.fingerprint = Some([6; 32]);
        second.fingerprint = Some([6; 32]);
        let mut bare = worker(3, None, "10.0.0.3:1", cpu);
        bare.fingerprint = None;
        let workers = vec![
            (first, SlotState::Idle),
            (second, SlotState::Busy),
            (bare, SlotState::Idle),
        ];
        let rows = group_render_computers(&workers, &[], &HashMap::new(), |_| None);
        assert_eq!(
            rows.len(),
            2,
            "the two slots of one certificate are one row"
        );
        assert_eq!(rows[0].fingerprint, fingerprint_to_hex(&[6; 32]));
        assert_eq!(rows[0].id, computer_id(&[6; 32]));
        assert_eq!((rows[0].slots, rows[0].busy), (2, 1));
        assert!(rows[1].fingerprint.is_empty(), "no certificate known");
    }

    /// A renamed computer shows its new name in the connected table and in the audit
    /// name, found by its certificate; one the names do not know keeps the certificate label.
    #[test]
    fn a_renamed_computer_shows_its_new_name() {
        let cpu = Backend::Cpu { threads: 4 };
        let workers = vec![
            (
                worker(1, Some("rig"), "10.0.0.2:1", cpu.clone()),
                SlotState::Idle,
            ),
            (worker(2, Some("rig"), "10.0.0.3:1", cpu), SlotState::Idle),
        ];
        let live = [
            connection(0, "rig", 1, "10.0.0.2:1", 10),
            connection(1, "rig", 2, "10.0.0.3:1", 20),
        ];
        let mut names = HashMap::new();
        names.insert(fingerprint_to_hex(&[1; 32]), "Garage".to_owned());

        let rows = group_render_computers(&workers, &live, &names, |_| None);
        assert_eq!(rows[0].name, "Garage", "the allowlist name wins");
        assert_eq!(rows[1].name, "rig", "no rename: the certificate label");
        assert_eq!(
            computer_name(&names, Some(&[1; 32]), &workers[0].0),
            "Garage",
            "the audit line uses the same lookup"
        );
        assert_eq!(computer_name(&names, None, &workers[0].0), "rig");
    }
}
