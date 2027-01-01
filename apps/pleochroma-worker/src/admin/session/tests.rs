use super::*;
use pleochroma_net::admin::status::{CoordinatorState, DeviceStatus};

#[test]
fn the_stable_view_ignores_the_clock_and_nothing_else() {
    let mut status = CoordinatorStatus::minimal("Studio", "0.12.0", 45, CoordinatorState::Running);
    let mut device = DeviceStatus::new("Laptop", "ab".repeat(32), PeerRole::Admin);
    device.online = true;
    device.last_seen = Some(100);
    status.devices.push(device);

    let first = stable_view(&status);
    status.devices[0].last_seen = Some(101);
    assert_eq!(
        stable_view(&status),
        first,
        "a later last-seen is no change"
    );
    status.now = 1_700_000_000;
    assert_eq!(
        stable_view(&status),
        first,
        "the coordinator's clock moves every second and is no change"
    );
    status.devices[0].online = false;
    assert_ne!(stable_view(&status), first, "a device going offline is");
    status.warnings.push("Encryption is off".to_owned());
    assert_ne!(stable_view(&status), first);
}

fn push_with(events: crate::control::events::EventReceiver, now: Instant) -> Push {
    Push {
        every: Duration::from_secs(1),
        next_status: now + Duration::from_secs(3600),
        sent: Some(CoordinatorStatus::minimal(
            "Studio",
            "0.12.0",
            45,
            CoordinatorState::Running,
        )),
        level: None,
        backlog: VecDeque::new(),
        events,
        logs: None,
        next_heartbeat: now + Duration::from_secs(3600),
    }
}

/// A session whose events were skipped sends the full status at once, even when it
/// looks the same as the last one, and one that missed nothing keeps its schedule.
#[test]
fn a_session_that_missed_events_sends_a_full_status_at_once() {
    let now = Instant::now();
    let (sender, receiver) = crate::control::events::event_channel();
    let mut push = push_with(receiver, now);

    assert!(!push.after_gap(now), "nothing was missed");
    assert!(push.sent.is_some());
    assert!(push.next_status > now);

    assert!(sender.send_lagged(7));
    // The notice sits in front of the next event: drain it the way the pump does.
    assert!(sender.send(CoordinatorEvent::SettingsChanged {
        summary: "x".to_owned()
    }));
    assert!(push.events.try_recv().is_ok());
    assert!(push.after_gap(now), "the gap was reported");
    assert!(
        push.sent.is_none(),
        "the last status is forgotten, so it is sent again"
    );
    assert!(push.next_status <= now, "the status is due now");
    assert!(!push.after_gap(now), "the gap is reported once");
}

#[test]
fn a_fingerprint_must_be_sixty_four_hex_characters() {
    assert!(parse_fingerprint(&"ab".repeat(32)).is_ok());
    assert!(parse_fingerprint("abc").is_err());
    let error = parse_fingerprint(&"zz".repeat(32)).unwrap_err();
    assert_eq!(error.code, error_codes::VALIDATION_FAILED);
}

#[test]
fn names_in_the_audit_line_lose_control_characters() {
    assert_eq!(clean("Wall\r\nPC"), "WallPC");
}

/// Fails when the coordinator window gets a control that asks for a job's picture: it has
/// none, so a monitor session is never offered one that would be refused.
#[test]
fn the_coordinator_window_offers_no_picture_fetch() {
    let mut folders = vec![std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/gui")];
    let mut sources = 0;
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).expect("a folder of the window") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let source = std::fs::read_to_string(&path).expect("a source file");
                assert!(!source.contains("FetchResult"), "{}", path.display());
                sources += 1;
            }
        }
    }
    assert!(sources > 20, "the window's sources were read: {sources}");
}

/// A monitor is refused the picture of a job, by the one permission table. An
/// administrator is not refused. (The refusal's log line and event are checked through a real
/// session in `admin::tests`, and in `control::audit`.)
#[test]
fn a_monitor_asking_for_a_picture_is_refused_by_the_permission_table() {
    let request = AdminRequest::FetchResult {
        req_id: 4,
        job: JobId([9; 16]),
    };
    let denied = permissions::allowed(AccessRole::Monitor, &request)
        .expect_err("a monitor may not fetch a picture");
    assert!(denied.is_denied());
    assert!(permissions::allowed(AccessRole::Admin, &request).is_ok());
}
