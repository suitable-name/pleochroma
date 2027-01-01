//! One live dispatch against a given window, for the UI harness. The live picture is held to
//! 4K by the resolution settings, so a frame too large to travel is reached only here.

use super::{
    Arc, LiveEpoch, LiveLane, Orchestrator, RenderContext, Tick, WorkerSettings,
    dispatch_next_chunk, lock,
};
use crate::{
    MainWindow,
    bridge::{
        export_thread::{SceneSnapshot, scene_state_for_job},
        remote::remote_render,
    },
    settings::SettingsPersister,
};
use slint::Weak;
use std::{sync::Mutex, time::Instant};

/// Runs [`dispatch_next_chunk`] for a fresh `RemoteOnly` lane of `edge` x `edge` pixels, with
/// the window `ui_weak` receiving what the cutter would be told. Returns whether a chunk went
/// out, or `None` when the lane could not be set up or the window is gone.
///
/// The orchestrator is the call's own and its request is forgotten before it returns, so the
/// refused connection behind it changes nothing afterwards.
pub fn probe_live_dispatch(ui_weak: &Weak<MainWindow>, edge: u32) -> Option<bool> {
    let folder = tempfile::tempdir().ok()?;
    let (settings, ..) =
        SettingsPersister::load_for_session(folder.path().join("settings.toml")).ok()?;
    let settings = Arc::new(settings);
    let render_ctx = Arc::new(Mutex::new(RenderContext::default()));
    let state = Arc::new(Mutex::new(Orchestrator::new(&render_ctx, &settings)));
    let snapshot = SceneSnapshot::capture_finished(&render_ctx, None).ok()?;
    let worker = WorkerSettings {
        address: "127.0.0.1:1".to_owned(),
        ..WorkerSettings::default()
    };
    let connection = remote_render::spawn_remote_connection(worker, || true).ok()?;
    {
        let mut s = lock(&state);
        let epoch = Arc::new(LiveEpoch::new(edge, edge, 100));
        s.live_lane = Some(LiveLane::new(epoch, true));
        s.lane_scene = Some(Arc::new(scene_state_for_job(&snapshot, edge, edge)));
        s.remote_connection = Some(connection);
    }
    let ui = ui_weak.upgrade()?;
    let tick = Tick {
        ui: &ui,
        render_ctx: &render_ctx,
        state: &state,
    };
    let sent = dispatch_next_chunk(tick, Instant::now());
    lock(&state).current_request_id = None;
    Some(sent)
}
