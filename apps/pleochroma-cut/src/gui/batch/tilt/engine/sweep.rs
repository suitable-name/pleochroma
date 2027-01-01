//! The local and remote tilt-curve sweeps of one design's four axes.
//!
//! `engine.rs` keeps the resolve, save and lane bookkeeping.
//!
//! Both halves honour the design's frosting, as the render does. The local sweep takes the
//! stone's facet finishes ([`FinishedStone`]). The remote request carries the same planes in
//! `SceneState::frosted_planes`, and the worker rebuilds the finishes the way a `RENDER` of
//! that scene does, so a design's curves are the same wherever they are computed.

use super::outcome::FetchEnd;
use crate::{
    bridge::preview_render::{BATCH_TILT_LIGHTING_PRESET, PREVIEW_LIGHT_PITCH, PREVIEW_LIGHT_YAW},
    gui::batch::{
        remote_peer::{Shortfall, of_dial_error, of_error_reply},
        remote_phases::{Phases, connect, raised, watched},
    },
    gui::thread_start::refusal_sentence,
    settings::WorkerSettings,
};
use pleochroma::{
    color::metrics::{
        FIGURE_MODEL_VERSION, FinishedStone, PROFILE_AZIMUTHS_DEG, StoneOutline, SweepProgress,
        WorkerSpawnError, evaluate_all_axes_profiles_stepped_finished_threaded,
        evaluate_full_axis_profile_at_azimuth_stepped_finished_threaded, profile_is_measured,
    },
    geometry::tool::StoneGeometry,
    optics::{fluorescence::Fluorescence, materials::GemMaterial, raytracer::DEFAULT_MAX_BOUNCES},
};
use pleochroma_net::{
    SceneState,
    client::ClientError,
    messages::{
        AxisTiltCurves as WireAxisTiltCurves, TiltCurvesRequest, TiltCurvesResponse,
        ri_range::{COORDINATOR_TRACE_TIMEOUT, COORDINATOR_WORKER_WAIT},
    },
};
use pleochroma_vault::model::tilt_curves::{
    AxisTiltCurves as StorageAxisTiltCurves, TILT_CURVE_AXIS_COUNT, TILT_CURVE_POINTS_PER_AXIS,
    TiltPerformanceCurves,
};
use std::{
    io::{Read, Write},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

/// `max_bounces` of the [`SceneState`] a remote tilt-curve request carries.
///
/// The worker's `TILT_CURVES` handler ignores it (only the planes, tools, material and facet
/// finishes feed the sweep) but still validates it, so it must stay within the worker's
/// `validate::MAX_BOUNCES` (128).
const REMOTE_SCENE_MAX_BOUNCES: u32 = DEFAULT_MAX_BOUNCES;

/// How long one tilt-curve request may take from the start of its connection to its reply: longer
/// than everything a coordinator in between can take before it answers (its wait for an idle worker
/// plus its own measuring timeout), so a lost joined worker is answered, not cut off.
const TILT_REPLY_DEADLINE: Duration = COORDINATOR_TRACE_TIMEOUT
    .saturating_add(COORDINATOR_WORKER_WAIT)
    .saturating_add(Duration::from_secs(30));

/// A single fixed request id for every tilt-curve remote dispatch -- safe for the same
/// reason `bridge::preview_render::PREVIEW_REQUEST_ID` gives: each dispatch opens its
/// OWN fresh one-shot connection (see [`fetch_tilt_curves_remote`]), so nothing is ever
/// pipelined behind an unrelated request on the same socket.
const TILT_REQUEST_ID: u32 = 1;

/// Converts one wire [`WireAxisTiltCurves`] (`Vec<f32>` fields, forced by `serde`'s
/// array-length-32 ceiling -- see that type's own doc comment) into the storage
/// [`StorageAxisTiltCurves`] (`[f32; 181]` fields) a fixed-length remote reply's axis
/// must decode into.
///
/// # Errors
///
/// Returns an error string if any curve's length isn't exactly
/// `pleochroma_vault::model::tilt_curves::TILT_CURVE_POINTS_PER_AXIS` -- would mean a
/// worker on a different build with a different `TILT_CURVE_POINTS_PER_AXIS` replied
/// (the wire type's own length isn't enforced by the type system, only by every
/// production call site sending exactly that many points; see that constant's own doc
/// comment), not an ordinary failure this batch should silently swallow the same way as
/// a connection error.
fn wire_axis_to_storage(axis: WireAxisTiltCurves) -> Result<StorageAxisTiltCurves, String> {
    let to_array = |v: Vec<f32>, name: &str| -> Result<[f32; TILT_CURVE_POINTS_PER_AXIS], String> {
        v.try_into().map_err(|v: Vec<f32>| {
            format!(
                "{name} has {} points, expected {TILT_CURVE_POINTS_PER_AXIS}",
                v.len()
            )
        })
    };
    Ok(StorageAxisTiltCurves {
        brilliance_pct: to_array(axis.brilliance_pct, "brilliance_pct")?,
        extinction_pct: to_array(axis.extinction_pct, "extinction_pct")?,
        windowing_pct: to_array(axis.windowing_pct, "windowing_pct")?,
    })
}

/// Dispatches one design's full tilt-curve sweep to `worker` as a single `TILT_CURVES` request.
///
/// It blocks until the request finishes or fails. `cancel` and one absolute deadline are watched
/// for the whole request, connect, handshake, send and reply (`gui::batch::remote_phases`): a
/// Cancel or the deadline shuts the request's socket down in whichever phase it is in, and the
/// worker sees the hang-up (a `TILT_CURVES` request has no cancel on the wire). A TCP connect that
/// has not produced a socket yet ends within the connect timeout. Returns the [`FetchEnd`] that
/// names why there are no curves: a Cancel, a stone without facets, or a [`Shortfall`] with its
/// reason.
///
/// `frosted` lists the planes (ascending indices into `stone.planes`) the design frosts; the
/// scene carries them, so the worker sweeps the frosted stone.
pub(super) fn fetch_tilt_curves_remote(
    worker: &WorkerSettings,
    stone: StoneGeometry<'_>,
    frosted: &[u32],
    material: &GemMaterial,
    cancel: &AtomicBool,
) -> Result<TiltPerformanceCurves, FetchEnd> {
    if cancel.load(Ordering::Relaxed) {
        return Err(FetchEnd::Cancelled);
    }
    // A stone with no planes has no curves to fetch: the worker would answer with the neutral
    // placeholders, which are not measurements.
    if !profile_is_measured(stone) {
        return Err(FetchEnd::NotMeasurable);
    }
    let request = tilt_curves_request(stone, frosted, material);
    // One deadline for the whole request, started before the connection is tried.
    let deadline = Instant::now() + TILT_REPLY_DEADLINE;
    watched(&raised(cancel), deadline, |phases| {
        fetch_in_phases(worker, &request, phases)
    })
    .unwrap_or_else(|error| {
        let why = refusal_sentence("The request could not be watched", &error);
        tracing::warn!("{why}");
        Err(FetchEnd::Short(Shortfall::Unreachable(why)))
    })
}

/// `short`, a step's own failure, as the fetch ends with it (see [`Phases::ended_by`]).
fn ended(phases: &Phases<'_>, short: Shortfall) -> FetchEnd {
    phases
        .ended_by(short)
        .map_or(FetchEnd::Cancelled, FetchEnd::Short)
}

/// [`fetch_tilt_curves_remote`]'s request, run under its watcher: a step that fails after the stop
/// is a cancel when the batch cancelled, and the step's own failure otherwise.
fn fetch_in_phases(
    worker: &WorkerSettings,
    request: &TiltCurvesRequest,
    phases: &Phases<'_>,
) -> Result<TiltPerformanceCurves, FetchEnd> {
    let (mut stream, welcome) =
        connect(worker, phases).map_err(|error| ended(phases, of_dial_error(&error)))?;
    if !welcome.tilt_curves {
        return Err(FetchEnd::Short(Shortfall::no_capacity()));
    }
    // The per-read timeout is the backstop of a watcher that cannot run; the deadline is the rule.
    stream
        .sock
        .set_read_timeout(Some(TILT_REPLY_DEADLINE))
        .map_err(|error| {
            ended(
                phases,
                Shortfall::Lost(format!("could not set the reply deadline: {error}")),
            )
        })?;
    let curves = exchange_tilt_curves(&mut stream, request, welcome.zoning);
    if phases.cancelled() {
        return Err(FetchEnd::Cancelled);
    }
    curves.map_err(|short| ended(phases, short))
}

/// The `TILT_CURVES` request for `stone` in `material`: the planes, tools and frosting of the stone
/// and the material as it is (its zones travel ahead of the request, see
/// `exchange_tilt_curves`); every other field of the scene is a placeholder the worker ignores
/// and still validates.
pub(super) fn tilt_curves_request(
    stone: StoneGeometry<'_>,
    frosted: &[u32],
    material: &GemMaterial,
) -> TiltCurvesRequest {
    let scene = SceneState {
        engine: pleochroma::renderer::engine::EngineSpec::default(),
        // Ignored by the `TILT_CURVES` handler; `1` is a legal placeholder, not a render target.
        width: 1,
        height: 1,
        yaw: 0.0,
        camera_roll: 0.0,
        // The curves are metrics from their own cameras; no framing reaches them.
        camera_pan: [0.0, 0.0],
        // The curves are a property of the stone as designed: never the Stone Pose.
        stone_pose: [0.0, 0.0, 0.0],
        stone_shadow: false,
        tray_reflection: 0.0,
        // The sweep takes no lighting: it rates under the tilt standard.
        hdr_orientation: pleochroma::renderer::env_map::HdrOrientation::default(),
        estimator: pleochroma::optics::raytracer::default_estimator(),
        pitch: 0.0,
        distance: 1.0,
        light_yaw: PREVIEW_LIGHT_YAW,
        light_pitch: PREVIEW_LIGHT_PITCH,
        exposure: 1.0,
        max_bounces: REMOTE_SCENE_MAX_BOUNCES,
        lighting_preset: BATCH_TILT_LIGHTING_PRESET,
        material: material.clone(),
        planes: stone.planes.to_vec(),
        // The girdle toggle is a live-view setting no catalogue design stores; the design's
        // own frosting is `frosted_planes`.
        girdle_frosted: false,
        backdrop: 0.0,
        environment: pleochroma_net::scene::SceneEnvironment::Studio,
        surface_glare: 1.0,
        tools: stone.tools.to_vec(),
        fluorescence: Fluorescence::default(),
        head_shadow_deg: 16.0,
        frosted_planes: frosted.to_vec(),
        effects: pleochroma_net::scene::effects::SceneEffects::default(),
    };
    TiltCurvesRequest {
        request_id: TILT_REQUEST_ID,
        scene,
        model_version: FIGURE_MODEL_VERSION,
    }
}

/// Sends `request` over `stream` and reads its curves.
///
/// A zoned material's zones go ahead of the request (`peer_zoning` is the worker's `WELCOME`
/// capability); a worker that cannot take them refuses it unsent, so the caller measures the stone
/// locally instead of getting the base color's curves. The shortfall names why there are no
/// curves.
pub(super) fn exchange_tilt_curves<S: Read + Write>(
    stream: &mut S,
    request: &TiltCurvesRequest,
    peer_zoning: bool,
) -> Result<TiltPerformanceCurves, Shortfall> {
    pleochroma_net::client::send_tilt_curves_request_for_peer(stream, request, peer_zoning)
        .map_err(|error| {
            if matches!(error, ClientError::PeerLacksZoning) {
                Shortfall::Refused(
                    "the coordinator cannot take a material with color zones".to_owned(),
                )
            } else {
                Shortfall::Lost(format!("could not send the request: {error}"))
            }
        })?;
    curves_from_response(
        pleochroma_net::client::recv_tilt_curves_response(stream),
        request,
    )
}

/// The curves a worker's `response` to `request` carries. The shortfall names why there are no
/// curves: a refusal, a cancel, a transport error, a reply to another request or curves that
/// cannot be curves.
fn curves_from_response(
    response: Result<TiltCurvesResponse, ClientError>,
    request: &TiltCurvesRequest,
) -> Result<TiltPerformanceCurves, Shortfall> {
    let result = match response {
        Ok(TiltCurvesResponse::Curves(result)) => result,
        Ok(TiltCurvesResponse::Cancelled { .. }) => {
            return Err(Shortfall::Lost(
                "the coordinator cancelled the request".to_owned(),
            ));
        }
        Ok(TiltCurvesResponse::Error(error)) => {
            return Err(of_error_reply(
                &error,
                request.scene.material.zoning.is_some(),
            ));
        }
        Err(error) => return Err(Shortfall::Lost(format!("no usable reply: {error}"))),
    };
    // A reply to another request is never stored for this design.
    if result.request_id != request.request_id {
        return Err(Shortfall::Lost(format!(
            "the coordinator answered request {}, not {}",
            result.request_id, request.request_id
        )));
    }
    let unusable = |reason: String| {
        Shortfall::Lost(format!("the coordinator's curves are not usable: {reason}"))
    };
    // Curves that cannot be curves are never stored.
    result.validate().map_err(unusable)?;
    let [a, b, c, d] = result.axes;
    let convert = |axis| wire_axis_to_storage(axis).map_err(unusable);
    Ok(TiltPerformanceCurves {
        axes: [convert(a)?, convert(b)?, convert(c)?, convert(d)?],
    })
}

/// [`compute_tilt_curves_locally_with`] with every core (the lane count of a test is not the
/// batch's).
#[cfg(test)]
pub(super) fn compute_tilt_curves_locally(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    cancel: &AtomicBool,
) -> Option<TiltPerformanceCurves> {
    compute_tilt_curves_locally_with(stone, material, cancel, None)
}

/// Computes all four axis sweeps for one design locally.
///
/// `cancel` is checked at the pose checkpoints of the full-axis evaluator.
/// Returns `None` as soon as `cancel` is seen, abandoning the design without saving anything:
/// tilt curves are all-or-nothing.
///
/// `stone` carries the design's facet finishes: a frosted facet scatters light, so a frosted
/// design's curves differ from its polished ones.
///
/// Reports no per-axis progress: with several local lanes mid-design at once, a per-axis
/// readout means nothing to the UI.
///
/// Returns `None` for a stone with no planes: its curves would be the neutral placeholders, not
/// measurements, and are never saved.
///
/// `inner_threads` is the threads one design's sweep may use: the batch sizes it from the lanes it
/// actually runs (`batch_queue::inner_threads_for`), so a lone design uses every core.
pub(super) fn compute_tilt_curves_locally_with(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    cancel: &AtomicBool,
    inner_threads: Option<usize>,
) -> Option<TiltPerformanceCurves> {
    if cancel.load(Ordering::Acquire) {
        return None;
    }
    compute_tilt_curves_locally_gated(stone, material, inner_threads, &mut || {
        !cancel.load(Ordering::Acquire)
    })
    .filter(|_| !cancel.load(Ordering::Acquire))
}

fn compute_tilt_curves_locally_gated(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    inner_threads: Option<usize>,
    step: &mut dyn FnMut() -> bool,
) -> Option<TiltPerformanceCurves> {
    if !profile_is_measured(stone.geometry()) {
        return None;
    }
    let mut axes = Vec::with_capacity(PROFILE_AZIMUTHS_DEG.len());
    // One stone, one entry per azimuth: its outline is measured once.
    let own = stone
        .outline()
        .is_none()
        .then(|| StoneOutline::measure(stone.geometry().planes));
    let stone = own
        .as_ref()
        .map_or(stone, |outline| stone.with_outline(outline));
    for &azimuth_deg in &PROFILE_AZIMUTHS_DEG {
        let threaded = evaluate_full_axis_profile_at_azimuth_stepped_finished_threaded(
            stone,
            material,
            azimuth_deg,
            inner_threads,
            step,
        );
        let curves = threaded.unwrap_or_else(|error| {
            // The ordinary sweep works on the calling thread when helpers are refused.
            // A gated refusal happens before any pose has been approved.
            tracing::warn!(%error, "A tilt worker could not start, so the calling thread will sweep");
            evaluate_full_axis_profile_at_azimuth_stepped_finished_threaded(
                stone,
                material,
                azimuth_deg,
                Some(1),
                step,
            )
            .expect("one thread never attempts to spawn a helper")
        });
        let (brilliance_pct, extinction_pct, windowing_pct) = curves?;
        axes.push(StorageAxisTiltCurves {
            brilliance_pct,
            extinction_pct,
            windowing_pct,
        });
    }
    <[StorageAxisTiltCurves; TILT_CURVE_AXIS_COUNT]>::try_from(axes)
        .ok()
        .map(|axes| TiltPerformanceCurves { axes })
}

/// [`compute_tilt_curves_locally`] with `on_step` called before every raytrace evaluation.
///
/// It serves the single-design progress bar. It uses the shared stepped sweep
/// (`pleochroma::color::metrics::evaluate_all_axes_profiles_stepped_finished_threaded`),
/// whose curves are bit-identical to the plain per-axis calls, and it honours `cancel`
/// between evaluations instead of between axes. It returns `None` when any axis was not
/// measured (a stone with no planes).
pub(super) fn compute_tilt_curves_locally_stepped(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    cancel: &AtomicBool,
    on_step: &mut dyn FnMut(SweepProgress),
) -> Result<Option<TiltPerformanceCurves>, WorkerSpawnError> {
    let Some(profiles) = evaluate_all_axes_profiles_stepped_finished_threaded(
        stone,
        material,
        None,
        &mut |progress| {
            on_step(progress);
            !cancel.load(Ordering::Relaxed)
        },
    )?
    else {
        return Ok(None);
    };
    if profiles.iter().any(|profile| !profile.measured) {
        return Ok(None);
    }
    let axes: Vec<StorageAxisTiltCurves> = profiles
        .into_iter()
        .map(|profile| StorageAxisTiltCurves {
            brilliance_pct: profile.brilliance,
            extinction_pct: profile.extinction,
            windowing_pct: profile.windowing,
        })
        .collect();
    let Ok(axes) = <[StorageAxisTiltCurves; TILT_CURVE_AXIS_COUNT]>::try_from(axes) else {
        return Ok(None);
    };
    Ok(Some(TiltPerformanceCurves { axes }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stone with no planes has only placeholder curves: no sweep returns them, so none is
    /// ever saved.
    #[test]
    fn a_stone_with_no_planes_has_no_tilt_curves() {
        let stone = FinishedStone::polished(StoneGeometry::planes_only(&[]));
        let material = GemMaterial::diamond();
        let cancel = AtomicBool::new(false);
        assert!(compute_tilt_curves_locally(stone, &material, &cancel).is_none());
        assert!(
            compute_tilt_curves_locally_stepped(stone, &material, &cancel, &mut |_| {})
                .expect("the pose workers start")
                .is_none()
        );
    }

    #[test]
    fn a_failed_step_is_named_by_what_ended_the_request() {
        let now = Instant::now();
        let later = now + Duration::from_secs(3600);
        let end = |cancelled: bool, deadline: Instant| {
            watched(&|| cancelled, deadline, |phases| {
                ended(phases, Shortfall::Unreachable("io".into()))
            })
            .expect("the watcher starts")
        };
        assert_eq!(end(true, later), FetchEnd::Cancelled);
        assert_eq!(end(true, now), FetchEnd::Cancelled);
        assert_eq!(
            end(false, now),
            FetchEnd::Short(Shortfall::Lost(
                "the request ran past its deadline (io)".into()
            ))
        );
        assert_eq!(
            end(false, later),
            FetchEnd::Short(Shortfall::Unreachable("io".into()))
        );
    }

    #[test]
    fn a_fetch_that_never_starts_says_why() {
        let planes = pleochroma::geometry::cuts::StandardGemCuts::standard_round_brilliant();
        let material = GemMaterial::diamond();
        let fetch = |stone: StoneGeometry<'_>, cancelled: bool| {
            fetch_tilt_curves_remote(
                &WorkerSettings::default(),
                stone,
                &[],
                &material,
                &AtomicBool::new(cancelled),
            )
        };
        assert_eq!(
            fetch(StoneGeometry::planes_only(&planes), true),
            Err(FetchEnd::Cancelled)
        );
        assert_eq!(
            fetch(StoneGeometry::planes_only(&[]), false),
            Err(FetchEnd::NotMeasurable)
        );
        // The settings name no certificate folder, so nothing is dialed.
        let undialed = fetch(StoneGeometry::planes_only(&planes), false);
        assert!(
            matches!(
                &undialed,
                Err(FetchEnd::Short(Shortfall::Unreachable(why)))
                    if why.starts_with("could not connect: ")
            ),
            "{undialed:?}"
        );
    }

    #[test]
    fn the_library_sweep_stops_inside_its_first_axis_without_a_partial_result() {
        let planes = pleochroma::geometry::cuts::StandardGemCuts::standard_round_brilliant();
        let stone = FinishedStone::polished(StoneGeometry::planes_only(&planes));
        let material = GemMaterial::diamond();
        let mut asked = 0;
        let interrupted =
            compute_tilt_curves_locally_gated(stone, &material, Some(1), &mut || {
                asked += 1;
                asked <= 7
            });
        assert!(interrupted.is_none());
        assert_eq!(asked, 8, "never wait for the other poses of the axis");
    }

    /// The batch's per-axis sweep, the editor's stepped sweep and the curves a server's
    /// reply carries are the same 2,172 numbers, bit for bit, of one diamond brilliant. Fails
    /// when one path scores another pose, sky or figure, or the reply is read in another order.
    #[test]
    fn the_two_local_sweeps_agree_bit_for_bit() {
        let planes = pleochroma::geometry::cuts::StandardGemCuts::standard_round_brilliant();
        let stone = FinishedStone::polished(StoneGeometry::planes_only(&planes));
        let material = GemMaterial::diamond();
        let cancel = AtomicBool::new(false);
        let bits = |curves: &TiltPerformanceCurves| -> Vec<u32> {
            curves
                .axes
                .iter()
                .flat_map(|axis| [axis.brilliance_pct, axis.extinction_pct, axis.windowing_pct])
                .flatten()
                .map(f32::to_bits)
                .collect()
        };

        let per_axis =
            compute_tilt_curves_locally(stone, &material, &cancel).expect("the stone has planes");
        // Premise: a measured sweep, not placeholders that agree by being constant.
        for axis in &per_axis.axes {
            let first = axis.brilliance_pct[0].to_bits();
            assert!(
                axis.brilliance_pct.iter().any(|v| v.to_bits() != first),
                "the brilliance curve varies with the tilt"
            );
        }
        assert_eq!(bits(&per_axis).len(), 2172);
        let first = &per_axis.axes[0];
        let (brilliance, extinction, windowing) =
            pleochroma::color::metrics::evaluate_full_axis_profile_at_azimuth_finished_threaded(
                stone,
                &material,
                PROFILE_AZIMUTHS_DEG[0],
                Some(1),
            );
        assert_eq!(first.brilliance_pct.map(f32::to_bits), brilliance.map(f32::to_bits));
        assert_eq!(first.extinction_pct.map(f32::to_bits), extinction.map(f32::to_bits));
        assert_eq!(first.windowing_pct.map(f32::to_bits), windowing.map(f32::to_bits));

        let mut reports = 0_usize;
        let stepped = compute_tilt_curves_locally_stepped(stone, &material, &cancel, &mut |_| {
            reports += 1;
        })
        .expect("the pose workers start")
        .expect("the stone has planes");
        assert_eq!(bits(&stepped), bits(&per_axis));
        assert_eq!(reports, 721, "one progress report per raytrace evaluation");

        let (replied, _) = super::super::zoning_tests::remote_curves(&material);
        assert_eq!(
            bits(&replied.expect("the fake server answered")),
            bits(&per_axis)
        );
    }
}
