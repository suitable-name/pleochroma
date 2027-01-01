//! The commands of the control API as methods on [`ServeCore`] (and so on a `ServeHandle`):
//! pairing codes, removing and renaming devices, jobs, disconnecting a render computer and the
//! settings a running coordinator takes without a restart.
//!
//! The remote administration sessions (`crate::admin`) hold the [`ServeCore`] directly and call
//! the `_as` variants, so the audit event names who acted.

pub(super) use super::audit::LOCAL_ADMIN;
#[cfg(feature = "worker")]
use super::table::ConnectionTable;
use super::{
    audit::{AdminActionKind, audit, clean},
    events::EventReceiver,
    pairing::PairingEndpoint,
};
use crate::serve::ServeCore;
#[cfg(feature = "worker")]
use pleochroma_net::admin::status::{CoordinatorEvent, JobState};
use pleochroma_net::{
    admin::status::{IssuedToken, JobId, TokenId, fingerprint_short},
    messages::PeerRole,
    tls::{Fingerprint, fingerprint_to_hex},
};

impl ServeCore {
    /// Makes a one-time pairing code for a new `role` device.
    ///
    /// The code comes with the `pleochroma://pair` link that carries it (this computer's physical LAN addresses first, then the role's
    /// port and its enrollment port). `default_name` is the name the new device gets.
    ///
    /// A monitor or admin code uses the viewer port and the viewer enrollment port, and works
    /// only while remote administration is on.
    ///
    /// # Errors
    ///
    /// A plain sentence; see [`super::state::ControlState::issue`].
    pub fn issue_token(&self, role: PeerRole, default_name: &str) -> Result<IssuedToken, String> {
        self.issue_token_as(LOCAL_ADMIN, role, default_name)
    }

    /// [`Self::issue_token`] for an action taken by `who`: audited under that name.
    ///
    /// # Errors
    ///
    /// As [`Self::issue_token`].
    pub fn issue_token_as(
        &self,
        who: &str,
        role: PeerRole,
        default_name: &str,
    ) -> Result<IssuedToken, String> {
        let issued = self.issue_token_unaudited(role, default_name);
        let target = format!(
            "{} code for {}",
            crate::pki::role::role_name(role),
            clean(default_name)
        );
        self.audit(who, AdminActionKind::MakeCode, &target, &issued);
        issued
    }

    /// Records an action of `who` on `target` (see [`super::audit`]).
    pub(crate) fn audit<T>(
        &self,
        who: &str,
        kind: AdminActionKind,
        target: &str,
        outcome: &Result<T, String>,
    ) {
        audit(&self.control.hub(), who, kind, target, outcome);
    }

    /// Records a request the permission table refused (see [`super::audit::audit_denied`]).
    pub(crate) fn audit_denied(&self, who: &str, words: &str) {
        super::audit::audit_denied(&self.control.hub(), who, words);
    }

    /// A device as the audit line shows it: its name, or its short fingerprint.
    fn device_label(&self, fp: &Fingerprint) -> String {
        let hex = fingerprint_to_hex(fp);
        self.control
            .device_names()
            .get(&hex)
            .map_or_else(|| fingerprint_short(&hex), |name| clean(name))
    }

    fn issue_token_unaudited(
        &self,
        role: PeerRole,
        default_name: &str,
    ) -> Result<IssuedToken, String> {
        let (serve, enroll) = match role {
            PeerRole::Viewer | PeerRole::Monitor | PeerRole::Admin => {
                (Some(self.viewer_addr), self.current_viewer_enroll_addr())
            }
            PeerRole::Worker => (
                self.current_worker_addr(),
                self.current_worker_enroll_addr(),
            ),
        };
        let endpoint = serve
            .zip(enroll)
            .map(|(serve, enroll)| PairingEndpoint { serve, enroll });
        self.control.issue(role, default_name, endpoint)
    }

    /// Cancels an unused pairing code (no effect on one that was claimed or expired).
    pub fn cancel_token(&self, id: TokenId) {
        self.cancel_token_as(LOCAL_ADMIN, id);
    }

    /// [`Self::cancel_token`] for an action taken by `who`.
    pub fn cancel_token_as(&self, who: &str, id: TokenId) {
        self.control.cancel(id);
        self.audit(
            who,
            AdminActionKind::CancelCode,
            &format!("pairing code {}", id.0),
            &Ok::<(), String>(()),
        );
    }

    /// Removes a device's access and closes its live connections.
    ///
    /// # Errors
    ///
    /// A plain sentence; see [`super::state::ControlState::revoke`].
    pub fn revoke(&self, fp: &Fingerprint) -> Result<(), String> {
        self.revoke_as(LOCAL_ADMIN, fp)
    }

    /// [`Self::revoke`] for an action taken by `who`.
    ///
    /// # Errors
    ///
    /// As [`Self::revoke`].
    pub fn revoke_as(&self, who: &str, fp: &Fingerprint) -> Result<(), String> {
        // Looked up first: a removed device's name is gone once the access is.
        let target = self.device_label(fp);
        let outcome = self.control.revoke(fp);
        self.audit(who, AdminActionKind::RemoveAccess, &target, &outcome);
        outcome
    }

    /// Renames a device.
    ///
    /// # Errors
    ///
    /// A plain sentence; see [`super::state::ControlState::rename`].
    pub fn rename(&self, fp: &Fingerprint, name: &str) -> Result<(), String> {
        self.rename_as(LOCAL_ADMIN, fp, name)
    }

    /// [`Self::rename`] for an action taken by `who`.
    ///
    /// # Errors
    ///
    /// As [`Self::rename`].
    pub fn rename_as(&self, who: &str, fp: &Fingerprint, name: &str) -> Result<(), String> {
        let target = format!("{} to {}", self.device_label(fp), clean(name));
        let outcome = self.control.rename(fp, name);
        self.audit(who, AdminActionKind::RenameDevice, &target, &outcome);
        outcome
    }

    /// A new receiver of every [`pleochroma_net::admin::status::CoordinatorEvent`] from now on.
    /// Each call gets its own; dropping the receiver unsubscribes it. A receiver that fell
    /// behind reports the gap through [`EventReceiver::take_lagged`].
    #[must_use]
    pub fn events(&self) -> EventReceiver {
        self.control.events()
    }

    /// Applies the settings of `patch` that a running coordinator can take without a restart: the
    /// whole-image knobs and the jobs per device of the coordinator's scheduling, and the own
    /// render lane (render on this computer, its mode, its threads; see
    /// [`super::live_lane`]). The rest (job retention, pairing, ports) takes effect at the next
    /// restart.
    ///
    /// `Ok(true)` when a live knob or the own lane changed, `Ok(false)` when every live field in
    /// `patch` already had that value (or none was set).
    ///
    /// # Errors
    ///
    /// A plain sentence when `patch` sets a live knob and this coordinator has no job
    /// scheduler to take it (a build without render support).
    pub fn apply_live_checked(
        &self,
        patch: &pleochroma_net::admin::status::SettingsPatch,
    ) -> Result<bool, String> {
        // The access switches (Allow pairing, Accept render computers, Announce; see
        // `crate::serve::live_access`) take effect here too, next to the scheduling knobs and the
        // own lane that `apply_scheduling_live` applies.
        crate::serve::live_access::combine(
            self.access.apply(patch, LOCAL_ADMIN),
            self.apply_scheduling_live(patch),
        )
    }

    /// Saves `patch` to the settings file and applies it to this running coordinator, as one
    /// step under the settings store's writer lock: what is applied live is what the file holds
    /// after the change (not the patch's own values), and two changes made at the same time
    /// reach the coordinator in the order they reached the file. The window and a remote
    /// administrator both come through here.
    ///
    /// # Errors
    ///
    /// A plain sentence when the patch is not valid or the file cannot be written; nothing is
    /// changed then. What cannot be applied live waits for a restart and is no error.
    pub fn apply_settings(
        &self,
        patch: &pleochroma_net::admin::status::SettingsPatch,
    ) -> Result<(), String> {
        self.apply_settings_as(LOCAL_ADMIN, patch)
    }

    /// [`Self::apply_settings`] for an action taken by `who`: audited under that name.
    ///
    /// # Errors
    ///
    /// As [`Self::apply_settings`].
    pub fn apply_settings_as(
        &self,
        who: &str,
        patch: &pleochroma_net::admin::status::SettingsPatch,
    ) -> Result<(), String> {
        let outcome = crate::settings::apply_patch_then(patch, |saved| {
            // What cannot be applied live waits for a restart; the save is what counts here.
            let _ = self.apply_live_checked(&saved.committed_patch(patch));
        });
        self.audit(who, AdminActionKind::ApplySettings, "settings", &outcome);
        outcome
    }

    /// The scheduling knobs and the own lane of [`Self::apply_live_checked`].
    fn apply_scheduling_live(
        &self,
        patch: &pleochroma_net::admin::status::SettingsPatch,
    ) -> Result<bool, String> {
        let sets_job = patch.whole_image_seconds.is_some()
            || patch.whole_image_pixels.is_some()
            || patch.jobs_per_device.is_some();
        let sets_lane = super::live_lane::sets_own_lane(patch);
        if !sets_job && !sets_lane {
            return Ok(false);
        }
        #[cfg(feature = "worker")]
        {
            let coordinator = self.coordinator.as_ref().ok_or_else(|| {
                "This coordinator is not scheduling render jobs, so there is nothing to change."
                    .to_string()
            })?;
            let lane = sets_lane
                && super::live_lane::apply_saved(coordinator, patch, self.settings_sink());
            if lane {
                // The job service, the stream hub and the warm-up the new lane needs.
                self.live.lane_changed(false);
            }
            // One read-modify-write under the config lock: two patches at once keep both.
            let job = sets_job
                && coordinator.update_job_config(|config| {
                    if let Some(seconds) = patch.whole_image_seconds {
                        config.whole_image_secs = f64::from(seconds);
                    }
                    if let Some(pixels) = patch.whole_image_pixels {
                        config.whole_image_pixel_samples = pixels;
                    }
                    if let Some(jobs) = patch.jobs_per_device {
                        config.jobs_per_viewer = jobs.max(1);
                    }
                });
            Ok(lane || job)
        }
        #[cfg(not(feature = "worker"))]
        {
            let _ = self;
            Err(
                "This coordinator was built without render support, so there is nothing to change."
                    .to_string(),
            )
        }
    }

    /// Cancels a queued or running job, whoever owns it.
    ///
    /// # Errors
    ///
    /// A plain sentence when this coordinator keeps no jobs, the job is unknown or it has
    /// already ended.
    pub fn cancel_job(&self, id: JobId) -> Result<(), String> {
        self.cancel_job_as(id, LOCAL_ADMIN)
    }

    /// [`Self::cancel_job`] for an action taken by `who` (a remote administrator): the audit
    /// event names `who` instead of this computer.
    ///
    /// # Errors
    ///
    /// As [`Self::cancel_job`].
    pub fn cancel_job_as(&self, id: JobId, who: &str) -> Result<(), String> {
        #[cfg(feature = "worker")]
        {
            let kind = AdminActionKind::CancelJob;
            let unknown = format!("job {}", fingerprint_short(&id.to_hex()));
            let Some(admin) = self.job_admin() else {
                let outcome = Err::<(), _>(NO_JOBS.to_string());
                self.audit(who, kind, &unknown, &outcome);
                return outcome;
            };
            let (owner, info) = match admin.cancel(&id.0) {
                Ok(done) => done,
                Err(reason) => {
                    let outcome = Err::<(), _>(reason);
                    self.audit(who, kind, &unknown, &outcome);
                    return outcome;
                }
            };
            let names = self.control.device_names();
            let (owner_name, _) = super::jobs::owner_display(&owner, &names);
            if info.phase.is_terminal() {
                self.control
                    .hub()
                    .publish(&CoordinatorEvent::JobStateChanged {
                        id,
                        state: JobState::Cancelled,
                        owner: owner_name,
                        label: info.label.clone(),
                    });
            }
            self.audit(who, kind, &info.label, &Ok::<(), String>(()));
            Ok(())
        }
        #[cfg(not(feature = "worker"))]
        {
            let _ = id;
            let outcome = Err(NO_JOBS.to_string());
            self.audit(who, AdminActionKind::CancelJob, "job", &outcome);
            outcome
        }
    }

    /// Deletes a job and its picture, whoever owns it.
    ///
    /// # Errors
    ///
    /// A plain sentence when this coordinator keeps no jobs, the job is unknown or it is
    /// still rendering.
    pub fn delete_job(&self, id: JobId) -> Result<(), String> {
        self.delete_job_as(id, LOCAL_ADMIN)
    }

    /// [`Self::delete_job`] for an action taken by `who` (a remote administrator).
    ///
    /// # Errors
    ///
    /// As [`Self::delete_job`].
    pub fn delete_job_as(&self, id: JobId, who: &str) -> Result<(), String> {
        #[cfg(feature = "worker")]
        {
            let kind = AdminActionKind::DeleteJob;
            let unknown = format!("job {}", fingerprint_short(&id.to_hex()));
            let Some(admin) = self.job_admin() else {
                let outcome = Err::<(), _>(NO_JOBS.to_string());
                self.audit(who, kind, &unknown, &outcome);
                return outcome;
            };
            let label = match admin.delete(&id.0) {
                Ok(label) => label,
                Err(reason) => {
                    let outcome = Err::<(), _>(reason);
                    self.audit(who, kind, &unknown, &outcome);
                    return outcome;
                }
            };
            self.control
                .hub()
                .publish(&CoordinatorEvent::JobDeleted { id });
            self.audit(who, kind, &label, &Ok::<(), String>(()));
            Ok(())
        }
        #[cfg(not(feature = "worker"))]
        {
            let _ = id;
            let outcome = Err(NO_JOBS.to_string());
            self.audit(who, AdminActionKind::DeleteJob, "job", &outcome);
            outcome
        }
    }

    /// Disconnects a joined render computer (every connection it has open). It may rejoin.
    ///
    /// The computer is named by its certificate fingerprint: two computers can carry the
    /// same label, and only the addressed one is disconnected.
    ///
    /// # Errors
    ///
    /// A plain sentence when there is no worker port or the computer is not joined.
    pub fn disconnect_worker(&self, fp: &Fingerprint) -> Result<(), String> {
        self.disconnect_worker_as(fp, LOCAL_ADMIN)
    }

    /// [`Self::disconnect_worker`] for an action taken by `who` (a remote administrator).
    ///
    /// # Errors
    ///
    /// As [`Self::disconnect_worker`].
    pub fn disconnect_worker_as(&self, fp: &Fingerprint, who: &str) -> Result<(), String> {
        #[cfg(feature = "worker")]
        {
            let kind = AdminActionKind::DisconnectComputer;
            let unknown = self.device_label(fp);
            let Some(registry) = self.registry.as_ref() else {
                let outcome =
                    Err::<(), _>("This coordinator has no port for render computers.".to_string());
                self.audit(who, kind, &unknown, &outcome);
                return outcome;
            };
            let names = self.control.device_names();
            match disconnect_computer(registry, &self.control.table(), &names, fp, who) {
                Ok(name) => {
                    self.audit(who, kind, &name, &Ok::<(), String>(()));
                    Ok(())
                }
                Err(reason) => {
                    let outcome = Err::<(), _>(reason);
                    self.audit(who, kind, &unknown, &outcome);
                    outcome
                }
            }
        }
        #[cfg(not(feature = "worker"))]
        {
            let outcome = Err("This build has no port for render computers.".to_string());
            let target = self.device_label(fp);
            self.audit(who, AdminActionKind::DisconnectComputer, &target, &outcome);
            outcome
        }
    }
}

/// The reason the registry records when `who` disconnects a computer: the coordinator
/// window for the local administrator, the administrator's name for a remote one.
#[cfg(feature = "worker")]
fn disconnect_reason(who: &str) -> String {
    if who == LOCAL_ADMIN {
        "disconnected from the coordinator window".to_string()
    } else {
        format!("disconnected by {}", clean(who))
    }
}

/// Disconnects the joined render computer whose certificate has fingerprint `fp`: every
/// connection of that certificate, and no other (two computers can share a label). Returns the
/// name the audit line shows.
///
/// The registry lists a connection by its peer address, the table by its fingerprint; the
/// two meet at the peer address. A connection a job holds right now is not idle in the
/// registry, so its socket is closed through the table as well.
#[cfg(feature = "worker")]
fn disconnect_computer(
    registry: &crate::coordinator::Registry,
    table: &ConnectionTable,
    names: &std::collections::HashMap<String, String>,
    fp: &Fingerprint,
    who: &str,
) -> Result<String, String> {
    let live: Vec<_> = table
        .for_fingerprint(fp)
        .into_iter()
        .filter(|connection| connection.role == PeerRole::Worker)
        .collect();
    let members: Vec<_> = registry
        .workers()
        .into_iter()
        .map(|(info, _idle)| info)
        .filter(|info| {
            info.peer
                .is_some_and(|peer| live.iter().any(|c| c.peer == Some(peer)))
        })
        .collect();
    if members.is_empty() && live.is_empty() {
        return Err("That render computer is no longer connected.".to_string());
    }
    let reason = disconnect_reason(who);
    for member in &members {
        registry.remove(member.worker_id, &reason);
    }
    for connection in &live {
        let _ = table.kill_connection(connection.id);
    }
    // The registry reports the computer as left once its last connection is removed.
    Ok(members.first().map_or_else(
        || {
            live.first().map_or_else(
                || fingerprint_short(&fingerprint_to_hex(fp)),
                |connection| connection.name.clone(),
            )
        },
        |info| super::status::computer_name(names, Some(fp), info),
    ))
}

/// What the job calls answer when this coordinator keeps no jobs.
const NO_JOBS: &str =
    "This coordinator keeps no jobs. Jobs need \"Render on this computer\" to be on.";

#[cfg(test)]
mod audit_tests;

#[cfg(test)]
mod tests {
    use std::time::Duration;

    /// An action taken in the window is audited under "This computer", and a refused
    /// one is audited too, as a refusal, through the same helper the remote session uses.
    #[test]
    fn a_window_action_and_a_refused_one_are_both_audited() {
        use crate::test_support::{TempDir, args::insecure_args};
        use pleochroma_net::admin::status::{CoordinatorEvent, TokenId};

        let dir = TempDir::new("audit-window");
        let handle = crate::serve::start(&insecure_args(dir.join("absent.sqlite")))
            .expect("the coordinator starts");
        let events = handle.events();

        handle.cancel_token(TokenId(5));
        assert!(handle.revoke(&[7; 32]).is_err(), "no such device");

        let mut audited = Vec::new();
        while audited.len() < 2 {
            let event = events
                .recv_timeout(Duration::from_secs(10))
                .expect("both actions are audited");
            if let CoordinatorEvent::AdminAction {
                who,
                action,
                target,
            } = event
            {
                audited.push((who, action, target));
            }
        }
        assert_eq!(
            audited[0],
            (
                "This computer".to_owned(),
                "cancelled pairing code".to_owned(),
                "pairing code 5".to_owned()
            )
        );
        assert_eq!(audited[1].0, "This computer");
        assert_eq!(audited[1].1, "refused: remove access");
        assert!(handle.shutdown(Duration::from_secs(10)).is_clean());
    }
}

/// The disconnect of a render computer: it needs the joined-worker registry and the connection
/// table of the worker side (`Registry`, `disconnect_computer`, `disconnect_reason`), which exist
/// only with `worker`.
#[cfg(all(test, feature = "worker"))]
mod computer_tests {
    use crate::{
        control::table::ConnectionTable,
        coordinator::{LivenessConfig, Registry, WorkerInfo},
    };
    use pleochroma_net::messages::{Backend, PayloadEncoding, PeerRole, RenderCapability};
    use std::{
        io::Read,
        net::{TcpListener, TcpStream},
        time::Duration,
    };

    /// Two render computers carry the same label: the command names one by its
    /// certificate fingerprint and reaches only that one, in the registry and in the table.
    #[test]
    fn disconnecting_by_fingerprint_reaches_only_the_addressed_computer() {
        let registry = Registry::new(LivenessConfig::default());
        let table = ConnectionTable::silent();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut far_ends = Vec::new();
        let mut guards = Vec::new();
        let mut ids = Vec::new();
        for fp in [[1_u8; 32], [2_u8; 32]] {
            let near = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            let (far, _) = listener.accept().unwrap();
            let peer = near.local_addr().unwrap();
            let worker_id = registry.allocate_id();
            registry.insert(
                WorkerInfo {
                    worker_id,
                    capability: RenderCapability {
                        backend: Backend::Cpu { threads: 4 },
                        max_pixels: 1_000,
                        min_cadence_ms: 100,
                        hdr: false,
                    },
                    peer: Some(peer),
                    label: Some("rig".to_owned()),
                    fingerprint: Some(crate::coordinator::test_fingerprint("rig")),
                    payload_encoding: PayloadEncoding::Raw,
                    source_differs: false,
                    batch_credits: 0,
                },
                Box::new(near),
                None,
            );
            guards.push(table.register(
                "rig".to_owned(),
                fp,
                PeerRole::Worker,
                Some(peer),
                far.try_clone().ok(),
            ));
            far_ends.push(far);
            ids.push(worker_id);
        }

        // The audit line names the computer as the device list does (it was renamed).
        let mut names = std::collections::HashMap::new();
        names.insert(
            pleochroma_net::tls::fingerprint_to_hex(&[2; 32]),
            "Attic".to_owned(),
        );
        let name = super::disconnect_computer(&registry, &table, &names, &[2; 32], "This computer")
            .unwrap();
        assert_eq!(name, "Attic");
        let left: Vec<u32> = registry
            .workers()
            .into_iter()
            .map(|(info, _)| info.worker_id)
            .collect();
        assert_eq!(left, vec![ids[0]], "only the addressed computer left");

        // Its socket was shut down; the other one still reads (times out) without an error.
        far_ends[0]
            .set_read_timeout(Some(Duration::from_millis(50)))
            .unwrap();
        let mut byte = [0_u8; 1];
        let other = far_ends[0].read(&mut byte);
        assert!(
            matches!(&other, Err(e) if e.kind() == std::io::ErrorKind::WouldBlock
                || e.kind() == std::io::ErrorKind::TimedOut),
            "the other computer's connection stays open: {other:?}"
        );
        let closed = far_ends[1].read(&mut byte);
        assert!(matches!(closed, Ok(0) | Err(_)), "{closed:?}");
        assert!(
            !matches!(&closed, Err(e) if e.kind() == std::io::ErrorKind::WouldBlock),
            "{closed:?}"
        );

        // A computer that is not there is refused, and nothing else is touched.
        assert!(
            super::disconnect_computer(&registry, &table, &names, &[9; 32], "This computer")
                .is_err()
        );
        assert_eq!(registry.workers().len(), 1);
        drop(guards);
    }

    /// Two render computers share the name "rig"; disconnect, rename and
    /// remove access reach only the one with the named certificate fingerprint. Fails when a
    /// command goes by name, or when it touches every computer of that name.
    #[test]
    fn rename_disconnect_and_remove_reach_only_the_addressed_one_of_two_same_named() {
        use crate::{
            control::state::{ControlParts, ControlState},
            test_support::TempDir,
        };
        use pleochroma_net::tls::{Allowlist, append_to_allowlist};

        let dir = TempDir::new("same-named-commands");
        let list = dir.join("allowlist-workers.txt");
        append_to_allowlist(&list, &[1; 32], "worker:rig").unwrap();
        append_to_allowlist(&list, &[2; 32], "worker:rig").unwrap();
        let control = ControlState::new(ControlParts {
            pki_dir: Some(dir.path().to_path_buf()),
            viewer_registry: None,
            worker_registry: None,
            allowlists: vec![list.clone()],
            remote_admin: false,
        });
        let registry = Registry::new(LivenessConfig::default());
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut far_ends = Vec::new();
        let mut guards = Vec::new();
        let mut ids = Vec::new();
        for fp in [[1_u8; 32], [2_u8; 32]] {
            let near = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            let (far, _) = listener.accept().unwrap();
            let peer = near.local_addr().unwrap();
            let worker_id = registry.allocate_id();
            registry.insert(
                WorkerInfo {
                    worker_id,
                    capability: RenderCapability {
                        backend: Backend::Cpu { threads: 4 },
                        max_pixels: 1_000,
                        min_cadence_ms: 100,
                        hdr: false,
                    },
                    peer: Some(peer),
                    label: Some("rig".to_owned()),
                    fingerprint: Some(fp),
                    payload_encoding: PayloadEncoding::Raw,
                    source_differs: false,
                    batch_credits: 0,
                },
                Box::new(near),
                None,
            );
            guards.push(control.table().register(
                "rig".to_owned(),
                fp,
                PeerRole::Worker,
                Some(peer),
                far.try_clone().ok(),
            ));
            far_ends.push(far);
            ids.push(worker_id);
        }

        control.rename(&[2; 32], "Attic").unwrap();
        let entries = std::fs::read_to_string(&list).unwrap();
        assert_eq!(entries.matches("worker:rig").count(), 1, "{entries}");
        assert_eq!(entries.matches("worker:Attic").count(), 1, "{entries}");
        assert_eq!(control.table().for_fingerprint(&[1; 32])[0].name, "rig");
        assert_eq!(control.table().for_fingerprint(&[2; 32])[0].name, "Attic");

        let names = std::collections::HashMap::new();
        super::disconnect_computer(
            &registry,
            &control.table(),
            &names,
            &[2; 32],
            "This computer",
        )
        .unwrap();
        let left: Vec<u32> = registry
            .workers()
            .into_iter()
            .map(|(info, _)| info.worker_id)
            .collect();
        assert_eq!(left, vec![ids[0]], "only the addressed computer left");

        control.revoke(&[2; 32]).unwrap();
        let after = Allowlist::load(&list).unwrap();
        assert!(after.contains(&[1; 32]), "the other computer keeps access");
        assert!(!after.contains(&[2; 32]), "the addressed one lost it");
        far_ends[0]
            .set_read_timeout(Some(Duration::from_millis(50)))
            .unwrap();
        let mut byte = [0_u8; 1];
        let other = far_ends[0].read(&mut byte);
        assert!(
            matches!(&other, Err(e) if e.kind() == std::io::ErrorKind::WouldBlock
                || e.kind() == std::io::ErrorKind::TimedOut),
            "the other computer's connection stays open: {other:?}"
        );
        drop(guards);
    }

    /// The reason a disconnect leaves in the registry names who did it: the window for
    /// the local administrator, the remote administrator's name for a remote one.
    #[test]
    fn the_disconnect_reason_names_who_disconnected_the_computer() {
        assert_eq!(
            super::disconnect_reason("This computer"),
            "disconnected from the coordinator window"
        );
        assert_eq!(super::disconnect_reason("Laptop"), "disconnected by Laptop");
    }
}
