//! Deterministic worker tracing. Preparation is reused across a request's tap batches.
use super::{Frame, rows::Rows};
use crate::assets::TrayRef;
use glam::Vec3;
use pleochroma::{
    geometry::tool::PreparedTools,
    optics::raytracer::{
        Camera, FacetFinish, add_finite_sample, build_plane_soa,
        environment::{
            TrayMirror,
            tray_shadow::{TrayShadowKey, TrayShadowMap},
        },
        surface::merged_facet_finishes,
    },
    renderer::{
        frame_scene::FrameScene,
        gpu_backend::{
            GpuAccumulate,
            whitted::{WhittedGpuBackend, WhittedGpuPrepared},
        },
        whitted::{WhittedPrep, whitted_tap_xyz},
    },
    simd::PlanesSoA32,
};
use pleochroma_net::SceneState;
use std::{
    cell::RefCell,
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

struct Prepared {
    /// The request's Stone Shadow map (a clone shares its texels), retained across tap batches
    /// and GPU declines; CPU preparation owns the same map values.
    shadow: Option<TrayShadowMap>,
    /// The request's Tray Reflection mirror (plain data), retained with the shadow.
    mirror: Option<TrayMirror>,
    camera: Camera,
    finishes: Vec<FacetFinish>,
    planes: PlanesSoA32,
    /// The scene's tools with their pieces built once, shared by every tap of the request.
    tools: PreparedTools,
    prep: WhittedPrep<'static>,
    /// Frozen uploads belong to this immutable scene, never an address-based key.
    gpu: Mutex<Option<WhittedGpuPrepared>>,
}
/// What a preparation was made for: the scene and the Stone Shadow map it was lit with. The map
/// is part of the key because the same scene prepares differently under the `Preview` and the
/// `Final` map (the request's intent picks the quality).
type PreparedKey = (SceneState, Option<TrayShadowKey>);

thread_local! {
    // A request has one tracer thread; no unbounded process-wide scene/HDR cache.
    static PREPARED: RefCell<Option<(PreparedKey, Arc<Prepared>)>> = const { RefCell::new(None) };
}
static GPU: LazyLock<WhittedGpuBackend> = LazyLock::new(WhittedGpuBackend::acquire);

/// Acquires the Ray-Traced GPU backend now (its kernel compiles inside the acquisition), so the
/// first Ray-Traced request does not wait for it. `true` when a device is usable. Called by the
/// shader warm-up (`crate::serve::warmup`) on its own thread; a request that arrives meanwhile
/// waits for the same one-time acquisition.
pub fn warm_up() -> bool {
    GPU.adapter_label().is_some()
}

/// The Ray-Traced adapter the Worker test process acquired.
#[cfg(all(test, feature = "gpu"))]
pub fn test_adapter_label() -> Option<String> {
    GPU.adapter_label()
}

fn frame<'a>(
    scene: &'a SceneState,
    camera: &'a Camera,
    finishes: &'a [FacetFinish],
    environment: pleochroma::optics::raytracer::EnvironmentSource<'a>,
) -> FrameScene<'a> {
    FrameScene {
        camera,
        width: scene.width,
        height: scene.height,
        planes: &scene.planes,
        facet_finishes: finishes,
        material: &scene.material,
        max_bounces: scene.max_bounces,
        environment,
    }
}
/// The preparation of `scene` lit with the request's resolved `tray`, reused while the scene and
/// the shadow map are the ones it was made for (the mirror is a function of the scene).
///
/// An error is the engine's own reason for declining the scene, in plain words.
fn prepared(scene: &SceneState, tray: TrayRef<'_>) -> Result<Arc<Prepared>, String> {
    let shadow_key = tray.shadow.map(TrayShadowMap::key);
    PREPARED.with(|slot| {
        if let Some(((key, key_shadow), prep)) = slot.borrow().as_ref()
            && key == scene
            && *key_shadow == shadow_key
        {
            return Ok(Arc::clone(prep));
        }
        let camera = super::scene_camera(scene)
            .map_err(|error| format!("the scene's camera is not valid: {error}"))?;
        // A ground surface word is a frosted facet for this engine too, as for the path tracer
        // (`render_core::live`).
        let finishes = merged_facet_finishes(
            &super::resolve_facet_finishes(scene),
            &scene.effects.surfaces(),
        )
        .into_owned();
        let hdr = crate::assets::resolved_hdr_map(scene);
        let environment = crate::assets::environment_for(scene, hdr.as_deref(), tray, &camera);
        let prep = WhittedPrep::new(
            &frame(scene, &camera, &finishes, environment),
            &scene.fluorescence,
            scene.engine.ray,
        )
        .map_err(|decline| format!("the Ray-Traced engine declined this scene: {decline}"))?
        .into_owned_with_hdr(hdr.clone());
        let value = Arc::new(Prepared {
            shadow: tray.shadow.cloned(),
            mirror: tray.mirror,
            camera,
            finishes,
            planes: build_plane_soa(&scene.planes),
            tools: PreparedTools::new(&scene.tools),
            prep,
            gpu: Mutex::new(None),
        });
        *slot.borrow_mut() = Some(((scene.clone(), shadow_key), Arc::clone(&value)));
        Ok(value)
    })
}

/// Traces taps `first..first + samples` of `scene` into `out`: on the GPU when `prefer_gpu`
/// is set and the backend takes it, else on the CPU. Cancellation never exposes partial sums.
///
/// `tray` is the request's resolved Stone Shadow and Tray Reflection (`shadow` is `Some` exactly
/// when `scene.stone_shadow` is set, `mirror` exactly when `scene.tray_reflection > 0.0`). The
/// preparation is reused only while the map is the same.
///
/// `(first, samples)` is the tap range. The module is `pub(crate)` in `render_core`, which is
/// all the reach the callers in `jobs`, `render_cmd`, `serve` and `stream_emit` need.
///
/// The outcome tells the three ends apart: [`TraceOutcome::Done`] (`out` holds the taps),
/// [`TraceOutcome::Cancelled`] (`cancel` fired; `out` is left all zero, like every CPU pass of
/// `render_core`) and
/// [`TraceOutcome::Refused`] (the request cannot be traced at all: a frame size that does not
/// fit `out`, a tap count or range the scene does not have, or a scene the engine declines;
/// `out` is untouched and the reason is in plain words).
pub fn trace(
    scene: &SceneState,
    tray: TrayRef<'_>,
    range: (u32, u32),
    threads: usize,
    prefer_gpu: bool,
    cancel: &AtomicBool,
    out: &mut [Vec3],
) -> TraceOutcome {
    trace_frame(
        scene,
        tray,
        range,
        threads,
        prefer_gpu,
        cancel,
        Frame::Fresh(out),
    )
}

/// A synchronous prefix is restored on cancellation. Fresh callers get zeroes.
pub fn trace_frame(
    scene: &SceneState,
    tray: TrayRef<'_>,
    range: (u32, u32),
    threads: usize,
    prefer_gpu: bool,
    cancel: &AtomicBool,
    target: Frame<'_>,
) -> TraceOutcome {
    trace_frame_counted(
        scene,
        tray,
        range,
        (threads, prefer_gpu),
        cancel,
        target,
        None,
    )
}

/// [`trace_frame`] counting the rows its CPU pass finishes on `rows`, the request's heartbeat
/// counter (see `row_progress`).
pub fn trace_frame_counted(
    scene: &SceneState,
    tray: TrayRef<'_>,
    range: (u32, u32),
    (threads, prefer_gpu): (usize, bool),
    cancel: &AtomicBool,
    mut target: Frame<'_>,
    rows: super::row_progress::RowCount<'_>,
) -> TraceOutcome {
    let outcome = trace_unzeroed(
        scene,
        tray,
        range,
        (threads, prefer_gpu),
        cancel,
        (&mut target, rows),
    );
    if outcome == TraceOutcome::Cancelled {
        target.cancel();
    }
    outcome
}

/// [`trace`] before a cancelled pass zeroes `out`.
fn trace_unzeroed(
    scene: &SceneState,
    tray: TrayRef<'_>,
    (first, samples): (u32, u32),
    (threads, prefer_gpu): (usize, bool),
    cancel: &AtomicBool,
    (target, rows): (&mut Frame<'_>, super::row_progress::RowCount<'_>),
) -> TraceOutcome {
    if cancel.load(Ordering::Acquire) {
        return TraceOutcome::Cancelled;
    }
    if let Some(reason) = refusal(scene, (first, samples), target.buffer().len()) {
        return TraceOutcome::Refused(reason);
    }
    let end = first + samples;
    if samples == 0 {
        return TraceOutcome::Done;
    }
    let prep = match prepared(scene, tray) {
        Ok(prep) => prep,
        Err(reason) => return TraceOutcome::Refused(reason),
    };
    let hdr = crate::assets::resolved_hdr_map(scene);
    let frame = frame(
        scene,
        &prep.camera,
        &prep.finishes,
        crate::assets::environment_for(
            scene,
            hdr.as_deref(),
            TrayRef {
                shadow: prep.shadow.as_ref(),
                mirror: prep.mirror,
            },
            &prep.camera,
        ),
    );
    if prefer_gpu {
        match trace_prepared_gpu(&prep, &frame, scene, (first, samples), target, cancel) {
            GpuAccumulate::Done => {
                super::dispatch::note_gpu_readback("ray", scene, (first, samples));
                return TraceOutcome::Done;
            }
            GpuAccumulate::Cancelled => return TraceOutcome::Cancelled,
            GpuAccumulate::Declined(reason) => {
                tracing::debug!(reason, "GPU declined, the CPU renders this request");
            }
            GpuAccumulate::Refused(error) => {
                tracing::warn!(%error, "GPU refused the request, the CPU renders it");
            }
        }
    }
    let wanted = super::wanted_threads(threads);
    let Some(hold) = super::hold_cpu_threads_for_chunk(wanted, cancel, rows) else {
        return TraceOutcome::Cancelled;
    };
    let done = Rows::run(target, scene.width as usize, rows, |rows| {
        rows.scoped(hold.granted(), cancel, |y, row| {
            trace_row(&frame, &prep, y, (first, end), cancel, row);
        })
    });
    if done {
        TraceOutcome::Done
    } else {
        TraceOutcome::Cancelled
    }
}

/// How one [`trace`] call ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TraceOutcome {
    /// Every requested tap was traced into the buffer.
    Done,
    /// `cancel` fired first; the buffer is left all zero.
    Cancelled,
    /// The request cannot be traced, whatever `cancel` does; the reason in plain words.
    Refused(String),
}

impl TraceOutcome {
    /// Whether the taps were traced.
    #[must_use]
    pub const fn is_done(&self) -> bool {
        matches!(self, Self::Done)
    }
}

/// Why the request cannot be traced at all, or `None` when it can be tried: the frame size
/// against the buffer length (`buffer_len`), the AA tap count of the scene, and the tap range.
fn refusal(scene: &SceneState, (first, samples): (u32, u32), buffer_len: usize) -> Option<String> {
    let pixels = u64::from(scene.width) * u64::from(scene.height);
    if pixels == 0 {
        return Some("the picture has no pixels".to_owned());
    }
    if pixels != buffer_len as u64 {
        return Some(format!(
            "the buffer holds {buffer_len} pixels but the picture has {pixels}"
        ));
    }
    let taps = scene.engine.ray.aa_taps;
    if !pleochroma::renderer::engine::AA_TAP_CHOICES.contains(&taps) {
        return Some(format!("{taps} is not an AA tap count the engine offers"));
    }
    match first.checked_add(samples) {
        Some(end) if end <= u32::from(taps) => None,
        _ => Some(format!(
            "taps {first} and {samples} more are beyond the scene's {taps} AA taps"
        )),
    }
}

/// Each worker owns a complete row of tap sums until the collector receives it.
fn trace_row(
    frame: &FrameScene<'_>,
    prep: &Prepared,
    y: usize,
    (first, end): (u32, u32),
    cancel: &AtomicBool,
    row: &mut [Vec3],
) {
    for (x, taps) in row.iter_mut().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        for tap in first..end {
            add_finite_sample(
                taps,
                whitted_tap_xyz(
                    frame,
                    &prep.tools,
                    &prep.planes,
                    &prep.prep,
                    u32::try_from(y * frame.width as usize + x).expect("validated frame fits u32"),
                    tap,
                    None,
                ),
            );
        }
    }
}

/// Decline reason: a panic poisoned the scene's GPU upload cache.
const DECLINE_UPLOAD_POISONED: &str = "The Ray-Traced upload cache of the scene is poisoned";

/// Reuses the GPU upload for every tap batch of the scene. A declined dispatch drops the
/// upload, so the next call prepares again, which may succeed after backend recovery.
fn trace_prepared_gpu(
    prepared: &Prepared,
    frame: &FrameScene<'_>,
    scene: &SceneState,
    (first, samples): (u32, u32),
    target: &mut Frame<'_>,
    cancel: &AtomicBool,
) -> GpuAccumulate {
    // A panic while preparing/executing may leave GPU resources mapped. Retire this
    // scene's GPU cache on poison instead of reusing it through into_inner().
    let Ok(mut uploaded) = prepared.gpu.lock() else {
        return GpuAccumulate::Declined(DECLINE_UPLOAD_POISONED);
    };
    let cancelled = || cancel.load(Ordering::Acquire);
    if uploaded.is_none() {
        match GPU.prepare_cancellable(frame, &scene.tools, &prepared.prep, &cancelled) {
            Ok(snapshot) => *uploaded = Some(snapshot),
            Err(outcome) => return outcome,
        }
    }
    let snapshot = uploaded
        .as_ref()
        .expect("successful GPU preparation was cached");
    let outcome = match target {
        Frame::Fresh(out) => {
            GPU.try_accumulate_prepared_cancellable(snapshot, first, samples, out, &cancelled)
        }
        Frame::Prefix { sum, filter } => {
            GPU.try_accumulate_prepared_filtered(snapshot, first, samples, sum, &cancelled, filter)
        }
    };
    #[cfg(test)]
    if matches!(outcome, GpuAccumulate::Done) {
        super::dispatch::record_target(target.buffer());
    }
    if outcome.is_declined() {
        *uploaded = None;
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma::renderer::engine::RenderEngine;

    use crate::test_support::scene as sized_scene;

    fn ray_scene() -> SceneState {
        let mut scene = sized_scene(8, 8);
        scene.engine.engine = RenderEngine::RayTraced;
        scene.engine.ray.aa_taps = 4;
        scene
    }

    #[test]
    fn preparation_reuses_equal_scenes_and_replaces_changed_contents() {
        let mut scene = ray_scene();
        let none = TrayRef::default();
        let original = prepared(&scene, none).unwrap();
        assert!(Arc::ptr_eq(&original, &prepared(&scene, none).unwrap()));
        // Reuse the SceneState allocation but change a frozen input.
        scene.exposure += 0.5;
        let changed = prepared(&scene, none).unwrap();
        assert!(!Arc::ptr_eq(&original, &changed));
        assert!(Arc::ptr_eq(&changed, &prepared(&scene, none).unwrap()));
        scene.camera_roll = std::f32::consts::FRAC_PI_2;
        let rolled = prepared(&scene, none).unwrap();
        assert!(
            !Arc::ptr_eq(&changed, &rolled),
            "roll invalidates frozen CPU/GPU preparation"
        );
    }

    #[test]
    fn a_poisoned_upload_cache_retries_the_entire_range_on_cpu_without_gpu_access() {
        let scene = ray_scene();
        let cancel = AtomicBool::new(false);
        let mut expected = vec![Vec3::ONE; (scene.width * scene.height) as usize];
        let none = TrayRef::default();
        assert!(trace(&scene, none, (0, 4), 1, false, &cancel, &mut expected).is_done());
        let cached = prepared(&scene, none).unwrap();
        let poisoned = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _upload = cached.gpu.lock().unwrap();
            panic!("simulate a GPU call unwinding while holding its scene cache");
        }));
        assert!(poisoned.is_err());
        assert!(cached.gpu.is_poisoned());
        let mut actual = vec![Vec3::ONE; expected.len()];
        // The poison check must precede touching the lazy GPU backend.
        assert!(trace(&scene, none, (0, 4), 2, true, &cancel, &mut actual).is_done());
        assert_eq!(actual, expected);
        assert!(cached.gpu.is_poisoned());
    }

    /// A request that cannot be traced is `Refused` with its reason, a cancelled one is
    /// `Cancelled`, and neither is mistaken for the other.
    #[test]
    fn a_refused_request_is_told_apart_from_a_cancelled_one() {
        let scene = ray_scene();
        let none = TrayRef::default();
        let live = AtomicBool::new(false);
        let mut out = vec![Vec3::ZERO; (scene.width * scene.height) as usize];
        // A tap range beyond the scene's four taps.
        let beyond = trace(&scene, none, (3, 4), 1, false, &live, &mut out);
        assert!(
            matches!(&beyond, TraceOutcome::Refused(reason) if reason.contains("AA taps")),
            "{beyond:?}"
        );
        // A buffer that is not the frame's length.
        let mut short = vec![Vec3::ZERO; 3];
        let mismatch = trace(&scene, none, (0, 4), 1, false, &live, &mut short);
        assert!(
            matches!(&mismatch, TraceOutcome::Refused(reason) if reason.contains("pixels")),
            "{mismatch:?}"
        );
        // A raised cancel flag is a cancellation, whatever the range.
        let raised = AtomicBool::new(true);
        assert_eq!(
            trace(&scene, none, (0, 4), 1, false, &raised, &mut out),
            TraceOutcome::Cancelled
        );
        assert!(out.iter().all(|v| *v == Vec3::ZERO), "nothing was traced");
        // A good request is done.
        assert_eq!(
            trace(&scene, none, (0, 4), 1, false, &live, &mut out),
            TraceOutcome::Done
        );
    }

    /// The Ray-Traced frame of `scene` with its zenith written to `axis`, from the lighting
    /// fixed to the stone.
    fn ray_reference(scene: &SceneState, axis: Vec3) -> Vec<Vec3> {
        use crate::test_support::with_sky_axis;
        let camera = crate::render_core::scene_camera(scene).unwrap();
        let environment = with_sky_axis(crate::assets::environment_source(scene, None), axis);
        let frame = frame(scene, &camera, &[], environment);
        let prep = WhittedPrep::new(&frame, &scene.fluorescence, scene.engine.ray).unwrap();
        pleochroma::renderer::whitted::whitted_pixels_interleaved_geom(
            &frame,
            &scene.tools,
            &build_plane_soa(&scene.planes),
            &prep,
            0,
            1,
            pleochroma::renderer::frame_scene::SampleRange::new(0, 4),
        )
    }

    /// A camera turned by 10 degrees after a warm preparation prepares again, with
    /// the new axis, and draws its own picture on the processor and on the card. Fails if the
    /// preparation or its upload survives the turn.
    #[test]
    fn a_turned_camera_prepares_again() {
        use crate::test_support::{tilted_scene, to_the_eye, trace::picture_distance};
        let none = TrayRef::default();
        let live = AtomicBool::new(false);
        #[cfg(feature = "gpu")]
        let on_card = crate::test_support::adapter::require_gpu(
            GPU.adapter_label().is_some(),
            "a_turned_camera_prepares_again",
        );
        let mut scene = tilted_scene(pleochroma::optics::raytracer::LightingPreset::Aset);
        scene.engine = ray_scene().engine;
        let mut earlier: Option<Arc<Prepared>> = None;
        for pitch in [0.9, 0.9 - 10.0_f32.to_radians()] {
            scene.pitch = pitch;
            let prep = prepared(&scene, none).unwrap();
            let axis = to_the_eye(scene.yaw, pitch);
            assert!((prep.prep.sky_axis() - axis).length() < 1e-6, "{pitch}");
            if let Some(earlier) = &earlier {
                assert!(!Arc::ptr_eq(earlier, &prep), "nothing is carried over");
                assert!((earlier.prep.sky_axis() - axis).length() > 0.1);
            }
            let want = ray_reference(&scene, axis);
            let total: f32 = want.iter().copied().map(Vec3::element_sum).sum();
            assert!(
                picture_distance(&want, &ray_reference(&scene, Vec3::Y)) > 1e-2 * total,
                "premise: the light shows the turn"
            );
            let mut drawn = vec![Vec3::ZERO; 16 * 16];
            assert!(trace(&scene, none, (0, 4), 2, false, &live, &mut drawn).is_done());
            // The reference's axis comes from the orbit's own formula, so it differs from the
            // camera's in the last bits and the pictures are compared with a tolerance.
            let off = picture_distance(&drawn, &want);
            assert!(
                off <= 1e-3 * total,
                "processor at {pitch}: {off} of {total}"
            );
            #[cfg(feature = "gpu")]
            if on_card {
                drawn.fill(Vec3::ZERO);
                assert!(trace(&scene, none, (0, 4), 2, true, &live, &mut drawn).is_done());
                // Card and processor are two compilations of one arithmetic, so only rounding
                // may separate them: the rounding rule of the frame comparison, not the golden
                // one of two kernels of the same WGSL. The sky over the table must fail it.
                let against = |frame: &[Vec3]| {
                    pleochroma::renderer::gpu::event_wavefront::compare::compare_frames(
                        &drawn, frame, 4,
                    )
                };
                let near = against(&want);
                assert!(
                    near.rounding_passed(drawn.len()),
                    "card at {pitch}: {near:?}"
                );
                let stale = against(&ray_reference(&scene, Vec3::Y));
                assert!(
                    !stale.rounding_passed(drawn.len()),
                    "card at {pitch}: {stale:?}"
                );
            }
            earlier = Some(prep);
        }
    }

    /// A scene the engine declines is refused with the engine's own reason.
    #[test]
    fn a_scene_the_engine_declines_is_refused_with_its_reason() {
        use pleochroma::optics::{
            absorption::AbsorptionBand,
            fluorescence::{EmissionBand, Fluorescence, FluorescentEmitter},
        };
        let mut scene = ray_scene();
        scene.fluorescence = Fluorescence::new(vec![FluorescentEmitter {
            excitation: vec![AbsorptionBand::new(410.0, 20.0, 1.0)],
            emission: vec![EmissionBand::new(694.0, 2.0, 1.0)],
            quantum_yield: 0.9,
        }]);
        let live = AtomicBool::new(false);
        let mut out = vec![Vec3::ZERO; (scene.width * scene.height) as usize];
        let outcome = trace(
            &scene,
            TrayRef::default(),
            (0, 4),
            1,
            false,
            &live,
            &mut out,
        );
        assert!(
            matches!(&outcome, TraceOutcome::Refused(reason) if reason.contains("declined")),
            "{outcome:?}"
        );
    }
}
