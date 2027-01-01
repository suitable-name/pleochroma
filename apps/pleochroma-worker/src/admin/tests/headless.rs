//! Settings on a coordinator without a settings file (a headless one): the live knobs apply,
//! everything else is refused whole.

use super::{Fixture, admit, ask, next_push_matching};
use crate::admin::restart;
use pleochroma_net::{
    admin::{
        protocol::{AdminPush, AdminReply, AdminRequest},
        status::{CoordinatorEvent, SettingsPatch},
    },
    messages::PeerRole,
};

/// A headless coordinator takes the live knobs and refuses everything else whole.
#[test]
fn a_headless_coordinator_applies_only_live_settings_and_announces_the_change() {
    let _hook = crate::blocks::lock::lock(&restart::TEST_LOCK);
    restart::clear_hook();
    let fx = Fixture::start(true, false);
    let bundle = fx.device("ops", PeerRole::Admin);
    let mut client = admit(fx.addr(), &bundle, PeerRole::Admin).expect("an admin is admitted");
    let mut seen = Vec::new();
    assert_eq!(
        ask(
            &mut client,
            &AdminRequest::Subscribe {
                req_id: 1,
                status_ms: 1000,
                level: None,
                after: None,
            },
            &mut seen
        ),
        Ok(AdminReply::Done)
    );

    // A mixed patch is refused as a whole, in plain words; the live knob is not half applied.
    let mixed = ask(
        &mut client,
        &AdminRequest::ApplySettings {
            req_id: 2,
            patch: SettingsPatch {
                whole_image_seconds: Some(33),
                job_retention_days: Some(30),
                ..SettingsPatch::default()
            },
        },
        &mut seen,
    )
    .unwrap_err();
    assert!(
        mixed.message.contains("without a settings file"),
        "{}",
        mixed.message
    );
    assert!(
        fx.handle
            .coordinator
            .as_ref()
            .is_some_and(|c| c.job_config().whole_image_secs != 33.0),
        "a refused patch changes nothing"
    );

    // Only live fields: applied, and the activity feed hears about it.
    let live = SettingsPatch {
        whole_image_seconds: Some(33),
        ..SettingsPatch::default()
    };
    assert_eq!(
        ask(
            &mut client,
            &AdminRequest::ApplySettings {
                req_id: 3,
                patch: live.clone(),
            },
            &mut seen
        ),
        Ok(AdminReply::Done)
    );
    let pushed = next_push_matching(&mut client, &mut seen, |push| {
        matches!(
            push,
            AdminPush::Event(CoordinatorEvent::SettingsChanged { .. })
        )
    });
    assert!(matches!(pushed, AdminPush::Event(_)));

    // The same value again changes nothing and is still a success, not a refusal.
    assert_eq!(
        ask(
            &mut client,
            &AdminRequest::ApplySettings {
                req_id: 4,
                patch: live,
            },
            &mut seen
        ),
        Ok(AdminReply::Done)
    );
}

/// A headless coordinator takes the own render lane settings live instead of refusing them.
#[test]
fn a_headless_coordinator_applies_a_render_patch_live() {
    let _hook = crate::blocks::lock::lock(&restart::TEST_LOCK);
    restart::clear_hook();
    let fx = Fixture::start(true, false);
    let bundle = fx.device("ops", PeerRole::Admin);
    let mut client = admit(fx.addr(), &bundle, PeerRole::Admin).expect("an admin is admitted");
    let mut seen = Vec::new();
    let patch = SettingsPatch {
        render_mode: Some(pleochroma_net::admin::status::RenderMode::CpuOnly),
        render_threads: Some(3),
        ..SettingsPatch::default()
    };
    assert!(!patch.sets_restart_fields());
    assert_eq!(
        ask(
            &mut client,
            &AdminRequest::ApplySettings { req_id: 1, patch },
            &mut seen
        ),
        Ok(AdminReply::Done)
    );
    let lane = fx
        .handle
        .coordinator
        .as_ref()
        .expect("the fixture schedules jobs")
        .own_slot()
        .state();
    assert_eq!(lane.setup.threads, 3);
    assert_eq!(lane.setup.compute_mode, crate::cli::ComputeMode::OnlyCpu);
}
