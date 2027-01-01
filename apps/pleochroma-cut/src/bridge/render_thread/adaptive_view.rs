//! Adaptive sampling in the live viewport (Preferences > Rendering > "Adaptive Sampling in the
//! Viewport"). Compiled with the optional `adaptive-sampling` feature and in test builds; a
//! shipped build without the feature never starts a run, whatever the saved switch says.
//!
//! # What it does
//!
//! While the stone stands still and the viewport refines progressively, the picture normally
//! gives every pixel the same number of samples, up to the viewport's sample cap. With the
//! preference on, the first pass of a still view is the ordinary one-sample pass (it produces the
//! first image and the denoiser's guide buffers); from then on the view runs an
//! [`AdaptiveRun`]: passes that start at 16 samples per pixel and grow while they stay shorter
//! than the time between two pictures, over the *live* tiles only, a tile stopping as
//! soon as its two half-images agree (`TARGET_NOISE_PRESETS[DEFAULT_TARGET_NOISE_PRESET]`, the
//! "Standard" target, after [`VIEWPORT_MIN_SPP`] samples). The samples that would have gone to
//! clean tiles go to the noisy ones, so the picture cleans up sooner.
//!
//! # What is shown
//!
//! The run hands out a true running sum (`AdaptiveRun::running_sum_into`): every pixel's sum,
//! scaled to the sample count of the live tiles. That one count is the divisor of the picture and
//! the count the denoiser's strength follows, so the filter weakens as the picture refines. The
//! picture is built only when it is sent, straight into the display buffer. The progress bar shows
//! the samples per pixel the live tiles have, over the viewport's cap; when every tile has stopped
//! (or the cap is reached) it shows the full cap, which reads "Complete".
//!
//! # When a run starts and ends
//!
//! A run lives exactly as long as one accumulation: any reset of the progressive accumulation (a
//! pose, design, material, lighting, exposure, resolution or engine change, a preview phase, the
//! preference itself) drops it, and the next still frame starts a new one from zero. A new sample
//! cap continues the run; a cap below [`MIN_ADAPTIVE_CAP`] starts none. The Ray-Traced engine,
//! the camera preview phases and a remote lane (an epoch the viewport combines with, a remote
//! that owns the image) keep the ordinary accumulation. A pause or any other cancel costs at
//! most the pass that was running.
//!
//! # One engine per pass
//!
//! A pass runs on the GPU when the compute choice allows it and the backend takes it, and on the
//! CPU otherwise. The viewport's CPU+GPU split (`live_split`, the hybrid frame) is not used for
//! adaptive passes: a pass is traced by one engine. When the GPU declines a pass, the rest of the
//! run stays on the CPU.

#[cfg(all(test, feature = "gpu"))]
mod card_loss_tests;
mod cpu_pass;
#[cfg(test)]
mod tests;

use super::{
    gpu_backend::{BackendFrame, LivePass, ViewportGpu},
    local_preview::RenderPhase,
    pacing::DENOISE_MIN_INTERVAL,
};
use crate::settings::model::LocalComputeTarget;
use cpu_pass::CpuPass;
use glam::Vec3;
use pleochroma::{
    optics::raytracer::FrameSolveReport,
    renderer::{
        adaptive::{
            AdaptiveRun, AdaptiveSettings, AdaptiveSettingsError, DEFAULT_TARGET_NOISE_PRESET,
            Pass, TARGET_NOISE_PRESETS,
        },
        gpu_backend::GpuAccumulate,
        path_cache::PathCacheFrame,
    },
};
use std::{
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

/// No tile of the viewport stops before this many samples per pixel. A viewport refines under
/// a cap of a few hundred, so the check starts early.
pub const VIEWPORT_MIN_SPP: u32 = 32;

/// The smallest viewport sample cap that runs adaptively. Below it, the minimum leaves too little
/// to save and the ordinary accumulation is the cheaper way to finish.
pub const MIN_ADAPTIVE_CAP: u32 = 64;

/// The scale of the convergence check's tone map: 1, because the renderer's values already hold
/// the viewport's exposure (it sits in the lighting rig) and the display tone-map applies no
/// exposure of its own.
const CHECK_SCALE: f32 = 1.0;

/// The adaptive settings of a viewport capped at `cap` samples per pixel: the provisional
/// defaults (relative `L*`, 16-sample passes, 16-pixel tiles) with `target_noise` and a minimum
/// of [`VIEWPORT_MIN_SPP`] (less for a tiny cap).
#[must_use]
pub fn viewport_settings(cap: u32, target_noise: f32) -> AdaptiveSettings {
    let base = AdaptiveSettings::provisional(cap);
    let min_spp = (VIEWPORT_MIN_SPP.min(cap) / base.pass_spp * base.pass_spp).max(base.pass_spp);
    AdaptiveSettings {
        target_noise,
        min_spp,
        ..base
    }
}

/// The relative `L*` target of the "Standard" preset, what the viewport uses.
#[must_use]
pub const fn standard_target_noise() -> f32 {
    TARGET_NOISE_PRESETS[DEFAULT_TARGET_NOISE_PRESET].1
}

/// Whether the viewport samples adaptively this frame: the preference is on, the engine is the
/// path tracer, no remote lane is involved and the view is still (the final phase).
#[must_use]
pub(super) const fn applies(
    enabled: bool,
    ray_traced: bool,
    remote: bool,
    phase: RenderPhase,
) -> bool {
    enabled && !ray_traced && !remote && matches!(phase, RenderPhase::Final)
}

/// The longest pass, in samples per pixel, that stays within the time between two pictures when
/// one sample per pixel takes `sample`. Without a measurement it is 0, which gives one pass size.
fn longest_pass(sample: Option<Duration>) -> u32 {
    sample.map_or(0, |sample| {
        DENOISE_MIN_INTERVAL
            .as_nanos()
            .checked_div(sample.as_nanos())
            .map_or(u32::MAX, |passes| {
                u32::try_from(passes).unwrap_or(u32::MAX)
            })
    })
}

/// What [`AdaptiveView::sync`] needs to know about this frame.
#[derive(Clone, Copy, Debug)]
pub(super) struct Wanted {
    /// [`applies`] for this frame.
    pub(super) applies: bool,
    /// The progressive accumulation was reset this frame (a scene change or a new size).
    pub(super) reset: bool,
    /// The ordinary first pass of this accumulation is done (its image and guides exist).
    pub(super) first_pass_done: bool,
    /// The frame size.
    pub(super) size: (u32, u32),
    /// The viewport's sample cap.
    pub(super) cap: u32,
}

/// How one adaptive pass ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PassOutcome {
    /// The pass was traced and the convergence check ran.
    Traced,
    /// The run had no pass left.
    Finished,
    /// The frame's cancellation fired; the run is as it was before the pass.
    Cancelled,
    /// The pass could not be traced; the run was given up and nothing was booked.
    Refused,
    /// The graphics card failed in the middle of the pass. The run was dropped; the next still
    /// frame starts a new one.
    Dropped,
}

impl PassOutcome {
    /// Whether the iteration goes on to show the picture.
    pub(super) const fn landed(self) -> bool {
        match self {
            Self::Traced | Self::Finished => true,
            Self::Cancelled | Self::Refused | Self::Dropped => false,
        }
    }
}

/// What became of a pass offered to the graphics card.
enum GpuTurn {
    /// The card traced it into the run's sums.
    Traced,
    /// The frame's cancellation fired; the sums are untouched.
    Cancelled,
    /// The card did not take it: the CPU traces the pass.
    NotTaken,
    /// The card failed in the middle: the sums may hold a part of the pass.
    Dropped,
}

/// The frame-sized buffers of the runs, kept from run to run.
#[derive(Default)]
struct RunBuffers {
    sum: Vec<Vec3>,
    half_b: Vec<Vec3>,
    /// The CPU pass that is being traced, `(pass sum, odd-sample sum)` per pixel. Only the live
    /// tiles of a finished pass are read from it.
    stage: Vec<(Vec3, Vec3)>,
}

impl RunBuffers {
    /// Zeroes the sums for a frame of `pixels` pixels, keeping their capacity.
    fn zero(&mut self, pixels: usize) {
        for buffer in [&mut self.sum, &mut self.half_b] {
            buffer.clear();
            buffer.resize(pixels, Vec3::ZERO);
        }
    }
}

/// One engaged run.
struct Engaged {
    run: AdaptiveRun,
    size: (u32, u32),
    cap: u32,
    /// The time one sample per pixel took in the card's last finished pass.
    gpu_sample: Option<Duration>,
    /// The time one sample per pixel took in the CPU's last finished pass.
    cpu_sample: Option<Duration>,
    /// `false` once the GPU declined a pass of this run.
    gpu_usable: bool,
    /// What the passes of this run lost to failed field solves; dropped with the run.
    solve_report: FrameSolveReport,
}

impl Engaged {
    fn start(
        target_noise: f32,
        (width, height): (u32, u32),
        cap: u32,
    ) -> Result<Self, AdaptiveSettingsError> {
        let run = AdaptiveRun::new(viewport_settings(cap, target_noise), width, height)?
            .with_growing_passes();
        Ok(Self {
            run,
            size: (width, height),
            cap,
            gpu_sample: None,
            cpu_sample: None,
            gpu_usable: true,
            solve_report: FrameSolveReport::default(),
        })
    }

    /// Every tile has stopped, or the cap is reached.
    fn finished(&self) -> bool {
        self.run.samples_done() >= self.cap || self.run.map().is_done()
    }

    /// Takes the viewport's new sample cap and says whether the run goes on under it. A cap at
    /// or below the samples done leaves a finished picture.
    fn take_cap(&mut self, cap: u32) -> bool {
        if cap == self.cap {
            return true;
        }
        if cap > self.run.samples_done()
            && let Err(error) = self.run.set_max_spp(cap)
        {
            tracing::debug!(%error, "the adaptive run cannot take the new sample cap");
            return false;
        }
        self.cap = cap;
        true
    }
}

/// The adaptive state of the viewport's render loop.
pub(super) struct AdaptiveView {
    engaged: Option<Engaged>,
    /// The settings were refused for this accumulation; the ordinary one carries on.
    refused: bool,
    target_noise: f32,
    buffers: RunBuffers,
    /// How many pictures were built (a test record).
    #[cfg(test)]
    pub(super) pictures: std::cell::Cell<u32>,
}

impl Default for AdaptiveView {
    fn default() -> Self {
        Self::with_target_noise(standard_target_noise())
    }
}

impl AdaptiveView {
    /// A view whose tiles stop at `target_noise` (relative `L*`).
    pub(super) const fn with_target_noise(target_noise: f32) -> Self {
        Self {
            engaged: None,
            refused: false,
            target_noise,
            buffers: RunBuffers {
                sum: Vec::new(),
                half_b: Vec::new(),
                stage: Vec::new(),
            },
            #[cfg(test)]
            pictures: std::cell::Cell::new(0),
        }
    }

    /// Brings the run in step with this frame and says whether the adaptive path drives it.
    ///
    /// Call once per frame, after the progressive accumulation was reset or kept. A reset (or a
    /// frame the adaptive path does not apply to) drops the run; a run starts on the first frame
    /// after the ordinary first pass, under a cap of at least [`MIN_ADAPTIVE_CAP`]; a changed size
    /// restarts it; a changed cap continues it, unless the run cannot take that cap.
    pub(super) fn sync(&mut self, want: Wanted) -> bool {
        if !want.applies || want.reset {
            self.engaged = None;
            self.refused = false;
        }
        if !want.applies {
            return false;
        }
        if let Some(engaged) = self.engaged.as_mut() {
            if engaged.size == want.size && engaged.take_cap(want.cap) {
                return true;
            }
            self.engaged = None;
        }
        if self.refused || !want.first_pass_done || want.cap < MIN_ADAPTIVE_CAP {
            return false;
        }
        match Engaged::start(self.target_noise, want.size, want.cap) {
            Ok(engaged) => {
                let (width, height) = want.size;
                self.buffers.zero(width as usize * height as usize);
                self.engaged = Some(engaged);
                true
            }
            Err(error) => {
                tracing::warn!(%error, "adaptive viewport sampling refused; sampling as usual");
                self.refused = true;
                false
            }
        }
    }

    /// Whether a run is engaged.
    #[cfg(test)]
    pub(super) const fn is_engaged(&self) -> bool {
        self.engaged.is_some()
    }

    /// Whether a pass of the run lost light to a failed field solve.
    pub(super) fn has_solve_failures(&self) -> bool {
        self.engaged
            .as_ref()
            .is_some_and(|engaged| !engaged.solve_report.is_clean())
    }

    /// Every tile has stopped, or the cap is reached (`false` without a run).
    pub(super) fn is_finished(&self) -> bool {
        self.engaged.as_ref().is_some_and(Engaged::finished)
    }

    /// The samples per pixel to report against the viewport's cap: the live tiles' count, the full
    /// cap once the run is finished, and at least one (the ordinary first pass).
    pub(super) fn samples_shown(&self) -> u32 {
        self.engaged.as_ref().map_or(0, |engaged| {
            if engaged.finished() {
                engaged.cap
            } else {
                engaged.run.samples_done().max(1)
            }
        })
    }

    /// How many samples the run's own picture holds: 0 without a run or before its first pass
    /// (the ordinary image is shown until then).
    pub(super) fn picture_samples(&self) -> u32 {
        self.engaged
            .as_ref()
            .map_or(0, |engaged| engaged.run.samples_done())
    }

    /// Writes the run's picture into `out` as a running sum of [`Self::picture_samples`] samples;
    /// `out` is empty without a run.
    pub(super) fn write_sum(&self, out: &mut Vec<Vec3>) {
        #[cfg(test)]
        self.pictures.set(self.pictures.get() + 1);
        match &self.engaged {
            Some(engaged) => engaged.run.running_sum_into(&self.buffers.sum, out),
            None => out.clear(),
        }
    }

    /// Traces the next pass of the run for `frame` with one engine: the GPU when `compute` allows
    /// it, the CPU otherwise. With the viewport's path cache (`Some`) the stone pixels of the live
    /// tiles shade from the cache, on the GPU's phase B kernel or the CPU; `None` is the plain
    /// pass.
    pub(super) fn trace_pass_cached(
        &mut self,
        backend: &mut ViewportGpu,
        compute: LocalComputeTarget,
        frame: &BackendFrame<'_>,
        cache: Option<&PathCacheFrame<'_, '_>>,
        cancel: &AtomicBool,
    ) -> PassOutcome {
        // An explicit GPU choice waits for the shader; the combined choice never holds up a pass
        // for it and traces on the CPU until the GPU is ready.
        let gpu = match compute {
            LocalComputeTarget::Cpu => None,
            LocalComputeTarget::Gpu => Some((backend, true)),
            LocalComputeTarget::CpuGpu => Some((backend, false)),
        };
        self.trace_pass_on_cached(gpu, frame, cache, cancel)
    }

    /// Traces the next pass without a cache; see [`Self::trace_pass_on_cached`].
    #[cfg(test)]
    pub(super) fn trace_pass_on(
        &mut self,
        gpu: Option<(&mut ViewportGpu, bool)>,
        frame: &BackendFrame<'_>,
        cancel: &AtomicBool,
    ) -> PassOutcome {
        self.trace_pass_on_cached(gpu, frame, None, cancel)
    }

    /// Traces the next pass: on the GPU when `gpu` is given (with whether to wait for its
    /// preparation) and it takes the pass, else on the CPU; then runs the convergence check.
    /// With `cache` the stone pixels shade from the path cache.
    pub(super) fn trace_pass_on_cached(
        &mut self,
        gpu: Option<(&mut ViewportGpu, bool)>,
        frame: &BackendFrame<'_>,
        cache: Option<&PathCacheFrame<'_, '_>>,
        cancel: &AtomicBool,
    ) -> PassOutcome {
        self.trace_pass_with(gpu, frame, cache, cancel, cpu_pass::trace_live_pass_cached)
    }

    /// [`Self::trace_pass_on_cached`] with the CPU's tracer (the seam the tests use to cut a pass
    /// off). The run is booked only for a whole pass.
    fn trace_pass_with(
        &mut self,
        gpu: Option<(&mut ViewportGpu, bool)>,
        frame: &BackendFrame<'_>,
        cache: Option<&PathCacheFrame<'_, '_>>,
        cancel: &AtomicBool,
        cpu: impl FnOnce(
            &BackendFrame<'_>,
            &Pass,
            &mut Vec<(Vec3, Vec3)>,
            Option<&PathCacheFrame<'_, '_>>,
            &AtomicBool,
        ) -> CpuPass,
    ) -> PassOutcome {
        let Some(engaged) = self.engaged.as_ref() else {
            return PassOutcome::Finished;
        };
        // After a lowered cap the run itself still has passes left.
        if engaged.finished() {
            return PassOutcome::Finished;
        }
        let (gpu_usable, before) = (engaged.gpu_usable, engaged.run.samples_done());
        let mut started = Instant::now();
        let turn = match gpu {
            Some(gpu) if gpu_usable => self.offer_to_gpu(gpu, frame, cache, cancel),
            _ => GpuTurn::NotTaken,
        };
        let by_card = match turn {
            GpuTurn::Traced => true,
            GpuTurn::Cancelled => return PassOutcome::Cancelled,
            GpuTurn::NotTaken => false,
            GpuTurn::Dropped => {
                self.engaged = None;
                return PassOutcome::Dropped;
            }
        };
        if !by_card {
            let Some(engaged) = self.engaged.as_mut() else {
                return PassOutcome::Finished;
            };
            // The CPU may be far slower than the card: its own speed limits its pass.
            let longest = longest_pass(engaged.cpu_sample);
            let Some(pass) = engaged.run.next_pass_within(longest) else {
                return PassOutcome::Finished;
            };
            started = Instant::now();
            match cpu(frame, &pass, &mut self.buffers.stage, cache, cancel) {
                CpuPass::Finished(lost) => {
                    cpu_pass::commit_stage(
                        &pass,
                        &self.buffers.stage,
                        (&mut self.buffers.sum, &mut self.buffers.half_b),
                    );
                    engaged.solve_report.merge(lost);
                }
                CpuPass::Cancelled => return PassOutcome::Cancelled,
                CpuPass::Unavailable(reason) => {
                    tracing::warn!(
                        reason,
                        "adaptive viewport pass not possible; sampling as usual"
                    );
                    self.engaged = None;
                    self.refused = true;
                    return PassOutcome::Refused;
                }
            }
        }
        let Some(engaged) = self.engaged.as_mut() else {
            return PassOutcome::Finished;
        };
        engaged
            .run
            .finish_pass(&self.buffers.sum, &self.buffers.half_b, CHECK_SCALE);
        let spp = (engaged.run.samples_done() - before).max(1);
        let sample = Some(started.elapsed() / spp);
        if by_card {
            engaged.gpu_sample = sample;
        } else {
            engaged.cpu_sample = sample;
        }
        PassOutcome::Traced
    }

    /// Offers the next pass to the graphics card, which adds it to the run's sums only as a
    /// whole unless it panics ([`GpuTurn::Dropped`]). A card that declines or refuses is not
    /// asked again in this run.
    fn offer_to_gpu(
        &mut self,
        (backend, wait): (&mut ViewportGpu, bool),
        frame: &BackendFrame<'_>,
        cache: Option<&PathCacheFrame<'_, '_>>,
        cancel: &AtomicBool,
    ) -> GpuTurn {
        let Some(engaged) = self.engaged.as_mut() else {
            return GpuTurn::NotTaken;
        };
        let longest = longest_pass(engaged.gpu_sample);
        let Some(pass) = engaged.run.next_pass_within(longest) else {
            return GpuTurn::NotTaken;
        };
        let (sum, half_b) = (
            self.buffers.sum.as_mut_slice(),
            self.buffers.half_b.as_mut_slice(),
        );
        let outcome = match cache {
            Some(cache) => backend.try_accumulate_cached_live_cancellable(
                frame,
                (pass.first_sample, pass.spp),
                (&pass.live, cache),
                (sum, Some(half_b)),
                wait,
                cancel,
            ),
            None => backend.try_accumulate_live_cancellable(
                frame,
                &pass,
                (sum, half_b),
                wait,
                cancel,
                &mut engaged.solve_report,
            ),
        };
        if let Some(cache) = cache {
            // The residuals the host completed for the GPU report on the cache frame.
            engaged.solve_report.merge(cache.take_solve_report());
        }
        match outcome {
            LivePass::Ended(GpuAccumulate::Done) => GpuTurn::Traced,
            LivePass::Ended(GpuAccumulate::Cancelled) => GpuTurn::Cancelled,
            LivePass::Ended(GpuAccumulate::Declined(reason)) => {
                tracing::debug!(reason, "GPU declined, the CPU renders this pass");
                engaged.gpu_usable = false;
                GpuTurn::NotTaken
            }
            LivePass::Ended(GpuAccumulate::Refused(error)) => {
                tracing::warn!(%error, "GPU refused the pass, the CPU renders it");
                engaged.gpu_usable = false;
                GpuTurn::NotTaken
            }
            // The card is being prepared or brought back: this pass is the CPU's.
            LivePass::Preparing => GpuTurn::NotTaken,
            LivePass::Panicked => GpuTurn::Dropped,
        }
    }
}
