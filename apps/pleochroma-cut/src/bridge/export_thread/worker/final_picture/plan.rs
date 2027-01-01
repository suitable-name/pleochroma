//! The transfer of one picture: [`planned_transfer`] chooses it and says which choice of the
//! cutter it leaves out.

use super::super::{taps::RenderTaps, types::AccumulationCarry};
use crate::bridge::{
    export_thread::{
        params::{ComputeTarget, RemoteSelection},
        remote::{TransferPlan, final_picture_refused, plan_export_transfer},
        scene_snapshot::SceneSnapshot,
    },
    remote::{inclusions_refusal, remote_can_render},
};
use pleochroma::renderer::accel::PathCacheSettings;

/// What the cutter reads when adaptive sampling takes the place of the chosen transfer.
const ADAPTIVE_NEEDS_FULL_DATA_NOTE: &str =
    "Final Picture Only is not used: adaptive sampling needs Full Data.";

/// Final-image transfer has no linear sums and always begins at sample zero.
const fn needs_full_data(taps: &RenderTaps) -> bool {
    taps.sample_offset != 0 || taps.sink.is_some() || taps.adaptive.is_some()
}

/// The transfer of one picture, and the sentence about a choice of the cutter that it leaves out.
pub(super) struct PlannedTransfer {
    /// How the picture travels.
    pub(super) plan: TransferPlan,
    /// What the cutter reads about a choice that is not used.
    pub(super) note: Option<&'static str>,
}

/// Chooses the transfer. An adaptive render runs its own pass loop (`render_adaptive_on_ctx`,
/// which also drives the remote lane). A finished picture from the coordinator would be rendered
/// without the adaptive taps, so it never takes that transfer.
pub(super) fn planned_transfer(
    scene: &SceneSnapshot,
    remote: &RemoteSelection,
    carry: &AccumulationCarry,
) -> PlannedTransfer {
    let stamp = carry.final_picture_worker.as_ref();
    let plan = plan_export_transfer(
        remote.transfer,
        remote.compute_target,
        remote.worker.is_some(),
        // Only a map that cannot be sent at all rules final pictures out up front; a
        // remote's own HDR support is checked against its WELCOME when the request is
        // dispatched (a remote without it fails the attempt, which falls back).
        remote_can_render(scene.env_map.as_ref(), true).is_err()
            || inclusions_refusal(scene.engine.is_ray(), &scene.material, &scene.effects).is_err(),
        carry.final_picture_transfer.declined() || stamp.is_some_and(final_picture_refused),
    );
    let (plan, note) = if needs_full_data(&carry.taps) {
        let dropped =
            matches!(plan, TransferPlan::FinalPicture) && carry.taps.adaptive.is_some();
        (
            TransferPlan::FullData,
            dropped.then_some(ADAPTIVE_NEEDS_FULL_DATA_NOTE),
        )
    } else {
        (plan, None)
    };
    let note = note.or_else(|| {
        unused_cache_note(&carry.taps, scene.engine.is_ray(), remote.compute_target, plan)
    });
    PlannedTransfer { plan, note }
}

/// Why a cache that was to be kept is not made on this computer. Nothing for an adaptive render,
/// for which a coordinator keeps a cache of its own, and for a Ray-Traced one, which has none.
pub(super) const fn unused_cache_note(
    taps: &RenderTaps,
    is_ray: bool,
    compute_target: ComputeTarget,
    plan: TransferPlan,
) -> Option<&'static str> {
    let kept = matches!(
        taps.path_cache,
        Some(PathCacheSettings { persist: true, .. })
    );
    if !kept || taps.adaptive.is_some() || is_ray {
        return None;
    }
    if matches!(plan, TransferPlan::FinalPicture) {
        Some("Path Cache is not used: the coordinator renders the finished picture.")
    } else if matches!(compute_target, ComputeTarget::RemoteOnly) {
        Some("Path Cache is not used: with Remote Only this computer renders nothing.")
    } else {
        None
    }
}
