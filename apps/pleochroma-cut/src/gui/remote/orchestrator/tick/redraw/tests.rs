use super::{
    super::{
        display_frame::{DisplayJob, submit_decode, submit_display_frame},
        testing::Rig,
    },
    *,
};
use crate::{
    gui::messages::MessageKind,
    harness_support::refuse_next_thread,
    settings::{LiveComputeTarget, LiveTransfer, SettingsFile, SettingsPersister},
};
use pleochroma_net::client::Accumulator;
use std::time::Duration;

const NOT_DRAWN_MESSAGE: &str = "The coordinator's picture could not be drawn: the worker \
                                 thread could not be created (refused).";

/// A rig of `transfer` whose first request was accepted.
fn accepted(transfer: LiveTransfer) -> Rig {
    let mut rig = Rig::new(LiveComputeTarget::RemoteOnly, transfer);
    rig.move_camera();
    rig.settle();
    rig.sent();
    rig.connected();
    rig
}

/// A rig whose redraw of the first sample was refused a thread.
fn refused_redraw() -> Rig {
    let rig = accepted(LiveTransfer::FullData);
    rig.ui.refuse("draw");
    rig.frame(1);
    rig
}

#[test]
fn a_refused_redraw_is_drawn_by_the_next_tick() {
    let mut rig = refused_redraw();
    assert!(lock(&rig.state).owed_redraw.is_some());
    assert!(rig.ui.pictures.borrow().is_empty());

    rig.tick();
    assert!(lock(&rig.state).owed_redraw.is_none());
    assert_eq!(
        *rig.ui.messages.borrow(),
        [(NOT_DRAWN_MESSAGE.to_owned(), MessageKind::Warning)]
    );
    rig.run_jobs();
    assert_eq!(rig.ui.pictures.borrow().len(), 1);

    let mut twice = accepted(LiveTransfer::FullData);
    for _ in 0..2 {
        twice.ui.refuse("draw");
        twice.frame(1);
        twice.tick();
    }
    assert_eq!(twice.ui.messages.borrow().len(), 1, "once for the epoch");

    let mut again = refused_redraw();
    again.ui.refuse("draw");
    again.tick();
    assert!(lock(&again.state).owed_redraw.is_some(), "kept again");
    again.tick();
    assert!(lock(&again.state).owed_redraw.is_none());
    assert_eq!(again.ui.messages.borrow().len(), 1);
}

#[test]
fn an_owed_job_goes_with_its_lane() {
    let rig = refused_redraw();
    rig.frame(1);
    assert!(lock(&rig.state).owed_redraw.is_none());
    assert!(rig.ui.redraw.borrow().is_some(), "the newer job is at the door");

    let finished = accepted(LiveTransfer::FinalPicture);
    finished.ui.refuse("decode");
    finished.picture(8);
    assert!(lock(&finished.state).owed_decode.is_some());
    finished.picture(16);
    assert!(lock(&finished.state).owed_decode.is_none());
    assert!(
        finished.ui.display.borrow().is_some(),
        "the newer picture is at the door"
    );

    let mut moved = refused_redraw();
    {
        let mut orch = lock(&moved.state);
        orch.owed_decode = Some(DisplayJob::idle(&moved.ctx, &moved.state, 0));
        orch.denoise_after = Some(moved.now + Duration::from_secs(5));
    }
    moved.move_camera();
    moved.tick();
    moved.run_jobs();
    let orch = lock(&moved.state);
    assert!(orch.owed_redraw.is_none());
    assert!(orch.owed_decode.is_none());
    assert!(orch.denoise_after.is_none());
    assert!(orch.refused_thread.is_none(), "dropped without a lane");
    drop(orch);
    assert!(moved.ui.pictures.borrow().is_empty());
    assert!(moved.ui.messages.borrow().is_empty());
}

#[test]
fn a_refused_redraw_or_decode_worker_is_started_by_the_next_job() {
    let temp = tempfile::tempdir().expect("a temporary settings folder");
    let settings = Arc::new(SettingsPersister::spawn(
        temp.path().join("settings.toml"),
        SettingsFile::default(),
    ));
    let ctx = Arc::new(Mutex::new(RenderContext::default()));
    let state = Arc::new(Mutex::new(Orchestrator::new(&ctx, &settings)));
    let redraw = |seq| RedrawJob {
        ui_weak: Weak::default(),
        render_ctx: Arc::clone(&ctx),
        state: Arc::clone(&state),
        width: 4,
        height: 4,
        preview: None,
        seq,
        at: Instant::now(),
    };

    let fault = refuse_next_thread("remote-redraw");
    let Err(refused) = submit_redraw(&state, redraw(1)) else {
        panic!("the thread was refused");
    };
    assert!(fault.reached());
    assert_eq!(refused.request.seq, 1);
    assert!(lock(&state).last_plain.is_none(), "nothing was drawn here");
    assert!(submit_redraw(&state, redraw(2)).is_ok());

    let fault = refuse_next_thread("remote-display");
    let Err(refused) = submit_decode(&state, DisplayJob::idle(&ctx, &state, 1)) else {
        panic!("the thread was refused");
    };
    assert!(fault.reached());
    assert_eq!(refused.request.seq, 1);
    assert!(lock(&state).last_redraw_at.is_none(), "nothing was shown here");
    assert!(submit_decode(&state, DisplayJob::idle(&ctx, &state, 2)).is_ok());
}

#[test]
fn a_burst_of_frames_hands_every_job_to_the_door_with_a_newer_number() {
    let rig = accepted(LiveTransfer::FullData);
    let kept = |rig: &Rig| rig.ui.redraw.borrow().as_ref().map(|job| job.seq);
    rig.frame(1);
    let first = kept(&rig).expect("a redraw job");
    rig.frame(1);
    rig.frame(1);
    assert_eq!(kept(&rig), Some(first + 2));
    assert!(lock(&rig.state).last_redraw_at.is_some());

    let finished = accepted(LiveTransfer::FinalPicture);
    finished.picture(8);
    finished.picture(16);
    assert!(finished.ui.display.borrow_mut().take().is_some());
    assert!(finished.ui.display.borrow().is_none());

    let idle = Rig::new(LiveComputeTarget::RemoteOnly, LiveTransfer::FinalPicture);
    let accumulator = Arc::new(Mutex::new(Accumulator::new(4, 4)));
    submit_display_frame(idle.tick_parts(), &accumulator, (4, 4), None);
    assert!(idle.ui.display.borrow().is_none());
}

#[test]
fn a_stored_picture_is_shown_again_without_a_copy() {
    let rig = accepted(LiveTransfer::FullData);
    rig.frame(1);
    rig.run_jobs();
    redraw_from_epoch(rig.tick_parts(), 4, 4, None, rig.now);
    rig.run_jobs();

    let generation = rig.epoch().scene_generation();
    let pictures = rig.ui.pictures.borrow();
    let shown: Vec<_> = pictures
        .iter()
        .map(|(generation, pixels)| (*generation, pixels.as_slice().as_ptr()))
        .collect();
    let stored = lock(&rig.state)
        .last_plain
        .as_ref()
        .map(|frame| frame.pixels.as_slice().as_ptr())
        .expect("a stored picture");
    assert_eq!(shown, [(generation, stored), (generation, stored)]);
}

#[test]
fn a_drawn_picture_of_a_replaced_epoch_is_not_shown() {
    let mut rig = accepted(LiveTransfer::FullData);
    rig.frame(1);
    let job = rig.ui.redraw.borrow_mut().take().expect("a redraw job");
    let drawn = draw(&job).expect("a picture");
    rig.move_camera();
    rig.tick();
    show(rig.tick_parts(), drawn);
    assert!(rig.ui.pictures.borrow().is_empty());
}

/// A result is shown only for the epoch both the lane and the render
/// context still hold, and never while the render thread draws the combined image. Fails when
/// a released epoch (lane not yet reconciled) or a switch to `Both` lets the result through.
#[test]
fn a_result_is_deliverable_only_for_the_live_epoch_outside_both() {
    let epoch = Arc::new(LiveEpoch::new(4, 4, 8).for_scene(1));
    let other = Arc::new(LiveEpoch::new(4, 4, 8).for_scene(1));
    assert!(epoch_is_current(Some(&epoch), Some(&epoch), false, &epoch));
    assert!(
        !epoch_is_current(Some(&epoch), None, false, &epoch),
        "the render thread released the epoch; the lane is dropped only on a later tick"
    );
    assert!(
        !epoch_is_current(Some(&epoch), Some(&other), false, &epoch),
        "the context holds a replacement epoch"
    );
    assert!(
        !epoch_is_current(Some(&epoch), Some(&epoch), true, &epoch),
        "switched to Both: the render thread owns the image"
    );
    assert!(
        !epoch_is_current(None, Some(&epoch), false, &epoch),
        "no lane"
    );
}

/// The same rule through the production `deliverable`, with a real context and orchestrator:
/// a released epoch is not delivered, and an accepted result is not delivered twice.
#[test]
fn deliverable_follows_the_render_contexts_epoch() {
    let temp = tempfile::tempdir().expect("a temporary settings folder");
    let settings = Arc::new(SettingsPersister::spawn(
        temp.path().join("settings.toml"),
        SettingsFile::default(),
    ));
    let ctx = Arc::new(Mutex::new(RenderContext::default()));
    let state = Arc::new(Mutex::new(Orchestrator::new(&ctx, &settings)));
    let epoch = Arc::new(LiveEpoch::new(4, 4, 8).for_scene(1));
    lock(&state).live_lane = Some(crate::bridge::remote::live_lane::LiveLane::new(
        Arc::clone(&epoch),
        false,
    ));
    {
        let mut held = RenderContext::lock(&ctx);
        held.live_compute_target = LiveComputeTarget::RemoteOnly;
        held.live_epoch = Some(Arc::clone(&epoch));
    }
    assert!(deliverable(&state, &ctx, &epoch, 1));
    assert!(
        !deliverable(&state, &ctx, &epoch, 1),
        "the same result is not shown twice"
    );

    RenderContext::lock(&ctx).release_remote();
    assert!(
        !deliverable(&state, &ctx, &epoch, 2),
        "the render thread released the epoch before the lane was reconciled"
    );
}

/// A redraw result is shown only when it is newer than the one on
/// screen. One that finished late (an older job) or twice is dropped, and the newest wins.
#[test]
fn a_result_older_than_the_one_shown_is_dropped() {
    let mut shown = 0;
    assert!(accept_newer(&mut shown, 1));
    assert!(
        accept_newer(&mut shown, 3),
        "a newer job may skip the ones it replaced"
    );
    assert!(
        !accept_newer(&mut shown, 2),
        "job 2 finished after job 3 was shown"
    );
    assert!(
        !accept_newer(&mut shown, 3),
        "the same result is not shown twice"
    );
    assert_eq!(shown, 3);
}
