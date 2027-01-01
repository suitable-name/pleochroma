//! The remote half of an adaptive render.
//!
//! It holds [`RemoteLane`], the connection(s) that trace a share of each pass's live tiles on a
//! worker (live passes), and [`open`], which decides whether a render gets one.
//!
//! # When a render has a remote lane
//!
//! The ordinary export's checks apply (`lanes::resolve_remote_capability`: a worker is configured
//! and reachable, it can render, it takes color zones and oriented inclusions if the stone has
//! them, the frame fits its pixel cap). This loop adds one check: **a scene with an HDR
//! environment never goes remote**, because a live pass is not served for one. `Both` then
//! renders on this computer with a note saying why. `RemoteOnly` fails with the same sentence.
//!
//! # What a lane is
//!
//! One [`RemoteEngine`] per remote worker, in a fixed order, all behind one trait so the pass
//! loop and its tests do not care whether the other side is a socket or a function. A render
//! currently has at most one, since the export names one worker. The loop and
//! [`super::assignment`] handle any number. The connection belongs to the sweep ([`SweepLane`]);
//! a frame borrows it.

use super::{
    super::{
        super::types::{AccumulationCarry, AccumulationOutcome},
        lanes::{RenderJob, resolve_remote_capability},
    },
    sweep_lane::{Connect, SweepLane},
};
use crate::bridge::export_thread::{
    params::ComputeTarget,
    remote::{
        LivePassClient, LivePassFailure, LiveStream, RemoteCapability, scene_state_from_snapshot,
    },
};
use glam::Vec3;
use pleochroma::{optics::raytracer::FrameSolveReport, renderer::adaptive::LiveTiles};
use pleochroma_net::SceneState;
use std::sync::atomic::AtomicBool;

/// Message for `RemoteOnly` without a configured worker, saying where the render must run.
pub(super) const NO_WORKER: &str = "Adaptive sampling with Remote Only needs a coordinator; without one it \
                         renders on this computer only: choose Local Only or set a coordinator up.";

/// One remote worker as the pass loop sees it: it traces a chunk of a pass.
pub(super) trait RemoteEngine: Send {
    /// Traces the samples `samples.0..samples.0 + samples.1` of `scene` for the pixels of `live`
    /// and returns `(pass total, odd-sample total)` for each, in live-pixel order.
    ///
    /// # Errors
    ///
    /// Why the worker could not trace them; the loop then traces the tiles itself.
    fn trace(
        &mut self,
        scene: &SceneState,
        samples: (u32, u32),
        live: &LiveTiles,
        cancel: &AtomicBool,
    ) -> Result<Vec<(Vec3, Vec3)>, LivePassFailure>;

    /// What the replies since the last call lost to failed crystal boundary solves. The loop
    /// takes it after every [`Self::trace`] and keeps it only with pixels it merged.
    fn take_lost(&mut self) -> FrameSolveReport;
}

impl<S: LiveStream + Send> RemoteEngine for LivePassClient<S> {
    fn trace(
        &mut self,
        scene: &SceneState,
        samples: (u32, u32),
        live: &LiveTiles,
        cancel: &AtomicBool,
    ) -> Result<Vec<(Vec3, Vec3)>, LivePassFailure> {
        Self::trace(self, scene, samples, live, cancel)
    }

    fn take_lost(&mut self) -> FrameSolveReport {
        Self::take_lost(self)
    }
}

impl<E: RemoteEngine + ?Sized> RemoteEngine for &mut E {
    fn trace(
        &mut self,
        scene: &SceneState,
        samples: (u32, u32),
        live: &LiveTiles,
        cancel: &AtomicBool,
    ) -> Result<Vec<(Vec3, Vec3)>, LivePassFailure> {
        E::trace(self, scene, samples, live, cancel)
    }

    fn take_lost(&mut self) -> FrameSolveReport {
        E::take_lost(self)
    }
}

/// The remote engines of one adaptive render, and what went with opening them.
pub(super) struct RemoteLane<'e> {
    /// The remote workers, in assignment order (after this computer, if it takes part).
    pub(super) engines: Vec<Box<dyn RemoteEngine + 'e>>,
    /// The scene as the wire carries it; `None` exactly when there are no engines.
    pub(super) scene: Option<SceneState>,
    /// Said once, before the first pass: why there is no remote lane although one was asked for.
    pub(super) note: Option<String>,
    /// Whether this computer sits out (`RemoteOnly`): a remote failure then ends the render.
    pub(super) remote_only: bool,
}

impl RemoteLane<'_> {
    /// No remote lane: every tile is traced on this computer.
    #[must_use]
    pub(super) const fn local_only() -> Self {
        Self {
            engines: Vec::new(),
            scene: None,
            note: None,
            remote_only: false,
        }
    }

    /// Whether this computer traces tiles: always, except for `RemoteOnly` with an engine to
    /// take them.
    #[must_use]
    pub(super) const fn local_participates(&self) -> bool {
        !self.remote_only || self.engines.is_empty()
    }
}

/// Opens the remote lane `job` asks for, or explains why it has none. The coordinator is probed
/// and connected once per sweep: `carry` keeps the verdict and the connection.
///
/// With `path_cache` every pass the worker is given asks it to shade the stone from a path cache
/// of its own (it builds and keeps the cache of its tiles; none travels).
///
/// # Errors
///
/// `Failed` only for `RemoteOnly`, which has no local fallback.
pub(super) fn open<'c>(
    job: &RenderJob<'_>,
    path_cache: bool,
    carry: &'c mut AccumulationCarry,
) -> Result<RemoteLane<'c>, AccumulationOutcome> {
    open_with(job, carry, |capability| {
        Box::new(move || {
            LivePassClient::connect(&capability).map(|client| {
                Box::new(client.with_path_cache(path_cache)) as Box<dyn RemoteEngine>
            })
        })
    })
}

/// [`open`] with its way to connect handed in, so that a test counts the connections.
///
/// # Errors
///
/// As [`open`].
pub(super) fn open_with<'c>(
    job: &RenderJob<'_>,
    carry: &'c mut AccumulationCarry,
    connect: impl FnOnce(RemoteCapability) -> Connect,
) -> Result<RemoteLane<'c>, AccumulationOutcome> {
    if !job.compute_target.uses_remote(job.worker.is_some()) {
        return Ok(RemoteLane::local_only());
    }
    let remote_only = matches!(job.compute_target, ComputeTarget::RemoteOnly);
    if job.worker.is_none() {
        // Only `RemoteOnly` gets here: `Both` without a worker uses no remote lane at all.
        return Err(AccumulationOutcome::Failed(NO_WORKER.to_owned()));
    }
    let without_remote = |why: String| {
        if remote_only {
            Err(AccumulationOutcome::Failed(format!(
                "{why} Remote Only cannot render this scene; choose Local Only or Local + Remote."
            )))
        } else {
            Ok(RemoteLane {
                note: Some(format!("{why} Rendering on this computer only.")),
                ..RemoteLane::local_only()
            })
        }
    };
    if job.scene.env_map.is_some() {
        return without_remote(
            "The coordinator does not trace an adaptive render of a scene with an HDR map."
                .to_owned(),
        );
    }
    // The ordinary export's verdict, probed once per sweep.
    let mut pending_note = None;
    let capability = resolve_remote_capability(
        carry,
        job.compute_target,
        job.worker,
        job.scene,
        job.width,
        job.height,
        &mut pending_note,
    )
    .map_err(AccumulationOutcome::Failed)?;
    let Some(capability) = capability else {
        return Ok(RemoteLane {
            note: pending_note,
            ..RemoteLane::local_only()
        });
    };
    if let Err(why) = SweepLane::prepare(&mut carry.adaptive_lane, || connect(capability)) {
        // The rest of the sweep stays here: later frames neither probe nor connect.
        carry.adaptive_lane = None;
        carry.remote_capability = None;
        return without_remote(format!("The coordinator could not be reached ({why})."));
    }
    Ok(RemoteLane {
        engines: carry
            .adaptive_lane
            .iter_mut()
            .map(|lane| Box::new(lane) as Box<dyn RemoteEngine + 'c>)
            .collect(),
        scene: Some(scene_state_from_snapshot(
            job.scene,
            job.width,
            job.height,
            job.cam_yaw,
            job.cam_pitch,
        )),
        note: None,
        remote_only,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lane_without_engines_keeps_this_computer_in_whatever_the_target() {
        let mut lane = RemoteLane::local_only();
        assert!(lane.local_participates());
        lane.remote_only = true;
        assert!(
            lane.local_participates(),
            "nothing else could trace the tiles"
        );
    }
}
