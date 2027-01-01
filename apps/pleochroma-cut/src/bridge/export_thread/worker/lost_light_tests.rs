//! What a remote worker's samples lost is said by the full-data export.

use super::{
    core::{RenderSetup, render_accumulation},
    types::{AccumulationCarry, AccumulationOutcome},
};
use crate::{
    bridge::{
        export_thread::{
            ExportProgress,
            params::{ComputeTarget, ExportParams},
            scene_snapshot::SceneSnapshot,
        },
        remote::lossy_peer::LossyPeer,
        render_thread::RenderContext,
        solve_note::SOLVE_NOTE,
    },
    settings::LocalComputeTarget,
};
use pleochroma::renderer::gpu_backend::GpuBackend;
use pleochroma_net::messages::LostLight;
use std::sync::{Mutex, atomic::AtomicBool};

/// How many messages of a remote-only export are `LostLight`, and how many notes say that light
/// was lost, when the worker's frames carry `lost`.
fn lost_messages(lost: LostLight) -> (usize, usize) {
    let peer = LossyPeer::start(lost);
    let scene = SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("scene");
    let mut seen = Vec::new();
    let outcome = render_accumulation(
        RenderSetup {
            scene: &scene,
            pose: (0.3, 0.2),
            params: ExportParams {
                engine: scene.engine,
                width: 8,
                height: 8,
                samples_per_pixel: 4,
                max_bounces: scene.max_bounces,
            },
            gpu: &GpuBackend::disabled(),
            local_compute: LocalComputeTarget::Cpu,
        },
        ComputeTarget::RemoteOnly,
        Some(peer.worker()),
        &mut AccumulationCarry::default(),
        &AtomicBool::new(false),
        |progress| seen.push(progress),
    );
    assert!(
        matches!(outcome, AccumulationOutcome::Completed(_)),
        "the scripted worker delivers every sample"
    );
    let messages = seen
        .iter()
        .filter(|message| matches!(message, ExportProgress::LostLight))
        .count();
    let notes = seen
        .iter()
        .filter(
            |message| matches!(message, ExportProgress::Note(text) if text.contains(SOLVE_NOTE)),
        )
        .count();
    (messages, notes)
}

/// Fails when the export says nothing about light only the remote worker's samples lost,
/// says it twice, says it as a note, or says it for a clean worker.
#[test]
fn a_full_data_export_says_once_what_the_worker_lost() {
    let lossy = LostLight {
        solves: 3,
        pixels: 2,
    };
    assert_eq!(lost_messages(lossy), (1, 0));
    assert_eq!(lost_messages(LostLight::NONE), (0, 0));
}
