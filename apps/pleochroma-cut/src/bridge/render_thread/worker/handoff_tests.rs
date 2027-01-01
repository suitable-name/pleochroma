//! The render loop releasing an old remote epoch writes back only while the
//! context still holds that epoch. A newer one installed during the loop's blocked local work
//! keeps its claim on the display and its reserved samples.

use super::{
    state::LiveLoop,
    test_support::{SilentUi, live_loop},
};
use crate::bridge::{
    render_thread::{
        RenderContext,
        context::{FrameInputs, snapshot_frame_inputs},
    },
    sample_cursor::{LiveEpoch, tests::apply_frame},
};
use pleochroma_dispatch::SampleRange;
use pleochroma_net::client::Accumulator;
use std::{
    sync::{Arc, Mutex, atomic::Ordering},
    time::Instant,
};

/// Why the loop releases the old epoch.
#[derive(Clone, Copy, Debug)]
enum Release {
    /// A scene edit arrives while the epoch owns the picture.
    ForeignEdit,
    /// The epoch was dispatched for another scene than the frame traces.
    SceneMismatch,
}

/// Hands the picture to `epoch` in one locked edit, as the live dispatch does.
fn install(ctx: &Mutex<RenderContext>, epoch: &Arc<LiveEpoch>, display_only: bool) {
    let mut held = RenderContext::lock(ctx);
    held.remote.active = true;
    held.remote.display_only = display_only;
    held.dirty = true;
    held.live_epoch = Some(Arc::clone(epoch));
}

/// A live loop and the snapshot of a frame that will release epoch A, taken before the
/// local work that the release waits behind.
fn loop_about_to_release(release: Release) -> (LiveLoop, FrameInputs) {
    let ctx = Arc::new(Mutex::new(RenderContext::default()));
    let scene = {
        let mut held = RenderContext::lock(&ctx);
        held.width = 8;
        held.height = 8;
        held.switches.stone_shadow = false;
        held.scene_generation()
    };
    let generation = match release {
        Release::ForeignEdit => scene,
        Release::SceneMismatch => scene + 100,
    };
    let a = Arc::new(LiveEpoch::new(8, 8, 16).for_scene(generation));
    install(&ctx, &a, false);
    let mut live = live_loop(&ctx, SilentUi);
    if matches!(release, Release::ForeignEdit) {
        let first = live.frame(snapshot_frame_inputs(&ctx), Instant::now());
        assert!(first.remote.active, "A owns the picture");
        RenderContext::lock(&ctx).dirty = true;
    }
    let inp = snapshot_frame_inputs(&ctx);
    (live, inp)
}

/// What the context holds of the hand-off: the epoch, whether the remote lane is active and
/// whether it only displays.
fn hand_off_of(ctx: &Mutex<RenderContext>) -> (Option<Arc<LiveEpoch>>, bool, bool) {
    let held = RenderContext::lock(ctx);
    (
        held.live_epoch.clone(),
        held.remote.active,
        held.remote.display_only,
    )
}

/// The loop's own release is not an edit: the frame it is building keeps its token, and
/// nothing asks for another picture.
#[test]
fn releasing_the_remote_part_keeps_the_frame_that_releases_it() {
    let (mut live, inp) = loop_about_to_release(Release::ForeignEdit);
    let cancel = Arc::clone(&inp.cancel);
    let frame = live.frame(inp, Instant::now());
    let (redisplay, dirty) = {
        let held = live.ctx.lock().unwrap();
        (held.redisplay_requested, held.dirty)
    };
    let (held, active, display_only) = hand_off_of(&live.ctx);
    assert!(!frame.remote.active);
    assert!(!cancel.load(Ordering::Acquire));
    assert!(!redisplay && !dirty);
    assert!(held.is_none() && !active && !display_only);
}

/// An epoch of another scene stops the frame and starts again.
#[test]
fn releasing_an_epoch_of_another_scene_cancels_the_frame() {
    let (mut live, inp) = loop_about_to_release(Release::SceneMismatch);
    let cancel = Arc::clone(&inp.cancel);
    live.frame(inp, Instant::now());
    assert!(cancel.load(Ordering::Acquire));
    let next = snapshot_frame_inputs(&live.ctx);
    assert!(next.loop_flags.dirty);
    assert!(!next.cancel.load(Ordering::Acquire));
}

/// Fails when the writeback releases whatever epoch the context holds by then, in either
/// release path. The control, with no newer epoch, releases A.
#[test]
fn a_newer_epoch_survives_the_release_of_the_old_one() {
    for release in [Release::ForeignEdit, Release::SceneMismatch] {
        let (mut live, inp) = loop_about_to_release(release);
        let frame = live.frame(inp, Instant::now());
        assert!(!frame.remote.active, "control, {release:?}: A is released");
        let (held, active, _) = hand_off_of(&live.ctx);
        assert!(held.is_none(), "control, {release:?}");
        assert!(!active, "control, {release:?}");

        let (mut live, inp) = loop_about_to_release(release);
        // While A's local work is blocked: B takes over and reserves samples 0..4.
        let scene = RenderContext::lock(&live.ctx).scene_generation();
        let b = Arc::new(LiveEpoch::new(8, 8, 16).for_scene(scene));
        let reserved = b.claim_remote(4).expect("B has samples");
        let chunk = Arc::new(Mutex::new(Accumulator::new(8, 8)));
        chunk
            .lock()
            .expect("a new accumulator")
            .begin_request_for_range(1, reserved.first_sample(), reserved.samples());
        b.begin_chunk(reserved, Arc::clone(&chunk));
        install(&live.ctx, &b, true);

        let frame = live.frame(inp, Instant::now());
        assert!(
            !frame.remote.active,
            "{release:?}: the old frame still releases A"
        );
        let (held, active, display_only) = hand_off_of(&live.ctx);
        assert!(
            held.is_some_and(|epoch| Arc::ptr_eq(&epoch, &b)),
            "{release:?}: B stays installed"
        );
        assert!(active, "{release:?}: B owns the picture");
        assert!(display_only, "{release:?}");
        let free = b.claim_local(16).expect("B's unreserved samples");
        assert_eq!(Some(free), SampleRange::new(4, 12), "0..4 stay reserved");
        b.return_to_local(free);

        // B is delivered, and the next frame takes it up.
        apply_frame(&chunk, 1, 0, 4, 1.0);
        let end = b.finish_chunk().expect("B's chunk is in flight");
        assert_eq!((end.range, end.done), (reserved, 4), "{release:?}");
        let next = snapshot_frame_inputs(&live.ctx);
        let frame = live.frame(next, Instant::now());
        assert!(
            frame.remote.active,
            "{release:?}: B's own hand-off keeps it"
        );
        assert!(RenderContext::lock(&live.ctx).live_epoch.is_some());
    }
}
