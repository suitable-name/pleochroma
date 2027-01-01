//! The phone's path tracer: the split event-wavefront GPU kernels, never the megakernel.
//!
//! The desktop's one-shader megakernel is a single ~500 KB compute shader that mobile Vulkan
//! driver compilers reject (`VK_ERROR_UNKNOWN`, which wgpu reports as "Unexpected error variant"),
//! so mobile path tracing runs the same split kernels the browser does
//! (`EventWavefrontRenderer`; every kernel binds at most eight storage buffers). Like the
//! browser, a pass traces with the reduced compile-friendly kernel variant of the stone's class
//! (`browser_pass_class`), and a stone that needs a feature that variant compiled out is traced
//! on the CPU instead.
//!
//! A driver can still reject one of the split kernels, and wgpu then loses the whole device.
//! The stone's class stays on the CPU for the rest of the process, and a fresh device traces the
//! other classes at once.
use glam::Vec3;
use pleochroma::optics::{materials::GemMaterial, raytracer::FrameSolveReport};
#[cfg(feature = "device-gpu")]
use pleochroma::renderer::gpu::{
    GpuContext,
    event_wavefront::{EventWavefrontRenderer, EwError},
    frame::classify_material,
};
#[cfg(feature = "device-gpu")]
use pleochroma_web_core::gpu_admission::browser_pass_class;
use pleochroma_web_core::{render::ChunkRange, scene::OwnedScene};
use std::sync::{
    Mutex, PoisonError,
    atomic::{AtomicBool, Ordering},
};

// Which backend a stone gets and the whole-range trace on it.
mod routing;

/// What a failed one-sample pass means for the session.
#[cfg(feature = "device-gpu")]
#[derive(Debug, PartialEq, Eq)]
enum PassFault {
    /// The device declined to build `kernel` (a lost device is [`Self::Lost`]).
    KernelRejected { kernel: String, detail: String },
    /// The device is lost or unusable.
    Lost(String),
    /// Only this request cannot run (eligibility, or the device declined it); the device is
    /// fine and the session stays usable.
    Refused(String),
}

/// Classifies a failed one-sample pass: a rejected kernel and a device failure end the session
/// ([`EwError::is_device_failure`]); every other error, a declined request included, refuses
/// only this range.
#[cfg(feature = "device-gpu")]
fn pass_fault(error: &EwError) -> PassFault {
    match error {
        EwError::KernelCompile { kernel, detail, .. } => PassFault::KernelRejected {
            kernel: kernel.entry_point().to_owned(),
            detail: detail.clone(),
        },
        error if error.is_device_failure() => {
            PassFault::Lost(format!("event wavefront accumulation failed: {error}"))
        }
        error => PassFault::Refused(format!("event wavefront pass refused: {error}")),
    }
}

/// The pause between two one-sample submissions. It leaves the phone compositor and other GPU
/// clients room and never reduces the requested samples.
#[cfg(feature = "device-gpu")]
const DUTY_GAP: std::time::Duration = std::time::Duration::from_millis(2);

/// The report when the stone needs a kernel feature the device variant does not compile.
#[cfg(feature = "device-gpu")]
const FEATURE_NOT_COMPILED: &str =
    "this stone needs a GPU kernel feature the device GPU does not compile";

/// The report for a stone whose class has a kernel the device's GPU driver could not build.
const KERNEL_REJECTED: &str = "the GPU driver cannot build the path tracer for this kind of stone";

/// Why a session is lost after its driver could not build a kernel. A stone of another class
/// that still holds the session reads it until a fresh device replaces the session.
#[cfg(feature = "device-gpu")]
const KERNEL_LOST: &str = "the GPU driver could not build a path tracing kernel";

/// The report of a build without device GPU support.
#[cfg(not(feature = "device-gpu"))]
const NOT_BUILT: &str = "device GPU support is not built into this app";

/// Why a pass produced sums the accumulator must never see.
const INVALID_SUMS: &str = "the GPU pass produced non-finite or negative sums";

/// The class value the event wavefront traces `material` with, or the reason the stone stays
/// on the CPU. A pure function of the material.
#[cfg(feature = "device-gpu")]
fn pass_class(material: &GemMaterial) -> Result<u32, &'static str> {
    browser_pass_class(classify_material(material)).ok_or(FEATURE_NOT_COMPILED)
}

/// The class value the event wavefront traces `material` with, or the reason the stone stays
/// on the CPU. A pure function of the material.
#[cfg(not(feature = "device-gpu"))]
const fn pass_class(_material: &GemMaterial) -> Result<u32, &'static str> {
    Err(NOT_BUILT)
}

/// The backend report of a stone traced on the device GPU through adapter `label`.
fn gpu_report(label: &str) -> String {
    format!("Device GPU · {label} (event wavefront)")
}

/// `true` when every value of `sums` is finite and non-negative, the browser's rule for a pass
/// the accumulator may merge.
fn sums_are_valid(sums: &[Vec3]) -> bool {
    sums.iter().all(|s| s.is_finite() && s.min_element() >= 0.0)
}

/// How one traced range ended.
pub(in crate::render) enum EwPass {
    /// Every sample of the range is in the sum buffer; the report says which pixels lost light
    /// to a failed crystal boundary solve.
    #[cfg_attr(
        not(feature = "device-gpu"),
        expect(dead_code, reason = "only the device GPU build traces a range")
    )]
    Done(FrameSolveReport),
    /// The render was stopped; the sum buffer is to be discarded.
    Cancelled,
    /// The device is lost (or gave a bad pass); the session stays unusable until replaced.
    Lost(String),
    /// Only this range cannot run on the GPU; the device is fine.
    #[cfg_attr(
        not(feature = "device-gpu"),
        expect(dead_code, reason = "only the device GPU build traces a range")
    )]
    Refused(String),
    /// The driver could not build a kernel of the pass class, which lost the device. Only that
    /// class moves to the CPU.
    #[cfg_attr(
        not(feature = "device-gpu"),
        expect(dead_code, reason = "only the device GPU build traces a range")
    )]
    KernelRejected,
}

/// One acquired device GPU with its event-wavefront renderer. Only the process-wide probe
/// shares it between epochs and exports; the renderer needs `&mut self`, so it sits behind a
/// mutex, and a device loss marks the whole session lost until the probe replaces it.
pub(in crate::render) struct EwGpuSession {
    /// `None` for a session that never acquired a device or never had one in this build.
    #[cfg(feature = "device-gpu")]
    renderer: Option<Mutex<EventWavefrontRenderer>>,
    /// The adapter's name.
    label: String,
    /// Why the session is unusable, `None` while it is healthy. The first reason is kept.
    lost: Mutex<Option<String>>,
    /// Set when the session was lost because the driver could not build a kernel. That class
    /// stays on the CPU from then on, so a fresh device may replace this one at once.
    kernel_rejected: AtomicBool,
}

impl EwGpuSession {
    /// A session without a device, lost from the start for `reason`.
    pub(in crate::render) fn disabled(reason: &str) -> Self {
        Self {
            #[cfg(feature = "device-gpu")]
            renderer: None,
            label: String::new(),
            lost: Mutex::new(Some(reason.to_owned())),
            kernel_rejected: AtomicBool::new(false),
        }
    }

    /// Acquires the device GPU and builds its renderer, with the reason when that failed (the
    /// session is then [`Self::disabled`]). Slow; the probe calls it once per process.
    #[cfg(feature = "device-gpu")]
    pub(in crate::render) fn acquire_with_diagnostics() -> (Self, Option<String>) {
        match GpuContext::acquire() {
            Ok(ctx) => {
                let label = ctx.adapter.get_info().name;
                let session = Self {
                    renderer: Some(Mutex::new(EventWavefrontRenderer::new(ctx))),
                    label,
                    lost: Mutex::new(None),
                    kernel_rejected: AtomicBool::new(false),
                };
                (session, None)
            }
            Err(error) => {
                let reason = error.to_string();
                tracing::warn!(%reason, "no device GPU for path tracing");
                (Self::disabled(&reason), Some(reason))
            }
        }
    }

    /// Acquires the device GPU: a build without device GPU support has none.
    #[cfg(not(feature = "device-gpu"))]
    pub(in crate::render) fn acquire_with_diagnostics() -> (Self, Option<String>) {
        (Self::disabled(NOT_BUILT), Some(NOT_BUILT.to_owned()))
    }

    /// The adapter's name, empty for a session without a device.
    pub(in crate::render) fn label(&self) -> &str {
        &self.label
    }

    /// Why the session is unusable, `None` while it is healthy.
    pub(in crate::render) fn lost_reason(&self) -> Option<String> {
        self.lost
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Whether the session lost its device.
    pub(in crate::render) fn is_lost(&self) -> bool {
        self.lost_reason().is_some()
    }

    /// Whether the session was lost because the driver could not build a kernel.
    pub(in crate::render) fn lost_to_rejected_kernel(&self) -> bool {
        self.kernel_rejected.load(Ordering::Acquire)
    }

    /// Records `reason` as the loss of this session, keeping an earlier reason.
    #[cfg(feature = "device-gpu")]
    fn mark_lost(&self, reason: String) {
        self.lost
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_or_insert(reason);
    }

    /// Traces the samples of `range` into `sum`, one submission per sample, in `class` (the
    /// stone's pass class).
    ///
    /// `sum` holds one value per pixel and is written only into; a result other than
    /// [`EwPass::Done`] leaves it to be discarded.
    pub(in crate::render) fn accumulate(
        &self,
        scene: &OwnedScene,
        class: u32,
        range: ChunkRange,
        sum: &mut [Vec3],
        stopped: &dyn Fn() -> bool,
    ) -> EwPass {
        if stopped() {
            return EwPass::Cancelled;
        }
        if let Some(reason) = self.lost_reason() {
            return EwPass::Lost(reason);
        }
        #[cfg(feature = "device-gpu")]
        let pass = self.run(scene, class, range, sum, stopped);
        #[cfg(not(feature = "device-gpu"))]
        let pass = Self::run(scene, class, range, sum, stopped);
        if matches!(pass, EwPass::Done(_)) && !sums_are_valid(sum) {
            #[cfg(feature = "device-gpu")]
            return self.lose(INVALID_SUMS.to_owned());
            #[cfg(not(feature = "device-gpu"))]
            return Self::lose(INVALID_SUMS.to_owned());
        }
        pass
    }

    /// Marks the session lost for `reason`, logs the reason in full (the status line may cut
    /// it short) and returns it as the pass result.
    #[cfg(feature = "device-gpu")]
    fn lose(&self, reason: String) -> EwPass {
        tracing::warn!(
            adapter = %self.label,
            %reason,
            "device GPU path tracing lost; the CPU traces instead"
        );
        self.mark_lost(reason.clone());
        EwPass::Lost(reason)
    }

    /// Marks the session lost because the driver could not build `kernel` for pass class
    /// `class`, logging the device's failure in full.
    #[cfg(feature = "device-gpu")]
    fn reject_kernel(&self, kernel: &str, class: u32, detail: &str) -> EwPass {
        tracing::warn!(
            adapter = %self.label,
            kernel,
            class,
            %detail,
            "the GPU driver could not build a path tracing kernel; its class is traced on the CPU"
        );
        self.kernel_rejected.store(true, Ordering::Release);
        self.mark_lost(KERNEL_LOST.to_owned());
        EwPass::KernelRejected
    }

    /// Marks the session lost for `reason` and returns that as the pass result.
    #[cfg(not(feature = "device-gpu"))]
    const fn lose(reason: String) -> EwPass {
        EwPass::Lost(reason)
    }

    /// The sample loop of [`Self::accumulate`] on the device.
    #[cfg(feature = "device-gpu")]
    fn run(
        &self,
        scene: &OwnedScene,
        class: u32,
        range: ChunkRange,
        sum: &mut [Vec3],
        stopped: &dyn Fn() -> bool,
    ) -> EwPass {
        let Some(renderer) = &self.renderer else {
            return EwPass::Lost("no device GPU renderer".into());
        };
        let Ok(mut renderer) = renderer.lock() else {
            return self.lose("GPU renderer mutex poisoned (a previous turn panicked)".into());
        };
        let Some(end) = range.sample_offset.checked_add(range.spp) else {
            return EwPass::Refused("the sample range overflows".into());
        };
        renderer.set_surface_scene(&scene.surface_scene());
        // The losses of a range that was cancelled or failed go with its discarded sums.
        drop(renderer.take_solve_report());
        let frame = scene.frame_scene();
        for sample in range.sample_offset..end {
            if stopped() {
                return EwPass::Cancelled;
            }
            // The stone's concave tools travel with the call; without them the stone would be
            // drawn flat.
            let result = pollster::block_on(renderer.accumulate_via_class_with_tools(
                &frame,
                scene.tools(),
                class,
                sample,
                1,
                sum,
            ));
            if let Err(error) = result {
                return match pass_fault(&error) {
                    PassFault::KernelRejected { kernel, detail } => {
                        self.reject_kernel(&kernel, class, &detail)
                    }
                    PassFault::Lost(reason) => self.lose(reason),
                    PassFault::Refused(reason) => EwPass::Refused(reason),
                };
            }
            std::thread::sleep(DUTY_GAP);
        }
        EwPass::Done(renderer.take_solve_report())
    }

    /// A build without device GPU support never has a device to trace on.
    #[cfg(not(feature = "device-gpu"))]
    fn run(
        _scene: &OwnedScene,
        _class: u32,
        _range: ChunkRange,
        _sum: &mut [Vec3],
        _stopped: &dyn Fn() -> bool,
    ) -> EwPass {
        EwPass::Lost(NOT_BUILT.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::backend::BackendManager;
    #[cfg(feature = "device-gpu")]
    use crate::render::backend::TraceBackend;
    use pleochroma::optics::raytracer::LightingPreset;
    use pleochroma_web_core::{
        render::trace_chunk_abortable,
        scene::{CameraSpec, FinishSpec, LightingSpec, MaterialSpec, SceneSpec, planes_to_data},
    };
    use std::{sync::Arc, time::Instant};

    fn scene(material: &str, width: u32, height: u32) -> OwnedScene {
        let spec = SceneSpec {
            width,
            height,
            planes: planes_to_data(
                &pleochroma::geometry::StandardGemCuts::standard_round_brilliant(),
            ),
            finishes: FinishSpec::AllPolished,
            material: MaterialSpec::catalogue(material),
            camera: CameraSpec {
                yaw: 0.6,
                pitch: 0.45,
                distance: 3.0,
            },
            lighting: LightingSpec {
                preset_index: LightingPreset::Daylight.index(),
                exposure: 1.0,
                light_yaw: 0.7,
                light_pitch: 0.8,
                backdrop_index: crate::design_props::backdrop_index(
                    crate::settings::LightingSettings::default().backdrop,
                ),
                head_shadow_deg: 16.0,
                surface_glare: 1.0,
                hdr_yaw_deg: 0.0,
                hdr_follows_camera: false,
            },
            max_bounces: 12,
            hdr_id: None,
        };
        OwnedScene::build(&spec, None).expect("scene")
    }

    fn range() -> ChunkRange {
        ChunkRange {
            first_pixel: 0,
            stride: 1,
            sample_offset: 1,
            spp: 3,
        }
    }

    /// FX14 pt 1: a request the device declined (a validation or out-of-memory error) refuses
    /// only this range and keeps the session; a lost device or a timed-out chunk loses it.
    #[cfg(feature = "device-gpu")]
    #[test]
    fn a_declined_event_wavefront_pass_is_refused_and_not_lost() {
        let declined = pass_fault(&EwError::Declined("request rejected: bind group".into()));
        assert!(
            matches!(&declined, PassFault::Refused(text) if text.contains("declined")),
            "{declined:?}"
        );
        assert!(matches!(
            pass_fault(&EwError::DeviceLost("gone".into())),
            PassFault::Lost(_)
        ));
        assert!(matches!(
            pass_fault(&EwError::ChunkTimeout),
            PassFault::Lost(_)
        ));
        assert!(matches!(
            pass_fault(&EwError::TrayVariant),
            PassFault::Refused(_)
        ));
    }

    /// FX14 pt 1: a kernel the device declined to build is a rejected kernel (its class moves to
    /// the CPU), while a device lost during a build loses the session, through the same path as
    /// any other loss.
    #[cfg(feature = "device-gpu")]
    #[test]
    fn a_device_lost_during_a_kernel_build_is_lost_and_a_declined_kernel_is_rejected() {
        use pleochroma::renderer::gpu::event_wavefront::EwKernel;

        let lost = pass_fault(&EwError::DeviceLost("device lost (Unknown): build".into()));
        assert!(
            matches!(&lost, PassFault::Lost(text) if text.contains("build")),
            "{lost:?}"
        );
        let rejected = pass_fault(&EwError::KernelCompile {
            kernel: EwKernel::Extend,
            class: 1,
            detail: "Validation Error: shader".into(),
        });
        assert!(
            matches!(&rejected, PassFault::KernelRejected { detail, .. } if detail.contains("shader")),
            "{rejected:?}"
        );
    }

    #[test]
    fn the_report_names_the_adapter_and_the_event_wavefront() {
        assert_eq!(
            gpu_report("Adreno (TM) 740"),
            "Device GPU · Adreno (TM) 740 (event wavefront)"
        );
    }

    #[test]
    fn only_finite_non_negative_sums_are_valid() {
        assert!(sums_are_valid(&[Vec3::ZERO, Vec3::new(1.0, 2.0, 0.5)]));
        assert!(!sums_are_valid(&[Vec3::new(f32::NAN, 0.0, 0.0)]));
        assert!(!sums_are_valid(&[Vec3::new(0.0, f32::INFINITY, 0.0)]));
        assert!(!sums_are_valid(&[Vec3::new(0.0, 0.0, -0.001)]));
    }

    #[test]
    fn a_lost_session_retraces_the_entire_range_on_the_cpu() {
        let scene = scene("Diamond", 16, 12);
        let manager = BackendManager::new();
        manager.begin(1);
        let session = EwGpuSession::disabled("GPU device lost or unresponsive: test");
        assert!(session.is_lost());
        let expected = trace_chunk_abortable(&scene, range(), &|| false)
            .traced()
            .expect("CPU reference");
        let actual = manager
            .trace_event_wavefront(
                &session,
                &scene,
                range(),
                &AtomicBool::new(false),
                &|| false,
                1,
            )
            .traced()
            .expect("CPU fallback");
        assert_eq!(actual, expected);
        let report = manager.report();
        assert!(report.starts_with("Device CPU"), "{report}");
        #[cfg(feature = "device-gpu")]
        assert!(report.contains("device lost"), "{report}");
    }

    #[cfg(feature = "device-gpu")]
    #[test]
    fn stopped_work_is_discarded_not_retraced() {
        let scene = scene("Diamond", 16, 12);
        let manager = BackendManager::new();
        manager.begin(1);
        let session = EwGpuSession::disabled("lost");
        assert!(
            manager
                .trace_event_wavefront(
                    &session,
                    &scene,
                    range(),
                    &AtomicBool::new(true),
                    &|| false,
                    1,
                )
                .traced()
                .is_none()
        );
        assert!(
            manager
                .trace_event_wavefront(
                    &session,
                    &scene,
                    range(),
                    &AtomicBool::new(false),
                    &|| true,
                    1,
                )
                .traced()
                .is_none()
        );
    }

    #[test]
    fn a_partitioned_range_is_not_a_whole_frame_and_is_declined() {
        let scene = scene("Diamond", 16, 12);
        let manager = BackendManager::new();
        let session = EwGpuSession::disabled("lost");
        let strided = ChunkRange {
            stride: 2,
            ..range()
        };
        assert!(
            manager
                .trace_event_wavefront(
                    &session,
                    &scene,
                    strided,
                    &AtomicBool::new(false),
                    &|| false,
                    1,
                )
                .traced()
                .is_none()
        );
    }

    #[test]
    fn a_lost_session_is_replaced_at_most_once_per_cool_down() {
        let manager = BackendManager::new();
        let session = EwGpuSession::disabled("GPU device lost or unresponsive: test");
        assert!(manager.replace_lost_spectral(&session));
        assert!(!manager.replace_lost_spectral(&session));
    }

    #[test]
    fn a_session_lost_to_a_rejected_kernel_is_replaced_inside_the_cool_down() {
        let manager = BackendManager::new();
        *manager.gpu.spectral_replaced.lock().expect("stamp") = Some(Instant::now());
        let rejected =
            EwGpuSession::disabled("the GPU driver could not build a path tracing kernel");
        rejected.kernel_rejected.store(true, Ordering::Release);
        assert!(rejected.lost_to_rejected_kernel());
        assert!(manager.replace_lost_spectral(&rejected));
        let lost = EwGpuSession::disabled("GPU device lost or unresponsive: test");
        assert!(!manager.replace_lost_spectral(&lost));
    }

    #[test]
    fn a_rejected_class_is_recorded_once_and_alone() {
        let manager = BackendManager::new();
        assert!(!manager.class_rejected(14));
        manager.reject_class(14);
        manager.reject_class(14);
        assert!(manager.class_rejected(14));
        assert!(!manager.class_rejected(45));
        assert_eq!(
            *manager.gpu.spectral_rejected.lock().expect("rejected"),
            vec![14]
        );
    }

    #[test]
    fn live_and_export_share_the_one_path_tracing_probe() {
        let live = BackendManager::new();
        let export = BackendManager::sharing(&live.probe());
        assert!(Arc::ptr_eq(&live.gpu.spectral, &export.gpu.spectral));
        assert!(Arc::ptr_eq(
            &live.gpu.spectral_replaced,
            &export.gpu.spectral_replaced
        ));
        assert!(Arc::ptr_eq(
            &live.gpu.spectral_rejected,
            &export.gpu.spectral_rejected
        ));
    }

    #[cfg(feature = "device-gpu")]
    #[test]
    fn a_stone_the_device_variant_cannot_trace_goes_to_the_cpu_with_its_reason() {
        // A class value that names no kind is refused by the browser variant; a plain stone
        // is not.
        assert_eq!(browser_pass_class(0), None);
        assert!(pass_class(&GemMaterial::diamond()).is_ok());
        let manager = BackendManager::new();
        manager.begin(1);
        manager.cpu_fallback(1, FEATURE_NOT_COMPILED);
        assert_eq!(
            manager.report(),
            "Device CPU · this stone needs a GPU kernel feature the device GPU does not compile"
        );
    }

    #[cfg(feature = "device-gpu")]
    #[test]
    fn a_lost_session_inside_the_cool_down_keeps_the_stone_on_the_cpu() {
        let manager = BackendManager::new();
        manager.begin(1);
        *manager.gpu.spectral_replaced.lock().expect("stamp") = Some(Instant::now());
        *manager.gpu.spectral.lock().expect("probe") = Some((
            Arc::new(EwGpuSession::disabled(
                "GPU device lost or unresponsive: test",
            )),
            None,
        ));
        let backend = manager.prepare_event_wavefront(&scene("Diamond", 16, 12), 1);
        assert!(matches!(backend, TraceBackend::Cpu));
        assert!(manager.report().contains("device lost"));
    }

    #[cfg(feature = "device-gpu")]
    #[test]
    fn a_stone_of_a_rejected_class_stays_on_the_cpu_without_a_device() {
        let manager = BackendManager::new();
        manager.begin(1);
        let sapphire = scene("Sapphire", 16, 12);
        let class = pass_class(sapphire.material()).expect("a plain sapphire has a pass class");
        assert_ne!(Ok(class), pass_class(&GemMaterial::diamond()));
        manager.reject_class(class);
        let backend = manager.prepare_event_wavefront(&sapphire, 1);
        assert!(matches!(backend, TraceBackend::Cpu));
        assert_eq!(manager.report(), format!("Device CPU · {KERNEL_REJECTED}"));
        assert!(manager.gpu.spectral.lock().expect("probe").is_none());
    }

    /// Traces a small stone of each kind (isotropic, uniaxial, biaxial: one pass class each)
    /// through the real event wavefront and compares its mean luminance with the CPU's.
    #[cfg(feature = "device-gpu")]
    #[test]
    #[ignore = "needs a GPU adapter"]
    fn the_event_wavefront_agrees_with_the_cpu_on_mean_luminance() {
        let manager = BackendManager::new();
        for (epoch, material) in (1_u64..).zip(["Diamond", "Sapphire", "Tanzanite"]) {
            let scene = scene(material, 32, 24);
            manager.begin(epoch);
            let backend = manager.prepare_event_wavefront(&scene, epoch);
            assert!(
                matches!(backend, TraceBackend::Gpu(..)),
                "{material}: {}",
                manager.report()
            );
            let range = ChunkRange {
                sample_offset: 0,
                spp: 16,
                ..range()
            };
            let gpu = manager
                .trace(
                    &backend,
                    &scene,
                    range,
                    &AtomicBool::new(false),
                    &|| false,
                    epoch,
                )
                .traced()
                .expect("GPU frame");
            assert!(
                manager.report().starts_with("Device GPU"),
                "{material}: {}",
                manager.report()
            );
            let cpu = trace_chunk_abortable(&scene, range, &|| false)
                .traced()
                .expect("CPU frame");
            let mean = |sums: &[Vec3]| sums.iter().map(|s| s.y).sum::<f32>() / sums.len() as f32;
            let (gpu, cpu) = (mean(&gpu), mean(&cpu));
            println!("{material}: mean luminance GPU {gpu} CPU {cpu}");
            assert!(
                (gpu - cpu).abs() <= 0.25 * cpu.max(1e-6),
                "{material}: GPU {gpu} vs CPU {cpu}"
            );
        }
    }
}
