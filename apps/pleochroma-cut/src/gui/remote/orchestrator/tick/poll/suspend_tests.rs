use super::{super::testing::Rig, *};
use crate::{bridge::remote::remote_render::SentCommand, settings::LiveTransfer};
use pleochroma::renderer::engine::RenderEngine;

/// Starts (`true`) or ends (`false`) one cause of a suspension.
type Cause = fn(&mut RenderContext, bool);

/// Pause, a hidden picture and a running export.
const CAUSES: [(&str, Cause); 3] = [
    ("paused", |ctx, on| ctx.suspend.paused = on),
    ("hidden", |ctx, on| ctx.suspend.tab_visible = !on),
    ("export", |ctx, on| ctx.export_active_count = u32::from(on)),
];

fn set(rig: &Rig, cause: Cause, on: bool) {
    cause(&mut RenderContext::lock(&rig.ctx), on);
}

/// A Remote Only view of `transfer` whose first request was sent.
fn requested(transfer: LiveTransfer) -> Rig {
    let mut rig = Rig::new(LiveComputeTarget::RemoteOnly, transfer);
    rig.move_camera();
    rig.settle();
    rig
}

fn epoch_in_context(rig: &Rig) -> Option<Arc<crate::bridge::sample_cursor::LiveEpoch>> {
    RenderContext::lock(&rig.ctx).live_epoch.clone()
}

#[test]
fn a_finished_final_picture_survives_a_suspension() {
    for transfer in [LiveTransfer::FinalPicture, LiveTransfer::FullData] {
        for (name, cause) in CAUSES {
            let mut rig = requested(transfer);
            if transfer == LiveTransfer::FinalPicture {
                rig.sent();
                rig.connected();
                rig.picture(64);
                rig.done();
                rig.run_jobs();
                rig.tick();
            } else {
                rig.finish();
            }
            assert!(rig.lane_finished(), "{transfer:?} {name}");
            rig.sent();
            let epoch = rig.epoch();
            let (flags, restarts) = (rig.flags(), rig.restarts);

            set(&rig, cause, true);
            rig.tick();
            set(&rig, cause, false);
            rig.run(Duration::from_secs(2));

            assert!(rig.sent().is_empty(), "{transfer:?} {name}");
            assert!(
                epoch_in_context(&rig).is_some_and(|now| Arc::ptr_eq(&now, &epoch)),
                "{transfer:?} {name}"
            );
            assert_eq!((rig.flags(), rig.restarts), (flags, restarts), "{name}");
            assert!(rig.lane_finished(), "{transfer:?} {name}");
        }
    }
}

#[test]
fn an_unfinished_final_picture_is_requested_again_after_a_suspension() {
    let mut rig = requested(LiveTransfer::FinalPicture);
    rig.sent();
    rig.connected();

    RenderContext::lock(&rig.ctx).suspend.paused = true;
    rig.tick();
    assert!(matches!(rig.sent().as_slice(), [SentCommand::Cancel(1)]));
    assert!(epoch_in_context(&rig).is_none());
    assert!(!rig.has_lane());
    assert_eq!(rig.machine(), HandoffState::Idle);

    RenderContext::lock(&rig.ctx).suspend.paused = false;
    rig.run(Duration::from_secs(1));
    let sent = rig.sent();
    let [SentCommand::Render(render)] = sent.as_slice() else {
        panic!("one render, not {} commands", sent.len());
    };
    assert_eq!(
        (render.request.first_sample, render.request.samples),
        (0, 64)
    );
}

#[test]
fn a_full_data_lane_goes_on_where_the_suspension_cut_it() {
    let mut rig = requested(LiveTransfer::FullData);
    rig.sent();
    rig.connected();
    rig.frame(4);
    rig.sent();
    let epoch = rig.epoch();

    RenderContext::lock(&rig.ctx).suspend.paused = true;
    rig.tick();
    assert!(matches!(rig.sent().as_slice(), [SentCommand::Cancel(1)]));
    rig.cancelled();
    rig.run(Duration::from_secs(1));
    assert!(rig.sent().is_empty(), "nothing while paused");
    assert!(Arc::ptr_eq(&rig.epoch(), &epoch));
    assert_eq!(epoch.remote_done(), 4);

    RenderContext::lock(&rig.ctx).suspend.paused = false;
    rig.tick();
    let sent = rig.sent();
    let [SentCommand::Render(render)] = sent.as_slice() else {
        panic!("one render, not {} commands", sent.len());
    };
    assert_eq!(
        (render.request.first_sample, render.request.samples),
        (4, 4)
    );

    let mut early = Rig::new(LiveComputeTarget::RemoteOnly, LiveTransfer::FullData);
    RenderContext::lock(&early.ctx).suspend.paused = true;
    early.move_camera();
    early.settle();
    assert!(early.sent().is_empty(), "no lane, no command");
}

/// The end of a camera move is a fact about the camera, not about the coordinator.
#[test]
fn a_camera_move_ends_while_the_render_is_paused() {
    let moving = |rig: &Rig| RenderContext::lock(&rig.ctx).holds.camera_moving;
    for (name, cause) in CAUSES {
        let mut rig = Rig::new(LiveComputeTarget::Both, LiveTransfer::FullData);
        set(&rig, cause, true);
        rig.move_camera();
        for _ in 0..3 {
            rig.tick();
            assert!(moving(&rig), "{name}");
        }
        rig.tick();
        assert!(!moving(&rig), "{name}");
        assert_eq!(rig.machine(), HandoffState::Idle, "{name}");
        assert!(rig.sent().is_empty(), "{name}");
        assert_eq!(rig.ui.questions.get(), 0, "{name}");
        assert!(rig.ui.messages.borrow().is_empty(), "{name}");
        assert_eq!(lock(&rig.state).local_for, None, "{name}");

        set(&rig, cause, false);
        rig.run(Duration::from_secs(1));
        let renders = rig
            .sent()
            .iter()
            .filter(|command| matches!(command, SentCommand::Render(_)))
            .count();
        assert_eq!(renders, 1, "{name}");
    }
}

#[test]
fn remote_ray_ignores_path_pause_but_still_respects_visibility() {
    let ctx = Arc::new(Mutex::new(RenderContext {
        suspend: crate::bridge::render_thread::Suspension {
            paused: true,
            tab_visible: true,
        },
        ..RenderContext::default()
    }));
    assert!(!live_remote_allowed(&ctx));
    ctx.lock().unwrap().engine.engine = RenderEngine::RayTraced;
    assert!(live_remote_allowed(&ctx));
    ctx.lock().unwrap().suspend.tab_visible = false;
    assert!(!live_remote_allowed(&ctx));
    let mut state = ctx.lock().unwrap();
    state.suspend.tab_visible = true;
    state.engine.engine = RenderEngine::PathTraced;
    drop(state);
    assert!(!live_remote_allowed(&ctx));
}
