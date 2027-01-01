//! Resolving which remote worker (if any) a render's remote lane uses: the probe, the refusals
//! that keep a scene local, and the cached outcome.

use super::super::super::types::AccumulationCarry;
use crate::{
    bridge::{
        export_thread::{
            params::ComputeTarget,
            remote::{RemoteCapability, exceeds_pixel_cap, probe_remote},
            scene_snapshot::SceneSnapshot,
        },
        remote::{
            guard::RemoteRefusal, inclusions_refusal, remote_can_render, zoned_scene_refusal,
        },
    },
    settings::WorkerSettings,
};

/// Resolves which remote worker (if any) this call's remote lane uses. Reuses
/// `carry.remote_capability` once a prior call on the same carry has probed (see
/// [`AccumulationCarry::remote_probed`]); otherwise probes now. `Err` is only returned for
/// `ComputeTarget::RemoteOnly`, which has no local fallback.
pub(in crate::bridge::export_thread::worker::core) fn resolve_remote_capability(
    carry: &mut AccumulationCarry,
    compute_target: ComputeTarget,
    worker: Option<&WorkerSettings>,
    scene: &SceneSnapshot,
    width: u32,
    height: u32,
    pending_note: &mut Option<String>,
) -> Result<Option<RemoteCapability>, String> {
    resolve_probe(
        (&mut carry.remote_probed, &mut carry.remote_capability),
        compute_target,
        worker,
        (scene, width, height),
        pending_note,
    )
}

/// [`resolve_remote_capability`] over the two probe fields of a carry.
fn resolve_probe(
    (probed, cached): (&mut bool, &mut Option<RemoteCapability>),
    compute_target: ComputeTarget,
    worker: Option<&WorkerSettings>,
    (scene, width, height): (&SceneSnapshot, u32, u32),
    pending_note: &mut Option<String>,
) -> Result<Option<RemoteCapability>, String> {
    if matches!(compute_target, ComputeTarget::LocalOnly) {
        return Ok(None);
    }
    if *probed {
        return Ok(cached.clone());
    }
    // Re-probed here, not trusted from whatever the export dialog observed when it
    // opened, so a worker that went away or came up in the meantime is judged by
    // actual state at dispatch time.
    let resolved = match probe_remote(worker) {
        Ok(cap) => {
            // The one shared rule (`bridge::remote::guard`), per capability: an HDR
            // map the remote cannot render (or that cannot be sent) makes remote
            // compute UNSOUND, not merely slower -- the remote would light the stone
            // differently than the local half, and `render_accumulation` sums both
            // halves into one buffer. Falling back to local-only for the WHOLE
            // render keeps the image correct and says so plainly -- for the still
            // export and the tilt video alike. `RemoteOnly` is the exception: it was
            // chosen to keep this computer free, so tracing locally instead would
            // betray it; it fails with the reason. Cached like every other
            // outcome below, so the note is not repeated every frame.
            // The same per-capability rule for color zones. A remote
            // without the zoning capability would render only the base zone and
            // `render_accumulation` sums both halves into one buffer, so a zoned stone keeps
            // the WHOLE render local.
            // And for oriented inclusions the wire record could not carry (a custom material's
            // silk): the remote would trace the stone without them.
            let rules = remote_can_render(scene.env_map.as_ref(), cap.hdr)
                .and_then(|()| zoned_scene_refusal(scene.material.zoning.is_some(), cap.zoning))
                .and_then(|()| {
                    inclusions_refusal(scene.engine.is_ray(), &scene.material, &scene.effects)
                });
            if let Err(refusal) = rules {
                refused(refusal, compute_target, pending_note)?;
                *probed = true;
                *cached = None;
                return Ok(None);
            }
            if exceeds_pixel_cap(width, height, &cap) {
                // Never silently shrink the export. `Both` falls back to local for the
                // WHOLE export with a status message; `RemoteOnly` has no local
                // fallback, so this fails outright instead.
                let pixels = u64::from(width) * u64::from(height);
                let message = format!(
                    "This export ({pixels} px) exceeds the coordinator's maximum of \
                     {} px.",
                    cap.max_pixels
                );
                if matches!(compute_target, ComputeTarget::RemoteOnly) {
                    return Err(message);
                }
                *pending_note = Some(format!("{message} Rendering locally only."));
                None
            } else {
                Some(cap)
            }
        }
        Err(reason) => {
            // Same `RemoteOnly`-has-no-fallback reasoning as above.
            if matches!(compute_target, ComputeTarget::RemoteOnly) {
                return Err(reason.message());
            }
            *pending_note = Some(format!("{} Rendering locally only.", reason.message()));
            None
        }
    };
    *probed = true;
    cached.clone_from(&resolved);
    Ok(resolved)
}

/// What a scene the coordinator must not render means for this export: an error under Remote
/// Only, which has no local lane, else a note.
fn refused(
    refusal: RemoteRefusal,
    target: ComputeTarget,
    note: &mut Option<String>,
) -> Result<(), String> {
    if matches!(target, ComputeTarget::RemoteOnly) {
        return Err(format!(
            "{} Remote Only cannot render this scene; choose Local Only or Local + Remote.",
            refusal.reason()
        ));
    }
    *note = Some(refusal.export_note());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::{remote::lossy_peer::LossyPeer, render_thread::RenderContext};
    use pleochroma_net::messages::LostLight;
    use std::sync::Mutex;

    /// Remote Only has no local lane, so its error promises no local render.
    #[test]
    fn remote_only_does_not_promise_a_local_render() {
        let refusal = RemoteRefusal::HdrEnvironment;
        let mut note = None;
        assert_eq!(
            refused(refusal, ComputeTarget::RemoteOnly, &mut note),
            Err(
                "The coordinator does not support HDR maps. Remote Only cannot render this \
                 scene; choose Local Only or Local + Remote."
                    .to_owned()
            )
        );
        assert_eq!(note, None);
        assert_eq!(refused(refusal, ComputeTarget::Both, &mut note), Ok(()));
        assert_eq!(note, Some(refusal.export_note()));
    }

    /// What the run does without a coordinator. It opens no connection.
    #[test]
    fn remote_only_without_a_coordinator_is_an_error_and_both_falls_back() {
        let scene = SceneSnapshot::capture(&Mutex::new(RenderContext::default()))
            .expect("the scene captures");
        for target in [
            ComputeTarget::RemoteOnly,
            ComputeTarget::Both,
            ComputeTarget::LocalOnly,
        ] {
            let (mut probed, mut cached, mut note) = (false, None, None);
            let resolved = resolve_probe(
                (&mut probed, &mut cached),
                target,
                None,
                (&scene, 16, 16),
                &mut note,
            );
            match target {
                ComputeTarget::RemoteOnly => assert!(resolved.is_err()),
                ComputeTarget::Both => {
                    assert!(matches!(resolved, Ok(None)));
                    assert!(note.is_some());
                }
                ComputeTarget::LocalOnly => {
                    assert!(matches!(resolved, Ok(None)));
                    assert_eq!(note, None);
                    assert!(!probed);
                }
            }
        }
    }

    /// A picture above the coordinator's limit is a note with a local lane and the end without
    /// one; at the limit it is neither.
    #[test]
    fn an_export_over_the_coordinators_limit_says_so() {
        const OVER: &str =
            "This export (2097152 px) exceeds the coordinator's maximum of 1048576 px.";
        let peer = LossyPeer::start(LostLight::NONE);
        let scene = SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("scene");
        let resolve = |carry: &mut AccumulationCarry, target, width, note: &mut Option<String>| {
            resolve_remote_capability(
                carry,
                target,
                Some(peer.worker()),
                &scene,
                width,
                1024,
                note,
            )
        };

        let (mut carry, mut note) = (AccumulationCarry::default(), None);
        let local_too = resolve(&mut carry, ComputeTarget::Both, 2048, &mut note);
        assert!(matches!(local_too, Ok(None)));
        assert_eq!(
            note,
            Some(format!("{OVER} Rendering locally only.")),
            "a note with a local lane"
        );
        assert!(carry.remote_probed);
        assert!(carry.remote_capability.is_none());

        let (mut carry, mut note) = (AccumulationCarry::default(), None);
        let remote_only = resolve(&mut carry, ComputeTarget::RemoteOnly, 2048, &mut note);
        assert_eq!(remote_only.err().as_deref(), Some(OVER));

        let (mut carry, mut note) = (AccumulationCarry::default(), None);
        let Ok(Some(capability)) = resolve(&mut carry, ComputeTarget::Both, 1024, &mut note) else {
            panic!("the limit itself is allowed");
        };
        assert_eq!(capability.max_pixels, 1_048_576);
        assert_eq!(note, None);
    }
}
