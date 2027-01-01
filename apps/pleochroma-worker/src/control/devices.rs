//! The devices of the control API: what the allowlists list, and removing or renaming one.
//!
//! The allowlist files are read and written only through [`Allowlist`] (one parser, atomic
//! rewrites under the file lock). Removing a device also closes its live connections, listed or
//! still in the middle of their handshake, and both removing and renaming publish an event.

use super::{
    state::{ControlState, Inner},
    table::device_name_of_common_name,
};
use crate::{
    enroll::clean_enrollment_name,
    pki::role::{common_name_for, role_of_common_name},
};
use pleochroma_net::{
    admin::status::{CoordinatorEvent, fingerprint_short},
    messages::PeerRole,
    tls::{Allowlist, Fingerprint, fingerprint_to_hex},
};
use std::{
    collections::{HashMap, HashSet},
    io,
    path::{Path, PathBuf},
};

/// What a remove or rename answers for a device that is on no list.
const NOT_LISTED: &str = "That device is not on the list of trusted devices.";

/// One device on an allowlist, as the status lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedDevice {
    /// The certificate fingerprint.
    pub fingerprint: Fingerprint,
    /// The name without its role prefix (a placeholder with the short fingerprint when the
    /// line has no name).
    pub name: String,
    /// The role the certificate's Common Name gives it.
    pub role: PeerRole,
    /// When the certificate ends (seconds since the Unix epoch), as recorded when it was issued;
    /// `None` for a line written without that record.
    pub not_after: Option<i64>,
}

/// One read of the allowlist files: the devices they list and what could not be read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct ListedRead {
    /// Every device on a readable list, each once.
    pub(super) devices: Vec<ListedDevice>,
    /// One sentence per list that exists but cannot be read, naming the file and the line.
    /// The TLS side refuses every device while such a list is broken.
    pub(super) problems: Vec<String>,
}

/// The label of the line for `fp` in the allowlist at `path` (empty when the line has no
/// comment); `None` when the file is unreadable or has no such line.
///
/// Read through [`Allowlist::load`], the one parser of the format (it also skips a byte order
/// mark, which a hand-edited file may carry).
fn label_in(path: &Path, fp: &Fingerprint) -> Option<String> {
    let list = Allowlist::load(path).ok()?;
    list.entries()
        .iter()
        .find(|entry| entry.fingerprint == *fp)
        .map(|entry| entry.name.clone().unwrap_or_default())
}

/// The file name of `path` for an error sentence.
fn file_label(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// A device name made safe for a certificate and an allowlist line: no control characters
/// or `#`, trimmed, at most `MAX_NAME_BYTES` bytes. `None` when nothing is left. The rule is
/// the enrollment one ([`clean_enrollment_name`]), not a second copy of it.
pub(super) fn clean_device_name(name: &str) -> Option<String> {
    let cleaned = clean_enrollment_name(name);
    (!cleaned.is_empty()).then_some(cleaned)
}

/// Device names by fingerprint (64 hex characters) from reads already taken: the allowlist
/// names win, then the live connections' names for devices that are on no list. The status
/// build reads the lists and the table once and names everything from those two reads.
pub(super) fn device_names_from(
    devices: &[ListedDevice],
    live: &[super::table::ConnectionInfo],
) -> HashMap<String, String> {
    let mut names: HashMap<String, String> = devices
        .iter()
        .map(|device| (fingerprint_to_hex(&device.fingerprint), device.name.clone()))
        .collect();
    for connection in live {
        names
            .entry(fingerprint_to_hex(&connection.fingerprint))
            .or_insert_with(|| connection.name.clone());
    }
    names
}

impl ControlState {
    /// Every device on an allowlist in force (viewers, render computers, monitors and
    /// administrators), each once.
    ///
    /// Reads the files, so a device paired a moment ago shows. Empty without allowlists
    /// (`--trust-any-client-cert`, no TLS).
    #[must_use]
    pub fn listed_devices(&self) -> Vec<ListedDevice> {
        self.read_lists().devices
    }

    /// [`Self::listed_devices`] with the lists that could not be read. A list that does not
    /// exist (yet) is no problem; one that exists and cannot be parsed is, because the TLS
    /// side refuses every device while it is broken.
    pub(super) fn read_lists(&self) -> ListedRead {
        let mut seen: HashSet<Fingerprint> = HashSet::new();
        let mut devices = Vec::new();
        let mut problems = Vec::new();
        for path in self.inner.allowlist_paths() {
            let list = match Allowlist::load(&path) {
                Ok(list) => list,
                Err(error) => {
                    if path.exists() {
                        problems.push(format!(
                            "The list of trusted devices cannot be read, so every device is refused: {error}"
                        ));
                    }
                    continue;
                }
            };
            for entry in list.entries() {
                if !seen.insert(entry.fingerprint) {
                    continue;
                }
                let display = entry.display_name();
                devices.push(ListedDevice {
                    fingerprint: entry.fingerprint,
                    name: device_name_of_common_name(&display).to_string(),
                    role: role_of_common_name(entry.name.as_deref()),
                    not_after: entry.not_after,
                });
            }
        }
        ListedRead { devices, problems }
    }

    /// Device names by fingerprint (64 hex characters): the allowlist names, then the live
    /// connections' names for devices that are on no list. Reads the files and the table once.
    #[must_use]
    pub fn device_names(&self) -> HashMap<String, String> {
        device_names_from(&self.listed_devices(), &self.inner.table.list())
    }

    /// Removes a device's access: deletes its allowlist line (atomically, through
    /// [`Allowlist::remove`]) and shuts down its live connections.
    ///
    /// A device on two lists is removed from both. When one list cannot be written the other
    /// is still rewritten, and as soon as one line is gone the connections are closed, the
    /// cache dropped and the event published; the failure is then reported with the file.
    ///
    /// # Errors
    ///
    /// A plain sentence when there is no allowlist (`--trust-any-client-cert`), when the
    /// device is on none, or when a file could not be written.
    pub fn revoke(&self, fp: &Fingerprint) -> Result<(), String> {
        self.revoke_with(fp, Allowlist::remove)
    }

    /// [`Self::revoke`] with the line removal handed in, so a test can make one list fail.
    fn revoke_with(
        &self,
        fp: &Fingerprint,
        remove: impl Fn(&Path, &Fingerprint) -> io::Result<bool>,
    ) -> Result<(), String> {
        let inner = &self.inner;
        let paths = inner.allowlist_paths();
        if paths.is_empty() {
            return Err(
                "This coordinator trusts every certificate it signed (no list of trusted devices), so one device cannot be removed."
                    .to_string(),
            );
        }
        let listed: Vec<(PathBuf, String)> = paths
            .into_iter()
            .filter_map(|path| label_in(&path, fp).map(|label| (path, label)))
            .collect();
        let not_listed =
            "That device is not on the list of trusted devices (it may already have been removed).";
        if listed.is_empty() {
            return Err(not_listed.to_string());
        }
        let mut label: Option<String> = None;
        let mut failures: Vec<String> = Vec::new();
        for (path, found) in listed {
            match remove(&path, fp) {
                Ok(true) => {
                    label.get_or_insert(found);
                }
                Ok(false) => {}
                Err(error) => failures.push(format!("{}: {error}", file_label(&path))),
            }
        }
        let Some(label) = label else {
            return Err(if failures.is_empty() {
                not_listed.to_string()
            } else {
                format!(
                    "Could not update the list of trusted devices: {}",
                    failures.join("; ")
                )
            });
        };
        self.finish_revoke(fp, &label);
        if failures.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "The device lost access, but it could not be removed from every list ({}). Remove it again to finish.",
                failures.join("; ")
            ))
        }
    }

    /// What follows a removed line: the device's live connections are closed (also those that
    /// have not finished their handshake), the saved read is dropped and the event published.
    fn finish_revoke(&self, fp: &Fingerprint, label: &str) {
        let inner = &self.inner;
        let hex = fingerprint_to_hex(fp);
        let live = inner.table.for_fingerprint(fp);
        let name = Some(device_name_of_common_name(label))
            .filter(|name| !name.is_empty())
            .map(str::to_string)
            .or_else(|| live.first().map(|info| info.name.clone()))
            .unwrap_or_else(|| fingerprint_short(&hex));
        let closed = inner.table.kill(fp);
        tracing::info!(
            "pleochroma-worker serve: removed access for device {} ({closed} connection(s) closed)",
            fingerprint_short(&hex)
        );
        inner.hub.publish(&CoordinatorEvent::DeviceRevoked {
            fingerprint: hex,
            name,
        });
    }

    /// Renames a device in its allowlist (through [`Allowlist::rename`]) and in the live
    /// table. The certificate itself keeps its old Common Name.
    ///
    /// Every new label is worked out before the first file is written. When one list cannot be
    /// written the others are still renamed, the table and the event follow, and the failure
    /// is reported with the file.
    ///
    /// # Errors
    ///
    /// A plain sentence when the name is empty or unusable, when the device is on no list,
    /// or when a file could not be written.
    pub fn rename(&self, fp: &Fingerprint, name: &str) -> Result<(), String> {
        self.rename_with(fp, name, Allowlist::rename)
    }

    /// [`Self::rename`] with the line rewrite handed in, so a test can make one list fail.
    fn rename_with(
        &self,
        fp: &Fingerprint,
        name: &str,
        rename: impl Fn(&Path, &Fingerprint, &str) -> io::Result<bool>,
    ) -> Result<(), String> {
        let inner = &self.inner;
        let bare = clean_device_name(name).ok_or_else(|| "A device needs a name.".to_string())?;
        let hex = fingerprint_to_hex(fp);
        let writes = new_labels(inner, fp, &bare)?;
        let mut renamed = false;
        let mut failures: Vec<String> = Vec::new();
        for (path, label) in &writes {
            match rename(path, fp, label) {
                Ok(true) => renamed = true,
                Ok(false) => {}
                Err(error) => failures.push(format!("{}: {error}", file_label(path))),
            }
        }
        if !renamed {
            return Err(if failures.is_empty() {
                NOT_LISTED.to_string()
            } else {
                format!(
                    "Could not update the list of trusted devices: {}",
                    failures.join("; ")
                )
            });
        }
        inner.table.rename(fp, &bare);
        inner.hub.publish(&CoordinatorEvent::DeviceRenamed {
            fingerprint: hex,
            name: bare,
        });
        if failures.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "The device was renamed, but not on every list ({}). Rename it again to finish.",
                failures.join("; ")
            ))
        }
    }
}

/// The lines to rewrite for a rename: each list that holds `fp`, with the label the line gets.
///
/// Workers, monitors and admins keep the prefix their role gives the label. Nothing is written
/// here, so a name that no list can take leaves every file as it is.
fn new_labels(
    inner: &Inner,
    fp: &Fingerprint,
    bare: &str,
) -> Result<Vec<(PathBuf, String)>, String> {
    let mut writes = Vec::new();
    for path in inner.allowlist_paths() {
        let Some(old) = label_in(&path, fp) else {
            continue;
        };
        let role = role_of_common_name(Some(&old));
        let label = common_name_for(role, bare).ok_or_else(|| {
            "A device name cannot start with \"worker:\", \"monitor:\" or \"admin:\".".to_string()
        })?;
        writes.push((path, label));
    }
    if writes.is_empty() {
        return Err(NOT_LISTED.to_string());
    }
    Ok(writes)
}

#[cfg(test)]
mod label_order_tests;
#[cfg(test)]
mod tests {
    use super::{ListedDevice, ListedRead, clean_device_name, device_names_from, label_in};
    use crate::{
        control::{
            events::EventReceiver,
            state::{ControlParts, ControlState},
            table::ConnectionInfo,
        },
        enroll::EnrollRegistry,
        test_support::TempDir,
    };
    use pleochroma_net::{
        admin::status::CoordinatorEvent,
        messages::PeerRole,
        tls::{Allowlist, Fingerprint, append_to_allowlist, fingerprint, fingerprint_to_hex},
    };
    use std::{
        io::{self, Read},
        net::{TcpListener, TcpStream},
        path::{Path, PathBuf},
        sync::Arc,
        time::Duration,
    };

    fn state(dir: Option<PathBuf>, allowlists: Vec<PathBuf>) -> ControlState {
        ControlState::new(ControlParts {
            pki_dir: dir,
            viewer_registry: Some(Arc::new(EnrollRegistry::new())),
            worker_registry: None,
            allowlists,
            remote_admin: false,
        })
    }

    /// A connected pair of sockets: the client end and the server end.
    fn pair() -> (TcpStream, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (server, _) = listener.accept().unwrap();
        (client, server)
    }

    /// Whether the client end sees its connection closed by the other side. The kill has
    /// happened by now, so the read answers at once (end of stream or an error).
    fn closed_by_peer(client: &mut TcpStream) -> bool {
        let mut byte = [0_u8; 1];
        matches!(client.read(&mut byte), Ok(0) | Err(_))
    }

    fn still_open(client: &mut TcpStream) -> bool {
        client
            .set_read_timeout(Some(Duration::from_millis(50)))
            .unwrap();
        let mut byte = [0_u8; 1];
        matches!(
            client.read(&mut byte),
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut)
        )
    }

    fn published(events: &EventReceiver) -> Vec<CoordinatorEvent> {
        events.try_iter().collect()
    }

    #[test]
    fn names_are_cleaned() {
        assert_eq!(
            clean_device_name("  Attic\r\n# x  ").as_deref(),
            Some("Attic___ x"),
            "line breaks and # become underscores"
        );
        assert_eq!(clean_device_name("At\u{7}tic").as_deref(), Some("Attic"));
        assert_eq!(clean_device_name(" \t "), None);
        assert_eq!(clean_device_name(&"é".repeat(100)).unwrap().len(), 64);
    }

    #[test]
    fn a_device_name_is_cleaned_by_the_enrollment_rule() {
        for raw in [
            "  Attic\r\n# x  ",
            "At\u{7}tic",
            "Attic \u{e9}",
            &"é".repeat(100),
            &format!("{} tail", "a".repeat(63)),
        ] {
            assert_eq!(
                clean_device_name(raw).as_deref(),
                Some(crate::enroll::clean_enrollment_name(raw).as_str()),
                "{raw:?}"
            );
        }
        assert_eq!(clean_device_name(" \t "), None);
        assert_eq!(crate::enroll::clean_enrollment_name(" \t "), "");
    }

    /// The label comes from the one parser, so a list saved with a byte order mark
    /// (which `Allowlist::load` skips) still yields its first line.
    #[test]
    fn a_device_on_a_list_with_a_byte_order_mark_can_be_removed_and_renamed() {
        let dir = TempDir::new("bom");
        let list = dir.join("allowlist-viewers.txt");
        let hex = fingerprint_to_hex(&[3; 32]);
        let other = fingerprint_to_hex(&[4; 32]);
        std::fs::write(
            &list,
            format!("\u{feff}{hex}  # laptop\n{other}  # phone\n"),
        )
        .unwrap();
        assert_eq!(label_in(&list, &[3; 32]).as_deref(), Some("laptop"));
        assert_eq!(label_in(&list, &[4; 32]).as_deref(), Some("phone"));
        assert_eq!(label_in(&list, &[5; 32]), None);

        let control = state(Some(dir.path().to_path_buf()), vec![list.clone()]);
        let events = control.events();
        control.rename(&[3; 32], "Desk").unwrap();
        assert_eq!(label_in(&list, &[3; 32]).as_deref(), Some("Desk"));
        control.revoke(&[3; 32]).unwrap();
        let after = Allowlist::load(&list).unwrap();
        assert!(!after.contains(&[3; 32]));
        assert!(after.contains(&[4; 32]));
        assert!(published(&events).iter().any(|event| matches!(
            event,
            CoordinatorEvent::DeviceRevoked { name, .. } if name == "Desk"
        )));
    }

    #[test]
    fn revoke_removes_the_line_closes_the_connection_and_reports_it() {
        let dir = TempDir::new("revoke");
        let list = dir.join("allowlist-viewers.txt");
        append_to_allowlist(&list, &[3; 32], "laptop").unwrap();
        append_to_allowlist(&list, &[4; 32], "phone").unwrap();
        let control = state(Some(dir.path().to_path_buf()), vec![list.clone()]);
        let events = control.events();

        let (mut client, server) = pair();
        let tracked = control.table().register(
            "laptop".to_string(),
            [3; 32],
            PeerRole::Viewer,
            None,
            server.try_clone().ok(),
        );

        control.revoke(&[3; 32]).unwrap();
        assert!(
            closed_by_peer(&mut client),
            "the live connection was closed"
        );
        drop(tracked);

        let after = Allowlist::load(&list).unwrap();
        assert!(!after.contains(&[3; 32]));
        assert!(after.contains(&[4; 32]), "the other device keeps access");
        assert!(label_in(&list, &[3; 32]).is_none());

        let revoked = published(&events)
            .into_iter()
            .find_map(|event| match event {
                CoordinatorEvent::DeviceRevoked { fingerprint, name } => Some((fingerprint, name)),
                _ => None,
            });
        assert_eq!(
            revoked,
            Some((fingerprint_to_hex(&[3; 32]), "laptop".to_string()))
        );
        assert!(control.revoke(&[3; 32]).is_err(), "already removed");
        assert!(state(None, Vec::new()).revoke(&[3; 32]).is_err());
    }

    /// A device on two lists, one of which cannot be written. The other list is
    /// rewritten, the live connection is closed, the event goes out, and the error names the
    /// file that failed. The first failure does not return at once.
    #[test]
    fn a_failing_list_does_not_leave_a_half_revoked_device_with_its_connection_open() {
        let dir = TempDir::new("revoke-partial");
        let viewers = dir.join("allowlist-viewers.txt");
        let workers = dir.join("allowlist-workers.txt");
        append_to_allowlist(&viewers, &[3; 32], "laptop").unwrap();
        append_to_allowlist(&workers, &[3; 32], "laptop").unwrap();
        let control = state(
            Some(dir.path().to_path_buf()),
            vec![viewers.clone(), workers.clone()],
        );
        let events = control.events();
        let (mut client, server) = pair();
        let _tracked = control.table().register(
            "laptop".to_string(),
            [3; 32],
            PeerRole::Viewer,
            None,
            server.try_clone().ok(),
        );

        let result = control.revoke_with(&[3; 32], |path: &Path, fp| {
            if path.ends_with("allowlist-viewers.txt") {
                Allowlist::remove(path, fp)
            } else {
                Err(io::Error::other("the disk is full"))
            }
        });

        let error = result.unwrap_err();
        assert!(error.contains("allowlist-workers.txt"), "{error}");
        assert!(error.contains("the disk is full"), "{error}");
        assert!(!Allowlist::load(&viewers).unwrap().contains(&[3; 32]));
        assert!(Allowlist::load(&workers).unwrap().contains(&[3; 32]));
        assert!(closed_by_peer(&mut client), "the connection is closed");
        assert!(published(&events).iter().any(|event| matches!(
            event,
            CoordinatorEvent::DeviceRevoked { fingerprint, .. }
                if *fingerprint == fingerprint_to_hex(&[3; 32])
        )));
    }

    #[test]
    fn nothing_is_closed_or_published_when_no_list_could_be_written() {
        let dir = TempDir::new("revoke-none");
        let list = dir.join("allowlist-viewers.txt");
        append_to_allowlist(&list, &[3; 32], "laptop").unwrap();
        let control = state(Some(dir.path().to_path_buf()), vec![list.clone()]);
        let (mut client, server) = pair();
        let _tracked = control.table().register(
            "laptop".to_string(),
            [3; 32],
            PeerRole::Viewer,
            None,
            server.try_clone().ok(),
        );
        // Subscribed after the connection was announced, so only what the revoke publishes
        // is seen.
        let events = control.events();

        let error = control
            .revoke_with(&[3; 32], |_: &Path, _| Err(io::Error::other("read only")))
            .unwrap_err();
        assert!(error.contains("read only"), "{error}");
        assert!(Allowlist::load(&list).unwrap().contains(&[3; 32]));
        assert!(still_open(&mut client), "the device still has access");
        assert_eq!(published(&events), [] as [CoordinatorEvent; 0]);
    }

    /// A connection that passed the allowlist check but is registered without having
    /// said hello (pending, so not listed) is found and closed by the removal.
    #[test]
    fn revoking_closes_a_connection_that_is_registered_but_not_yet_listed() {
        let dir = TempDir::new("revoke-pending");
        let list = dir.join("allowlist-viewers.txt");
        let certificate = rustls::pki_types::CertificateDer::from(vec![7_u8; 16]);
        let fp = fingerprint(&certificate);
        append_to_allowlist(&list, &fp, "laptop").unwrap();
        let control = state(Some(dir.path().to_path_buf()), vec![list]);
        let (mut client, server) = pair();
        let tracked = control.table().register_certificate_pending(
            &certificate,
            PeerRole::Viewer,
            None,
            server.try_clone().ok(),
        );
        assert!(
            control.table().is_empty(),
            "the connection is not listed yet"
        );

        control.revoke(&fp).unwrap();

        assert!(closed_by_peer(&mut client));
        drop(tracked);
    }

    #[test]
    fn rename_changes_the_label_keeps_the_role_prefix_and_reports_it() {
        let dir = TempDir::new("rename");
        let list = dir.join("allowlist-workers.txt");
        append_to_allowlist(&list, &[5; 32], "worker:attic").unwrap();
        append_to_allowlist(&list, &[6; 32], "laptop").unwrap();
        let control = state(Some(dir.path().to_path_buf()), vec![list.clone()]);
        let events = control.events();

        control.rename(&[5; 32], "Garage").unwrap();
        assert_eq!(label_in(&list, &[5; 32]).as_deref(), Some("worker:Garage"));
        assert_eq!(
            label_in(&list, &[6; 32]).as_deref(),
            Some("laptop"),
            "other lines are untouched"
        );
        assert_eq!(
            events.try_recv().unwrap(),
            CoordinatorEvent::DeviceRenamed {
                fingerprint: fingerprint_to_hex(&[5; 32]),
                name: "Garage".to_string()
            }
        );
        assert!(control.rename(&[6; 32], "admin:sneaky").is_err());
        assert!(control.rename(&[6; 32], "  ").is_err());
        assert!(control.rename(&[9; 32], "Nobody").is_err());
    }

    /// One list is renamed, the other cannot be written. The table and the
    /// event follow the rename that happened and the error names the failing file.
    #[test]
    fn a_failing_list_does_not_hide_a_rename_that_happened_on_another() {
        let dir = TempDir::new("rename-partial");
        let viewers = dir.join("allowlist-viewers.txt");
        let workers = dir.join("allowlist-workers.txt");
        append_to_allowlist(&viewers, &[3; 32], "laptop").unwrap();
        append_to_allowlist(&workers, &[3; 32], "laptop").unwrap();
        let control = state(
            Some(dir.path().to_path_buf()),
            vec![viewers.clone(), workers.clone()],
        );
        let events = control.events();
        let _tracked =
            control
                .table()
                .register("laptop".to_string(), [3; 32], PeerRole::Viewer, None, None);

        let error = control
            .rename_with(&[3; 32], "Desk", |path: &Path, fp, label| {
                if path.ends_with("allowlist-viewers.txt") {
                    Allowlist::rename(path, fp, label)
                } else {
                    Err(io::Error::other("locked"))
                }
            })
            .unwrap_err();

        assert!(error.contains("allowlist-workers.txt"), "{error}");
        assert_eq!(label_in(&viewers, &[3; 32]).as_deref(), Some("Desk"));
        assert_eq!(label_in(&workers, &[3; 32]).as_deref(), Some("laptop"));
        assert_eq!(control.table().for_fingerprint(&[3; 32])[0].name, "Desk");
        assert!(published(&events).iter().any(|event| matches!(
            event,
            CoordinatorEvent::DeviceRenamed { name, .. } if name == "Desk"
        )));
    }

    #[test]
    fn listed_devices_read_every_list_once_with_the_role_of_their_name() {
        let dir = TempDir::new("listed");
        let viewers = dir.join("allowlist-viewers.txt");
        let workers = dir.join("allowlist-workers.txt");
        append_to_allowlist(&viewers, &[3; 32], "laptop").unwrap();
        append_to_allowlist(&workers, &[5; 32], "worker:attic").unwrap();
        append_to_allowlist(&workers, &[3; 32], "laptop").unwrap();
        let control = state(Some(dir.path().to_path_buf()), vec![viewers, workers]);

        let listed = control.listed_devices();
        assert_eq!(listed.len(), 2, "a device on two lists appears once");
        let laptop = listed.iter().find(|d| d.fingerprint == [3; 32]).unwrap();
        assert_eq!(
            (laptop.name.as_str(), laptop.role),
            ("laptop", PeerRole::Viewer)
        );
        let attic = listed.iter().find(|d| d.fingerprint == [5; 32]).unwrap();
        assert_eq!(
            (attic.name.as_str(), attic.role),
            ("attic", PeerRole::Worker)
        );

        let _guest =
            control
                .table()
                .register("guest".to_string(), [7; 32], PeerRole::Viewer, None, None);
        let names = control.device_names();
        assert_eq!(names[&fingerprint_to_hex(&[5; 32])], "attic");
        assert_eq!(names[&fingerprint_to_hex(&[7; 32])], "guest");
    }

    /// There is no saved allowlist read; every read sees the file as it is, so a
    /// removal or a new line shows at once.
    #[test]
    fn the_allowlist_is_read_fresh_every_time_without_a_saved_read() {
        let dir = TempDir::new("fresh-read");
        let list = dir.join("allowlist-viewers.txt");
        append_to_allowlist(&list, &[3; 32], "laptop").unwrap();
        let control = state(Some(dir.path().to_path_buf()), vec![list.clone()]);
        assert_eq!(control.read_lists().devices.len(), 1);
        append_to_allowlist(&list, &[4; 32], "tablet").unwrap();
        assert_eq!(control.read_lists().devices.len(), 2);
        control.revoke(&[3; 32]).unwrap();
        assert_eq!(control.read_lists().devices.len(), 1);
    }

    /// The names of one status build come from the lists and the table it was handed,
    /// with the allowlist name winning over a live connection's name.
    #[test]
    fn device_names_from_one_read_prefers_the_allowlist_name() {
        let read = ListedRead {
            devices: vec![ListedDevice {
                fingerprint: [5; 32],
                name: "attic".to_string(),
                role: PeerRole::Worker,
                not_after: None,
            }],
            problems: Vec::new(),
        };
        let connection = |id: u64, name: &str, fingerprint: Fingerprint| ConnectionInfo {
            id,
            name: name.to_string(),
            fingerprint,
            role: PeerRole::Viewer,
            peer: None,
            connected_since: std::time::SystemTime::UNIX_EPOCH,
        };
        let live = vec![
            connection(1, "loft", [5; 32]),
            connection(2, "guest", [7; 32]),
        ];
        let names = device_names_from(&read.devices, &live);
        assert_eq!(names[&fingerprint_to_hex(&[5; 32])], "attic");
        assert_eq!(names[&fingerprint_to_hex(&[7; 32])], "guest");
    }

    /// A list that exists but does not parse is reported with its file and line, and
    /// the readable list still shows its devices. A list that does not exist yet is no problem.
    #[test]
    fn an_unreadable_list_is_reported_with_its_file_and_line() {
        let dir = TempDir::new("broken-list");
        let viewers = dir.join("allowlist-viewers.txt");
        let workers = dir.join("allowlist-workers.txt");
        let missing = dir.join("allowlist-absent.txt");
        append_to_allowlist(&viewers, &[3; 32], "laptop").unwrap();
        std::fs::write(
            &workers,
            format!("{}\nnot a fingerprint\n", fingerprint_to_hex(&[5; 32])),
        )
        .unwrap();
        let control = state(
            Some(dir.path().to_path_buf()),
            vec![viewers, workers, missing],
        );

        let read = control.read_lists();
        assert_eq!(read.devices.len(), 1);
        assert_eq!(read.problems.len(), 1, "{:?}", read.problems);
        assert!(
            read.problems[0].contains("allowlist-workers.txt:2"),
            "{:?}",
            read.problems
        );
        assert!(read.problems[0].contains("every device is refused"));
    }
}
