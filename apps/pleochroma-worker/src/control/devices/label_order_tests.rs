//! The order of a rename: every new label is worked out before the first file is written.

use crate::{
    control::state::{ControlParts, ControlState},
    test_support::TempDir,
};
use pleochroma_net::tls::append_to_allowlist;
use std::fs::read_to_string;

/// A name that a later list cannot take leaves an earlier list unwritten. The render
/// computers' list takes "admin:desk" (it prefixes the label), the viewers' list refuses it.
/// Fails when a label is worked out just before its own file is written.
#[test]
fn a_name_one_list_cannot_take_leaves_every_list_unwritten() {
    let dir = TempDir::new("rename-order");
    let workers = dir.join("allowlist-workers.txt");
    let viewers = dir.join("allowlist-viewers.txt");
    append_to_allowlist(&workers, &[3; 32], "worker:attic").expect("listed");
    append_to_allowlist(&viewers, &[3; 32], "attic").expect("listed");
    let workers_before = read_to_string(&workers).expect("readable");
    let viewers_before = read_to_string(&viewers).expect("readable");
    let control = ControlState::new(ControlParts {
        pki_dir: Some(dir.path().to_path_buf()),
        viewer_registry: None,
        worker_registry: None,
        allowlists: vec![workers.clone(), viewers.clone()],
        remote_admin: false,
    });
    let events = control.events();

    assert!(control.rename(&[3; 32], "admin:desk").is_err());
    assert_eq!(read_to_string(&workers).expect("readable"), workers_before);
    assert_eq!(read_to_string(&viewers).expect("readable"), viewers_before);
    assert!(events.try_recv().is_err(), "nothing was renamed");

    control
        .rename(&[3; 32], "desk")
        .expect("a name every list takes");
    assert!(
        read_to_string(&workers)
            .expect("readable")
            .contains("worker:desk")
    );
}
