//! Every administrative action reaches the audit trail, whatever it was and however it ended.

use crate::test_support::{TempDir, args::insecure_args};
use pleochroma_net::{
    admin::status::{CoordinatorEvent, JobId, SettingsPatch, TokenId},
    messages::PeerRole,
};
use std::time::Duration;

/// Each action of a remote administrator is audited under the administrator's name, the ones
/// this coordinator refuses as refusals. Fails when an action stops calling the audit, on its
/// success path or on its failure path.
#[test]
fn every_administrative_action_is_audited_with_its_origin_also_when_it_fails() {
    let dir = TempDir::new("audit-every-action");
    let handle = crate::serve::start(&insecure_args(dir.join("absent.sqlite")))
        .expect("the coordinator starts");
    let events = handle.events();

    assert!(
        handle
            .issue_token_as("ops", PeerRole::Viewer, "Phone")
            .is_err()
    );
    handle.cancel_token_as("ops", TokenId(5));
    assert!(handle.revoke_as("ops", &[7; 32]).is_err());
    assert!(handle.rename_as("ops", &[7; 32], "Desk").is_err());
    assert!(handle.cancel_job_as(JobId([1; 16]), "ops").is_err());
    assert!(handle.delete_job_as(JobId([1; 16]), "ops").is_err());
    assert!(handle.disconnect_worker_as(&[7; 32], "ops").is_err());
    handle
        .apply_settings_as("ops", &SettingsPatch::default())
        .expect("an empty patch is applied");

    let audited: Vec<(String, String)> = events
        .try_iter()
        .filter_map(|event| match event {
            CoordinatorEvent::AdminAction { who, action, .. } => Some((who, action)),
            _ => None,
        })
        .collect();
    let expected: Vec<(String, String)> = [
        "refused: make pairing code",
        "cancelled pairing code",
        "refused: remove access",
        "refused: rename device",
        "refused: cancel job",
        "refused: delete job",
        "refused: disconnect render computer",
        "applied settings",
    ]
    .iter()
    .map(|action| ("ops".to_owned(), (*action).to_owned()))
    .collect();
    assert_eq!(audited, expected);
    assert!(handle.shutdown(Duration::from_secs(10)).is_clean());
}
