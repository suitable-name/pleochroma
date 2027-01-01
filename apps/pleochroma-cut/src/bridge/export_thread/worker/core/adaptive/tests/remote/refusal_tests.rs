use super::*;
use crate::harness_support::refuse_next_thread;

#[test]
fn a_refused_tiles_lane_hands_its_tiles_on() {
    let scene = capture();
    let (size, cap) = (16, 16);
    let (local, _) = render_with_lane(
        &scene, (size, cap), RemoteLane::local_only(), ComputeTarget::LocalOnly,
    );
    let local = local.ok().expect("the local render completes");
    let reason = "The remote lane could not start: the worker thread could not be created (refused by the UI harness).";
    let calls = new_log();
    let fault = refuse_next_thread("export-remote-tiles");
    let lane = scripted_lane(&scene, size, &calls, None, false);
    let (fallback, reports) = render_with_lane(&scene, (size, cap), lane, ComputeTarget::Both);
    assert!(fault.reached());
    let fallback = fallback.ok().expect("local finishes the refused share");
    let bits = |pixel: Vec3| pixel.to_array().map(f32::to_bits);
    assert!(fallback.accum.into_iter().map(bits).eq(local.accum.into_iter().map(bits)));
    assert_eq!(fallback.adaptive, local.adaptive);
    assert!(reports.into_iter().filter_map(ExportProgress::into_note).any(|note| note.contains(reason)));
    assert!(calls.lock().expect("calls").is_empty());

    let fault = refuse_next_thread("export-remote-tiles");
    let lane = scripted_lane(&scene, size, &calls, None, true);
    let (remote, _) = render_with_lane(&scene, (size, cap), lane, ComputeTarget::RemoteOnly);
    assert!(fault.reached());
    let Err(AccumulationOutcome::Failed(message)) = remote else {
        panic!("Remote Only must fail on a refused lane");
    };
    assert_eq!(message, format!("The coordinator failed: {reason}"));
    assert!(calls.lock().expect("calls").is_empty());
}
