use super::{apply_bool, apply_int, apply_text, through_coordinator};
use crate::{
    control::backend::CoordinatorState,
    settings,
    test_support::{TempDir, gui::FakeBackend},
};

/// The queue a key's change is put on is chosen from [`through_coordinator`], so it must name
/// exactly the keys that call the coordinator's `apply_settings`. Fails when a key is missing
/// from it (a remote change waits on this computer's queue and holds back local writes) or a
/// file key is in it (a local write waits behind a remote computer).
#[test]
fn the_keys_named_for_the_coordinator_are_those_that_call_it() {
    let dir = TempDir::new("settings-keys");
    let _store = settings::init_for_test(dir.join("coordinator.toml"));
    let asked = |change: &dyn Fn(&FakeBackend)| {
        let backend = FakeBackend::new(CoordinatorState::Running);
        change(&backend);
        backend
            .calls()
            .iter()
            .any(|call| call.starts_with("apply_settings:"))
    };
    for key in [
        "close_to_tray",
        "keep_awake",
        "update_check",
        "high_contrast",
        "discovery",
        "allow_pairing",
        "accept_workers",
        "accept_any_cert",
    ] {
        let called = asked(&|backend| {
            let _ = apply_bool(backend, key, false);
        });
        assert_eq!(called, through_coordinator(key), "{key}");
    }
    for key in [
        "listen",
        "max_connections",
        "max_per_address",
        "job_memory",
        "whole_seconds",
        "whole_megapixels",
        "jobs_per_device",
        "interactive",
        "compression",
        "cpu_threads",
        "retention_days",
        "cache_mib",
    ] {
        let called = asked(&|backend| {
            let _ = apply_int(backend, key, 2);
        });
        assert_eq!(called, through_coordinator(key), "{key}");
    }
    for (key, text) in [
        ("name", "Another name"),
        ("bind_address", "127.0.0.1"),
        ("port", "9000"),
        ("cert_names", "studio.local"),
        ("pinned_worker", "render-01"),
        ("ov_viewer", ""),
        ("ov_viewer_enroll", ""),
        ("ov_worker", ""),
        ("ov_worker_enroll", ""),
    ] {
        let called = asked(&|backend| {
            let _ = apply_text(backend, key, text);
        });
        assert_eq!(called, through_coordinator(key), "{key}");
    }
}
