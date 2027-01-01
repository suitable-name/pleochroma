//! Who may send which [`AdminRequest`]: the permission table.
//!
//! The coordinator calls [`allowed`] before it acts on any request from an administration
//! connection, and answers a refusal with `PERMISSION_DENIED` and the reason text. The GUI
//! greys out actions from [`Capabilities`]; the tests here pin the two to each other, so a
//! stale flag is harmless but never wrong. [`AccessRole`] and [`Capabilities`] live here
//! beside the table they mirror; they are also reachable as `admin::status::AccessRole` and
//! `admin::status::Capabilities`.
//!
//! | Request | Monitor | Admin | Local |
//! |---|---|---|---|
//! | `Subscribe`, `Status` | yes | yes | yes |
//! | `FetchResult` (a customer's picture) | **no** | yes | yes |
//! | `IssueToken` for Viewer or Worker | no | yes | yes |
//! | `IssueToken` for Monitor or Admin | no | **no** | yes |
//! | every other request | no | yes | yes |
//!
//! # Never remote
//!
//! These exist only on the coordinator's own computer; no request carries them, and
//! [`never_remote_denial`] gives the refusal a server returns if a peer asks for one by
//! another route: network, port and bind changes, the remote-administration switch,
//! resetting pairings, rotating the issuing secret, exporting a backup, stopping the
//! coordinator, and making monitor or administrator codes.

use super::protocol::{AdminError, AdminRequest};
use crate::messages::PeerRole;
use serde::{Deserialize, Serialize};

/// How the caller reaches the coordinator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AccessRole {
    /// The GUI in the coordinator's own process: everything is allowed.
    Local,
    /// A remote full administrator.
    Admin,
    /// A remote read-only monitor.
    Monitor,
}

/// One thing a caller may be allowed to do; [`Capabilities::can`] asks for it.
///
/// Never remote (granted to `Local` only): `ChangeNetwork`, `ChangeRemoteAdmin`,
/// `ManageSecrets` (resetting pairings, rotating the issuing secret, exporting a backup),
/// `Stop` and `IssuePrivilegedTokens`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Capability {
    /// Read status, devices, jobs, the log.
    View,
    /// Fetch a finished job's picture (the work of a customer: administrators only).
    FetchResults,
    /// Make device and render computer pairing codes.
    IssueTokens,
    /// Cancel a code.
    CancelTokens,
    /// Remove a device's access.
    Revoke,
    /// Rename devices.
    Rename,
    /// Cancel jobs.
    CancelJobs,
    /// Delete jobs.
    DeleteJobs,
    /// Disconnect a render computer.
    DisconnectWorkers,
    /// Change the safe settings ([`super::status::SettingsPatch`]).
    ApplySettings,
    /// Restart the coordinator.
    Restart,
    /// Stop the coordinator (Local only).
    Stop,
    /// Change ports, bind address or who can connect (Local only).
    ChangeNetwork,
    /// Switch remote administration on or off (Local only).
    ChangeRemoteAdmin,
    /// Make monitor and administrator codes (Local only).
    IssuePrivilegedTokens,
    /// Reset all pairings, rotate the issuing secret or export a backup (Local only).
    ManageSecrets,
}

impl Capability {
    /// Every capability, in declaration order.
    pub const ALL: [Self; 16] = [
        Self::View,
        Self::FetchResults,
        Self::IssueTokens,
        Self::CancelTokens,
        Self::Revoke,
        Self::Rename,
        Self::CancelJobs,
        Self::DeleteJobs,
        Self::DisconnectWorkers,
        Self::ApplySettings,
        Self::Restart,
        Self::Stop,
        Self::ChangeNetwork,
        Self::ChangeRemoteAdmin,
        Self::IssuePrivilegedTokens,
        Self::ManageSecrets,
    ];

    /// The capabilities that only the coordinator's own computer has.
    pub const NEVER_REMOTE: [Self; 5] = [
        Self::Stop,
        Self::ChangeNetwork,
        Self::ChangeRemoteAdmin,
        Self::IssuePrivilegedTokens,
        Self::ManageSecrets,
    ];

    /// The bit of this capability in [`Capabilities`]'s set.
    const fn bit(self) -> u16 {
        1 << (self as u16)
    }
}

/// The bits of a set of capabilities.
const fn bits(list: &[Capability]) -> u16 {
    let mut out = 0;
    let mut at = 0;
    while at < list.len() {
        out |= list[at].bit();
        at += 1;
    }
    out
}

/// What the caller may do. The GUI greys out an action whose capability is missing; the
/// coordinator enforces the same table (`PERMISSION_DENIED`), so a stale capability is harmless.
///
/// The set is one bit field, asked with [`Self::can`] or the named accessors (`view()`,
/// `revoke()`, ...). Never remote (missing for `Admin` and `Monitor`, present only for
/// `Local`): see [`Capability::NEVER_REMOTE`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capabilities {
    /// How the caller is connected.
    pub role: AccessRole,
    /// The capabilities, one bit each ([`Capability`]).
    granted: u16,
}

/// One named accessor per capability: `caps.revoke()` is `caps.can(Capability::Revoke)`.
macro_rules! accessors {
    ($($(#[$doc:meta])* $name:ident => $capability:ident,)*) => {
        impl Capabilities {
            $(
                $(#[$doc])*
                #[must_use]
                pub const fn $name(&self) -> bool {
                    self.can(Capability::$capability)
                }
            )*
        }
    };
}

accessors! {
    /// May read status, devices, jobs, the log.
    view => View,
    /// May fetch a finished job's picture (the work of a customer: administrators only).
    fetch_results => FetchResults,
    /// May make device and render computer pairing codes.
    issue_tokens => IssueTokens,
    /// May cancel a code.
    cancel_tokens => CancelTokens,
    /// May remove a device's access.
    revoke => Revoke,
    /// May rename devices.
    rename => Rename,
    /// May cancel jobs.
    cancel_jobs => CancelJobs,
    /// May delete jobs.
    delete_jobs => DeleteJobs,
    /// May disconnect a render computer.
    disconnect_workers => DisconnectWorkers,
    /// May change the safe settings ([`super::status::SettingsPatch`]).
    apply_settings => ApplySettings,
    /// May restart the coordinator.
    restart => Restart,
    /// May stop the coordinator (Local only).
    stop => Stop,
    /// May change ports, bind address or who can connect (Local only).
    change_network => ChangeNetwork,
    /// May switch remote administration on or off (Local only).
    change_remote_admin => ChangeRemoteAdmin,
    /// May make monitor and administrator codes (Local only).
    issue_privileged_tokens => IssuePrivilegedTokens,
    /// May reset all pairings, rotate the issuing secret or export a backup (Local only).
    manage_secrets => ManageSecrets,
}

impl Capabilities {
    /// Every capability.
    const ALL_BITS: u16 = bits(&Capability::ALL);
    /// The capabilities that only look: nothing that changes the coordinator.
    const READ_BITS: u16 = bits(&[Capability::View, Capability::FetchResults]);

    /// The in-process GUI: everything.
    #[must_use]
    pub const fn local() -> Self {
        Self {
            role: AccessRole::Local,
            granted: Self::ALL_BITS,
        }
    }

    /// A remote full administrator: everything except the never-remote actions.
    #[must_use]
    pub const fn admin() -> Self {
        Self {
            role: AccessRole::Admin,
            granted: Self::ALL_BITS & !bits(&Capability::NEVER_REMOTE),
        }
    }

    /// A remote monitor: it may look at the state, nothing else (not a job's picture either).
    #[must_use]
    pub const fn monitor() -> Self {
        Self {
            role: AccessRole::Monitor,
            granted: Capability::View.bit(),
        }
    }

    /// No permission at all (a backend that is not connected yet).
    #[must_use]
    pub const fn none(role: AccessRole) -> Self {
        Self { role, granted: 0 }
    }

    /// May the caller do `capability`?
    #[must_use]
    pub const fn can(&self, capability: Capability) -> bool {
        self.granted & capability.bit() != 0
    }

    /// True if the caller is the in-process GUI.
    #[must_use]
    pub const fn is_local(&self) -> bool {
        matches!(self.role, AccessRole::Local)
    }

    /// True if the caller is remote.
    #[must_use]
    pub const fn is_remote(&self) -> bool {
        !self.is_local()
    }

    /// True if the caller can change nothing (a monitor, or not connected).
    #[must_use]
    pub const fn is_read_only(&self) -> bool {
        self.granted & !Self::READ_BITS == 0
    }

    /// May the caller make a pairing code for `role`? Viewer and Worker codes need
    /// `issue_tokens`; Monitor and Admin codes need `issue_privileged_tokens`.
    #[must_use]
    pub const fn can_issue(&self, role: PeerRole) -> bool {
        match role {
            PeerRole::Viewer | PeerRole::Worker => self.issue_tokens(),
            PeerRole::Monitor | PeerRole::Admin => self.issue_privileged_tokens(),
        }
    }

    /// The reason text the GUI shows beside a greyed-out action.
    #[must_use]
    pub const fn denied_reason(&self) -> &'static str {
        match self.role {
            AccessRole::Local => "",
            AccessRole::Admin => "This can only be done on the coordinator's own computer.",
            AccessRole::Monitor => {
                "You have monitor access. Ask for full administration to change this."
            }
        }
    }
}

/// An action that can only be done on the coordinator's own computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NeverRemote {
    /// Changing ports, the bind address or who can connect.
    Network,
    /// Switching remote administration on or off.
    RemoteAdminSwitch,
    /// Resetting the certificate authority (all pairings).
    ResetPairings,
    /// Rotating the issuing secret.
    RotateSecret,
    /// Exporting a backup.
    ExportBackup,
    /// Stopping the coordinator.
    Stop,
    /// Making a monitor or administrator code.
    PrivilegedToken,
}

impl NeverRemote {
    /// Every never-remote action.
    pub const ALL: [Self; 7] = [
        Self::Network,
        Self::RemoteAdminSwitch,
        Self::ResetPairings,
        Self::RotateSecret,
        Self::ExportBackup,
        Self::Stop,
        Self::PrivilegedToken,
    ];

    /// The refusal text the GUI shows, in plain words.
    #[must_use]
    pub const fn reason(self) -> &'static str {
        match self {
            Self::Network => {
                "Network settings (ports and addresses) can only be changed on the \
                 coordinator's own computer."
            }
            Self::RemoteAdminSwitch => {
                "Remote administration can only be switched on or off on the \
                 coordinator's own computer."
            }
            Self::ResetPairings => {
                "Resetting all pairings can only be done on the coordinator's own computer."
            }
            Self::RotateSecret => {
                "Rotating the issuing secret can only be done on the coordinator's own computer."
            }
            Self::ExportBackup => {
                "A backup can only be exported on the coordinator's own computer."
            }
            Self::Stop => "The coordinator can only be stopped on its own computer.",
            Self::PrivilegedToken => {
                "Monitor and administrator codes can only be made on the coordinator's own computer."
            }
        }
    }
}

/// The `PERMISSION_DENIED` error for a never-remote action.
#[must_use]
pub fn never_remote_denial(action: NeverRemote) -> AdminError {
    AdminError::denied(action.reason())
}

/// The refusal for a monitor trying to change something.
fn monitor_denial(req: &AdminRequest) -> AdminError {
    AdminError::denied(format!(
        "You have monitor access, so you cannot {}. Ask for full administration to change this.",
        req.action()
    ))
}

/// Checks `req` against the permission table for a caller with `role`.
///
/// # Errors
///
/// `PERMISSION_DENIED` with a plain reason when the role may not send the request.
pub fn allowed(role: AccessRole, req: &AdminRequest) -> Result<(), AdminError> {
    match role {
        AccessRole::Local => Ok(()),
        AccessRole::Monitor => match req {
            AdminRequest::Subscribe { .. } | AdminRequest::Status { .. } => Ok(()),
            AdminRequest::FetchResult { .. }
            | AdminRequest::IssueToken { .. }
            | AdminRequest::CancelToken { .. }
            | AdminRequest::Revoke { .. }
            | AdminRequest::Rename { .. }
            | AdminRequest::CancelJob { .. }
            | AdminRequest::DeleteJob { .. }
            | AdminRequest::DisconnectWorker { .. }
            | AdminRequest::ApplySettings { .. }
            | AdminRequest::Restart { .. } => Err(monitor_denial(req)),
        },
        AccessRole::Admin => match req {
            AdminRequest::IssueToken {
                role: PeerRole::Monitor | PeerRole::Admin,
                ..
            } => Err(never_remote_denial(NeverRemote::PrivilegedToken)),
            AdminRequest::Subscribe { .. }
            | AdminRequest::Status { .. }
            | AdminRequest::IssueToken { .. }
            | AdminRequest::CancelToken { .. }
            | AdminRequest::Revoke { .. }
            | AdminRequest::Rename { .. }
            | AdminRequest::CancelJob { .. }
            | AdminRequest::DeleteJob { .. }
            | AdminRequest::DisconnectWorker { .. }
            | AdminRequest::ApplySettings { .. }
            | AdminRequest::Restart { .. }
            | AdminRequest::FetchResult { .. } => Ok(()),
        },
    }
}

/// The access role of a remote peer, from its HELLO role. `None` for Viewer and Worker,
/// which are not administration roles.
#[must_use]
pub const fn access_role_for(role: PeerRole) -> Option<AccessRole> {
    match role {
        PeerRole::Monitor => Some(AccessRole::Monitor),
        PeerRole::Admin => Some(AccessRole::Admin),
        PeerRole::Viewer | PeerRole::Worker => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::admin::status::{JobId, SettingsPatch, TokenId};

    fn job() -> JobId {
        JobId([1; 16])
    }

    /// Every request variant; `IssueToken` once per role.
    fn matrix() -> Vec<AdminRequest> {
        let mut all = vec![
            AdminRequest::Subscribe {
                req_id: 1,
                status_ms: 1000,
                level: None,
                after: None,
            },
            AdminRequest::Status { req_id: 2 },
            AdminRequest::CancelToken {
                req_id: 4,
                id: TokenId(1),
            },
            AdminRequest::Revoke {
                req_id: 5,
                fingerprint: "ab".repeat(32),
            },
            AdminRequest::Rename {
                req_id: 6,
                fingerprint: "ab".repeat(32),
                name: "x".to_string(),
            },
            AdminRequest::CancelJob {
                req_id: 7,
                id: job(),
            },
            AdminRequest::DeleteJob {
                req_id: 8,
                id: job(),
            },
            AdminRequest::DisconnectWorker {
                req_id: 9,
                fingerprint: "ab".repeat(32),
            },
            AdminRequest::ApplySettings {
                req_id: 10,
                patch: SettingsPatch::default(),
            },
            AdminRequest::Restart { req_id: 11 },
            AdminRequest::FetchResult {
                req_id: 12,
                job: job(),
            },
        ];
        for role in [
            PeerRole::Viewer,
            PeerRole::Worker,
            PeerRole::Monitor,
            PeerRole::Admin,
        ] {
            all.push(AdminRequest::IssueToken {
                req_id: 3,
                role,
                name: "n".to_string(),
            });
        }
        all
    }

    /// What a monitor may send: the state, not a customer's picture.
    fn is_read(req: &AdminRequest) -> bool {
        matches!(
            req,
            AdminRequest::Subscribe { .. } | AdminRequest::Status { .. }
        )
    }

    fn is_privileged_token(req: &AdminRequest) -> bool {
        matches!(
            req,
            AdminRequest::IssueToken {
                role: PeerRole::Monitor | PeerRole::Admin,
                ..
            }
        )
    }

    #[test]
    fn local_may_do_everything() {
        for req in matrix() {
            assert_eq!(allowed(AccessRole::Local, &req), Ok(()), "{req:?}");
        }
    }

    #[test]
    fn monitor_may_only_read() {
        for req in matrix() {
            let result = allowed(AccessRole::Monitor, &req);
            if is_read(&req) {
                assert_eq!(result, Ok(()), "{req:?}");
            } else {
                let err = result.expect_err("a monitor cannot change anything");
                assert!(err.is_denied(), "{req:?}");
                assert!(err.message.contains("monitor access"), "{req:?}");
                assert!(err.message.contains(req.action()), "{req:?}");
            }
        }
    }

    #[test]
    fn admin_may_do_everything_but_privileged_tokens() {
        for req in matrix() {
            let result = allowed(AccessRole::Admin, &req);
            if is_privileged_token(&req) {
                let err = result.expect_err("a remote admin cannot make admin codes");
                assert!(err.is_denied(), "{req:?}");
                assert_eq!(err.message, NeverRemote::PrivilegedToken.reason());
            } else {
                assert_eq!(result, Ok(()), "{req:?}");
            }
        }
    }

    #[test]
    fn full_matrix_counts() {
        let all = matrix();
        assert_eq!(all.len(), 15);
        let ok = |role| all.iter().filter(|r| allowed(role, r).is_ok()).count();
        assert_eq!(ok(AccessRole::Local), 15);
        assert_eq!(ok(AccessRole::Admin), 13);
        assert_eq!(ok(AccessRole::Monitor), 2);
    }

    #[test]
    fn the_table_agrees_with_the_capability_flags() {
        for (role, caps) in [
            (AccessRole::Local, Capabilities::local()),
            (AccessRole::Admin, Capabilities::admin()),
            (AccessRole::Monitor, Capabilities::monitor()),
        ] {
            for req in matrix() {
                let flag = match &req {
                    AdminRequest::Subscribe { .. } | AdminRequest::Status { .. } => caps.view(),
                    AdminRequest::FetchResult { .. } => caps.fetch_results(),
                    AdminRequest::IssueToken { role, .. } => caps.can_issue(*role),
                    AdminRequest::CancelToken { .. } => caps.cancel_tokens(),
                    AdminRequest::Revoke { .. } => caps.revoke(),
                    AdminRequest::Rename { .. } => caps.rename(),
                    AdminRequest::CancelJob { .. } => caps.cancel_jobs(),
                    AdminRequest::DeleteJob { .. } => caps.delete_jobs(),
                    AdminRequest::DisconnectWorker { .. } => caps.disconnect_workers(),
                    AdminRequest::ApplySettings { .. } => caps.apply_settings(),
                    AdminRequest::Restart { .. } => caps.restart(),
                };
                assert_eq!(allowed(role, &req).is_ok(), flag, "{role:?} {req:?}");
            }
        }
    }

    #[test]
    fn never_remote_actions_are_refused_with_a_reason() {
        let mut reasons = Vec::new();
        for action in NeverRemote::ALL {
            let err = never_remote_denial(action);
            assert!(err.is_denied());
            assert!(err.message.contains("own computer"), "{action:?}");
            assert!(
                !reasons.contains(&err.message),
                "{action:?} repeats a reason"
            );
            reasons.push(err.message);
        }
        assert_eq!(reasons.len(), 7);
    }

    #[test]
    fn privileged_tokens_are_refused_for_every_remote_role() {
        for role in [PeerRole::Monitor, PeerRole::Admin] {
            let req = AdminRequest::IssueToken {
                req_id: 1,
                role,
                name: "Laptop".to_string(),
            };
            for who in [AccessRole::Admin, AccessRole::Monitor] {
                assert!(allowed(who, &req).is_err(), "{who:?} {role:?}");
            }
            assert!(allowed(AccessRole::Local, &req).is_ok());
        }
    }

    #[test]
    fn capabilities_local_admin_monitor() {
        let local = Capabilities::local();
        assert!(local.is_local() && !local.is_remote() && !local.is_read_only());
        assert!(local.stop() && local.change_network() && local.can_issue(PeerRole::Admin));

        let admin = Capabilities::admin();
        assert_eq!(admin.role, AccessRole::Admin);
        assert!(admin.is_remote() && !admin.is_read_only());
        assert!(admin.revoke() && admin.apply_settings() && admin.restart());
        assert!(admin.can_issue(PeerRole::Viewer) && admin.can_issue(PeerRole::Worker));
        assert!(!admin.can_issue(PeerRole::Admin) && !admin.can_issue(PeerRole::Monitor));
        assert!(!admin.stop() && !admin.change_network() && !admin.change_remote_admin());
        assert!(!admin.manage_secrets());

        let monitor = Capabilities::monitor();
        assert!(monitor.view() && !monitor.fetch_results());
        assert!(monitor.is_read_only());
        assert!(!monitor.can_issue(PeerRole::Viewer));
        assert!(!monitor.revoke() && !monitor.restart() && !monitor.apply_settings());

        let none = Capabilities::none(AccessRole::Monitor);
        assert!(!none.view() && none.is_read_only());
        assert_eq!(Capabilities::local().denied_reason(), "");
        assert_ne!(monitor.denied_reason(), "");
        assert_ne!(admin.denied_reason(), "");
    }

    /// The bit field behind `Capabilities` (it replaced sixteen `bool` fields under a lint
    /// exception): every role holds exactly the capabilities of its table, and every named
    /// accessor reads its own bit.
    #[test]
    fn each_role_holds_exactly_its_capabilities() {
        let accessor = |caps: &Capabilities, capability: Capability| match capability {
            Capability::View => caps.view(),
            Capability::FetchResults => caps.fetch_results(),
            Capability::IssueTokens => caps.issue_tokens(),
            Capability::CancelTokens => caps.cancel_tokens(),
            Capability::Revoke => caps.revoke(),
            Capability::Rename => caps.rename(),
            Capability::CancelJobs => caps.cancel_jobs(),
            Capability::DeleteJobs => caps.delete_jobs(),
            Capability::DisconnectWorkers => caps.disconnect_workers(),
            Capability::ApplySettings => caps.apply_settings(),
            Capability::Restart => caps.restart(),
            Capability::Stop => caps.stop(),
            Capability::ChangeNetwork => caps.change_network(),
            Capability::ChangeRemoteAdmin => caps.change_remote_admin(),
            Capability::IssuePrivilegedTokens => caps.issue_privileged_tokens(),
            Capability::ManageSecrets => caps.manage_secrets(),
        };
        let local = Capabilities::local();
        let admin = Capabilities::admin();
        let monitor = Capabilities::monitor();
        let none = Capabilities::none(AccessRole::Admin);
        assert_eq!(none.role, AccessRole::Admin);
        for capability in Capability::ALL {
            assert!(local.can(capability), "{capability:?}");
            assert_eq!(local.can(capability), accessor(&local, capability));
            let remote_may = !Capability::NEVER_REMOTE.contains(&capability);
            assert_eq!(admin.can(capability), remote_may, "{capability:?}");
            assert_eq!(admin.can(capability), accessor(&admin, capability));
            assert_eq!(
                monitor.can(capability),
                capability == Capability::View,
                "{capability:?}"
            );
            assert_eq!(monitor.can(capability), accessor(&monitor, capability));
            assert!(!none.can(capability), "{capability:?}");
        }
    }

    #[test]
    fn capabilities_round_trip() {
        for caps in [
            Capabilities::local(),
            Capabilities::admin(),
            Capabilities::monitor(),
        ] {
            let text = serde_json::to_string(&caps).unwrap();
            assert_eq!(serde_json::from_str::<Capabilities>(&text).unwrap(), caps);
        }
    }

    #[test]
    fn hello_roles_map_to_access_roles() {
        assert_eq!(
            access_role_for(PeerRole::Monitor),
            Some(AccessRole::Monitor)
        );
        assert_eq!(access_role_for(PeerRole::Admin), Some(AccessRole::Admin));
        assert_eq!(access_role_for(PeerRole::Viewer), None);
        assert_eq!(access_role_for(PeerRole::Worker), None);
    }
}
