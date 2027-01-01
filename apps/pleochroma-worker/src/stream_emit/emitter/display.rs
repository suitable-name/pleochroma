//! Denoised `DISPLAY_FRAME` pictures: tone-mapped 8-bit frames, denoised with guides from
//! a primary-ray prepass.
//!
//! # One denoiser thread per `DisplayOnly` request
//!
//! [`DisplayDenoiser::spawn`] starts a thread that first computes the request's guide
//! buffers ([`generate_guide_buffers_cancellable_geom_with_index`]) from the scene's camera
//! (`yaw`/`pitch`/`distance`/roll, at the viewer's fixed field of view), the planes and tools
//! of the POSED stone (the radiance is traced on the posed stone, so the guides must describe
//! it) and the reference index. They are computed once per request and reused for every frame. The
//! thread then turns each submitted merged sum into a picture with the viewer's pipeline
//! (`denoise_and_tonemap_frame_with_params_into_cancellable` with default filter
//! parameters, the same bytes as `denoise_and_tonemap_frame`). The denoise runs once per
//! merged sum, never per lane.
//!
//! # Never faster than it can denoise
//!
//! At most one denoise is in flight. A cadence tick hands over the current running total
//! only when the previous picture is finished; a tick that finds a denoise still running
//! sends no `DISPLAY_FRAME` (just its `PROGRESS`) and remembers that newer samples are
//! waiting, so the next free tick picks up the newest sum. The emitter thread itself
//! never denoises during a tick, so its `CANCEL`/`PING` polling and heartbeats are never
//! stalled by a multi-hundred-millisecond 4K denoise. Only the final frame is waited for
//! (with `PROGRESS` heartbeats every [`crate::stream_emit::HEARTBEAT_INTERVAL`]).
//!
//! # CPU, never the GPU
//!
//! The guide prepass and the À-Trous denoiser are both CPU code (`std::thread::scope`
//! loops). Neither submits a GPU program, so the one-GPU-program-at-a-time `GpuBackend`
//! FIFO is untouched and a GPU own lane keeps tracing while a frame denoises. The cost is
//! CPU time alongside the CPU tracer threads.
//!
//! # Cancellation
//!
//! Dropping the [`DisplayDenoiser`] (the request ended, was cancelled or superseded)
//! raises its cancel flag and closes its job channel: a guide prepass stops within a row,
//! an idle thread exits at once, and a denoise already running stops at its next cancel
//! point (between pixel blocks of the average, between À-Trous passes' rows and of the
//! tone-map) and sends nothing. The flag is raised once and never cleared. The thread is
//! never joined, so a superseded live-view request never waits for it.
//!
//! # Buffers
//!
//! The merged sum is copied into the thread (the emitter keeps merging into its own
//! total), but the copy's allocation is recycled: the picture returns the job's `Vec`, and
//! [`DisplayDenoiser`] refills it on the next submission. RGBA bytes are allocated per
//! picture, since the emitter owns each picture after it is handed out.
//!
//! If the thread cannot be started or dies, [`DisplayUpdate::Plain`] asks the emitter for
//! the plain tone-mapped running average instead -- a display frame is never withheld.

use crate::{
    blocks::thread_start::{SystemThreads, ThreadStarter},
    render_core::{camera_from_pose, pose::posed_scene},
};
use glam::Vec3;
use pleochroma::{
    geometry::{StoneGeometry, ToolPrimitive, plane::GpuFacetPlane},
    renderer::{
        denoise::{AtrousDenoiser, AtrousParams},
        frame_denoise::{
            DenoiseScratch, FirstHitSnapshot,
            denoise_and_tonemap_frame_with_params_into_cancellable,
        },
        guide_pass::generate_guide_buffers_cancellable_geom_with_index,
    },
};
use pleochroma_net::SceneState;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, RecvTimeoutError, TryRecvError},
    },
    time::Duration,
};

/// A finished display picture: the RGBA8 of a merged sum of `samples` samples.
pub(in crate::stream_emit) struct DisplayPicture {
    /// The generation of the job the picture was made from (see [`DisplayDenoiser::generation`]).
    generation: u64,
    /// Samples per pixel in the sum the picture was made from.
    pub(in crate::stream_emit) samples: u32,
    /// `width * height * 4` bytes.
    pub(in crate::stream_emit) rgba: Vec<u8>,
    /// The job's sum buffer, handed back for reuse; [`DisplayDenoiser`] takes it out
    /// before the picture reaches the emitter, so it is empty there.
    sum: Vec<Vec3>,
}

/// What one cadence tick should send (see [`DisplayDenoiser::tick`]).
pub(in crate::stream_emit) enum DisplayUpdate {
    /// A denoised picture finished since the last tick.
    Picture(DisplayPicture),
    /// The denoiser is unavailable and new samples landed: send the plain tone-mapped
    /// running average (the pre-denoise behaviour).
    Plain,
    /// Nothing to send this tick.
    Nothing,
}

/// One merged sum handed to the denoise thread.
struct Job {
    /// Which submission this is; the picture made from it carries the same number.
    generation: u64,
    /// Raised when a newer picture supersedes this job: the denoise stops at its next cancel
    /// point and the thread goes on to the next job. Also raised when the request ends.
    abandon: Arc<AtomicBool>,
    samples: u32,
    sum: Vec<Vec3>,
}

/// The pose and geometry a request's guides depend on (nothing else, see the module doc
/// comment).
struct GuideInputs {
    width: u32,
    height: u32,
    yaw: f32,
    pitch: f32,
    distance: f32,
    camera_roll: f32,
    camera_pan: [f32; 2],
    planes: Vec<GpuFacetPlane>,
    /// Concave tools: a tool hit carries facet id `planes.len() + k`, so the denoiser's
    /// edge guides see a tool's walls as distinct facets rather than seeing through them.
    tools: Vec<ToolPrimitive>,
    /// The material's reference index `n_d`: the guides' path signature follows the rays
    /// through the stone with it, so it is part of what the guides depend on.
    n_d: f32,
}

impl GuideInputs {
    /// The guide inputs of `posed`, a scene already posed (see `posed_scene`).
    fn of(posed: &SceneState) -> Self {
        Self {
            width: posed.width,
            height: posed.height,
            yaw: posed.yaw,
            pitch: posed.pitch,
            distance: posed.distance,
            camera_roll: posed.camera_roll,
            camera_pan: posed.camera_pan,
            planes: posed.planes.clone(),
            tools: posed.tools.clone(),
            n_d: posed.material.dispersion.n_d(),
        }
    }
}

/// One `DisplayOnly` request's denoise thread and its hand-over state (see the module
/// doc comment).
pub(in crate::stream_emit) struct DisplayDenoiser {
    jobs: mpsc::Sender<Job>,
    pictures: mpsc::Receiver<DisplayPicture>,
    cancel: Arc<AtomicBool>,
    /// A job was submitted and its picture not yet received.
    in_flight: bool,
    /// Samples landed since the last submission.
    dirty: bool,
    /// The thread could not start or has exited.
    gone: bool,
    /// The sum buffer of the last finished job, refilled by the next submission.
    spare_sum: Option<Vec<Vec3>>,
    /// The number of the newest submission, or of the last abandonment (each bumps it). Only a
    /// picture of exactly this generation is shown; one made from an older job is dropped.
    generation: u64,
    /// The abandon flag of the newest job.
    abandon: Arc<AtomicBool>,
}

impl DisplayDenoiser {
    /// Starts the denoise thread for `scene` (it computes the guides first).
    pub(in crate::stream_emit) fn spawn(scene: &SceneState) -> Self {
        Self::spawn_with(&SystemThreads, scene)
    }

    /// [`Self::spawn`] with the step that starts the denoise thread given. A refused start
    /// leaves a denoiser that is gone: its frames go out plain, never un-sent or stuck.
    fn spawn_with(starter: &impl ThreadStarter, scene: &SceneState) -> Self {
        let (jobs, job_rx) = mpsc::channel::<Job>();
        let (picture_tx, pictures) = mpsc::channel::<DisplayPicture>();
        let cancel = Arc::new(AtomicBool::new(false));
        if !scene.engine.denoises() {
            // The normal plain tone-map path handles cadence and final pictures.
            // No guides or denoise thread are created for deterministic AA taps.
            return Self {
                jobs,
                pictures,
                cancel,
                in_flight: false,
                dirty: false,
                gone: true,
                spare_sum: None,
                generation: 0,
                abandon: Arc::new(AtomicBool::new(false)),
            };
        }
        // The radiance is traced on the posed stone (a scene travels unposed, see
        // `render_core::pose`), so the guides describe the same stone: the planes and tools
        // as posed, not as designed. Built once per request, here.
        let inputs = GuideInputs::of(&posed_scene(scene));
        let flag = Arc::clone(&cancel);
        let spawned = starter.start("display-denoise", move || {
            run(&inputs, &flag, &job_rx, &picture_tx);
        });
        if let Err(e) = &spawned {
            tracing::warn!(
                "display frames go out un-denoised: could not start the denoise thread: {e}"
            );
        }
        Self {
            jobs,
            pictures,
            cancel,
            in_flight: false,
            dirty: false,
            gone: spawned.is_err(),
            spare_sum: None,
            generation: 0,
            abandon: Arc::new(AtomicBool::new(false)),
        }
    }

    /// One cadence tick: takes a finished picture (if any), then -- if samples landed
    /// since the last submission (`fresh` now, or remembered from a busy tick) and no
    /// denoise is in flight -- submits `total` (`samples_done` samples) for the next one.
    pub(in crate::stream_emit) fn tick(
        &mut self,
        fresh: bool,
        samples_done: u32,
        total: &[Vec3],
    ) -> DisplayUpdate {
        let finished = self.try_picture();
        self.tick_with(finished, fresh, samples_done, total)
    }

    /// [`Self::tick`] with the finished picture (if any) already taken.
    fn tick_with(
        &mut self,
        finished: Option<DisplayPicture>,
        fresh: bool,
        samples_done: u32,
        total: &[Vec3],
    ) -> DisplayUpdate {
        self.dirty |= fresh;
        if self.gone {
            let plain = self.dirty && samples_done > 0;
            self.dirty = false;
            return if plain {
                DisplayUpdate::Plain
            } else {
                DisplayUpdate::Nothing
            };
        }
        if self.dirty && samples_done > 0 && self.submit(samples_done, total) {
            self.dirty = false;
        }
        finished.map_or(DisplayUpdate::Nothing, DisplayUpdate::Picture)
    }

    /// The final picture: abandons whatever is still in flight (the thread stops that denoise at
    /// its next cancel point and its picture, if it still arrives, is dropped), submits `total`
    /// (`samples` samples) and waits for it, calling `heartbeat` every `heartbeat_every`
    /// meanwhile.
    /// `Ok(None)` if the thread is gone (the caller sends the plain tone-map).
    ///
    /// # Errors
    ///
    /// Whatever `heartbeat` returns (a transport failure).
    pub(in crate::stream_emit) fn finish<E>(
        &mut self,
        samples: u32,
        total: &[Vec3],
        heartbeat_every: Duration,
        mut heartbeat: impl FnMut() -> Result<(), E>,
    ) -> Result<Option<Vec<u8>>, E> {
        self.abandon_in_flight();
        if samples == 0 || !self.submit(samples, total) {
            return Ok(None);
        }
        Ok(self
            .wait(heartbeat_every, &mut heartbeat)?
            .map(|picture| picture.rgba))
    }

    /// A finished picture, without blocking.
    fn try_picture(&mut self) -> Option<DisplayPicture> {
        if self.gone {
            return None;
        }
        loop {
            match self.pictures.try_recv() {
                Ok(picture) => {
                    if let Some(current) = self.receive(picture) {
                        return Some(current);
                    }
                }
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => {
                    self.gone = true;
                    self.in_flight = false;
                    return None;
                }
            }
        }
    }

    /// Books a received picture: no denoise is in flight any more, and its sum buffer is
    /// kept for the next submission. A picture of an abandoned job is dropped (`None`): its
    /// sum buffer is still kept, but nothing else about it is booked.
    fn receive(&mut self, mut picture: DisplayPicture) -> Option<DisplayPicture> {
        let spare = std::mem::take(&mut picture.sum);
        if picture.generation != self.generation {
            self.spare_sum.get_or_insert(spare);
            return None;
        }
        self.in_flight = false;
        self.spare_sum = Some(spare);
        Some(picture)
    }

    /// Gives up on the denoise in flight, if any: raises its abandon flag, so the thread stops
    /// it at its next cancel point, and bumps the generation, so its picture is never shown.
    fn abandon_in_flight(&mut self) {
        if self.in_flight {
            self.abandon.store(true, Ordering::Relaxed);
            self.generation += 1;
            self.in_flight = false;
        }
    }

    /// Blocks for the in-flight picture, heartbeating every `every`; `None` once the
    /// thread is gone.
    fn wait<E>(
        &mut self,
        every: Duration,
        heartbeat: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Option<DisplayPicture>, E> {
        loop {
            match self.pictures.recv_timeout(every) {
                Ok(picture) => {
                    if let Some(current) = self.receive(picture) {
                        return Ok(Some(current));
                    }
                }
                Err(RecvTimeoutError::Timeout) => heartbeat()?,
                Err(RecvTimeoutError::Disconnected) => {
                    self.gone = true;
                    self.in_flight = false;
                    return Ok(None);
                }
            }
        }
    }

    /// Hands a copy of `total` to the thread unless a denoise is in flight; whether it did.
    /// The copy is written into the recycled buffer of the last finished job, if there is
    /// one.
    fn submit(&mut self, samples: u32, total: &[Vec3]) -> bool {
        if self.gone || self.in_flight {
            return false;
        }
        let mut sum = self.spare_sum.take().unwrap_or_default();
        sum.clear();
        sum.extend_from_slice(total);
        self.generation += 1;
        let abandon = Arc::new(AtomicBool::new(false));
        self.abandon = Arc::clone(&abandon);
        let job = Job {
            generation: self.generation,
            abandon,
            samples,
            sum,
        };
        if self.jobs.send(job).is_err() {
            self.gone = true;
            return false;
        }
        self.in_flight = true;
        true
    }
}

impl Drop for DisplayDenoiser {
    fn drop(&mut self) {
        // The job sender drops right after this, so an idle thread's `recv` ends too.
        self.cancel.store(true, Ordering::Relaxed);
        // A denoise already running sees only its job's flag.
        self.abandon.store(true, Ordering::Relaxed);
    }
}

/// The denoise thread: guides once, then one picture per job until the channel closes
/// or `cancel` is raised.
fn run(
    inputs: &GuideInputs,
    cancel: &AtomicBool,
    jobs: &mpsc::Receiver<Job>,
    pictures: &mpsc::Sender<DisplayPicture>,
) {
    // A pose that makes no camera has no display picture: the thread ends, as when the guide
    // pass is cancelled, and the stream carries on with the raw pictures.
    let Ok(camera) = camera_from_pose(
        (inputs.yaw, inputs.pitch, inputs.distance),
        inputs.camera_roll,
        inputs.camera_pan,
    ) else {
        return;
    };
    let Some(guides) = generate_guide_buffers_cancellable_geom_with_index(
        inputs.width,
        inputs.height,
        &camera,
        StoneGeometry {
            planes: &inputs.planes,
            tools: &inputs.tools,
        },
        inputs.n_d,
        cancel,
    ) else {
        return;
    };
    let mut denoiser = AtrousDenoiser::new();
    let (mut avg_color_buf, mut filtered_buf) = (Vec::new(), Vec::new());
    while let Ok(job) = jobs.recv() {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        // Superseded before it started: nothing to denoise, on to the next one.
        if job.abandon.load(Ordering::Relaxed) {
            continue;
        }
        let mut rgba = vec![0u8; inputs.width as usize * inputs.height as usize * 4];
        let finished = denoise_and_tonemap_frame_with_params_into_cancellable(
            FirstHitSnapshot {
                width: inputs.width,
                height: inputs.height,
                current_sample_count: job.samples,
                accum_buffer: &job.sum,
                first_hit_depth: &guides.depth,
                first_hit_normal: &guides.normal,
                first_hit_facet_id: &guides.facet_id,
                first_hit_path_sig: &guides.path_sig,
            },
            &mut DenoiseScratch {
                denoiser: &mut denoiser,
                avg_color_buf: &mut avg_color_buf,
                filtered_buf: &mut filtered_buf,
            },
            &AtrousParams::default(),
            &mut rgba,
            &job.abandon,
        );
        if !finished {
            // Nothing of a cancelled denoise is sent. When the request is over the thread ends;
            // a job that was only superseded leaves the thread for the next one.
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            continue;
        }
        let picture = DisplayPicture {
            generation: job.generation,
            samples: job.samples,
            rgba,
            sum: job.sum,
        };
        if pictures.send(picture).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod abandon_tests;
#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma::{
        optics::raytracer::{Camera, DEFAULT_FOV_DEG},
        renderer::{
            frame_denoise::denoise_and_tonemap_frame, guide_pass::generate_guide_buffers_with_index,
        },
    };
    use std::convert::Infallible;

    /// The frame size of these tests.
    pub(super) const SIZE: (u32, u32) = (12, 9);

    pub(super) fn sum(len: usize, scale: f32) -> Vec<Vec3> {
        (0..len)
            .map(|i| Vec3::new((i % 7) as f32, (i % 5) as f32, (i % 3) as f32) * scale)
            .collect()
    }

    /// The viewer's own pipeline on the same scene: `generate_guide_buffers_with_index` at
    /// the viewer's fov, then `denoise_and_tonemap_frame`.
    fn reference(scene: &SceneState, samples: u32, total: &[Vec3]) -> Vec<u8> {
        let camera = Camera::new(scene.yaw, scene.pitch, scene.distance, DEFAULT_FOV_DEG)
            .expect("the test scene's camera is valid")
            .with_roll(scene.camera_roll)
            .with_pan(scene.camera_pan);
        let guides = generate_guide_buffers_with_index(
            scene.width,
            scene.height,
            &camera,
            &scene.planes,
            scene.material.dispersion.n_d(),
        );
        denoise_and_tonemap_frame(
            FirstHitSnapshot {
                width: scene.width,
                height: scene.height,
                current_sample_count: samples,
                accum_buffer: total,
                first_hit_depth: &guides.depth,
                first_hit_normal: &guides.normal,
                first_hit_facet_id: &guides.facet_id,
                first_hit_path_sig: &guides.path_sig,
            },
            &mut DenoiseScratch {
                denoiser: &mut AtrousDenoiser::new(),
                avg_color_buf: &mut Vec::new(),
                filtered_buf: &mut Vec::new(),
            },
        )
    }

    /// The next picture, once the thread has made it: blocks on the picture channel (no polling,
    /// no sleeping) and then lets one tick, without new samples, take it. A wait that ends
    /// without a picture fails the test at once.
    fn next_picture(
        denoiser: &mut DisplayDenoiser,
        samples: u32,
        total: &[Vec3],
    ) -> DisplayPicture {
        let arrived = denoiser
            .wait(Duration::from_secs(300), &mut || Err("no picture in 300 s"))
            .expect("the denoise thread answers")
            .expect("the thread is alive");
        let update = denoiser.tick_with(Some(arrived), false, samples, total);
        let DisplayUpdate::Picture(picture) = update else {
            panic!("the arrived picture was not handed out");
        };
        picture
    }

    /// At most one denoise in flight: a tick with new samples while one runs submits
    /// nothing but remembers them, and the tick that receives the picture submits the
    /// newest sum. Every picture -- ticks and the final one -- is exactly the viewer's own
    /// pipeline for the sum it was made from.
    #[test]
    fn pictures_match_the_viewers_pipeline_and_never_overlap() {
        let scene = crate::test_support::scene(SIZE.0, SIZE.1);
        let len = (scene.width * scene.height) as usize;
        let (first, second) = (sum(len, 1.0), sum(len, 3.0));
        let mut denoiser = DisplayDenoiser::spawn(&scene);

        assert!(matches!(
            denoiser.tick(true, 2, &first),
            DisplayUpdate::Nothing
        ));
        assert!(denoiser.in_flight, "the first fresh tick submits");
        // Either the first picture is already back (and `second` goes out right away) or
        // the tick is busy and `second` waits for the tick that receives the picture.
        let first_picture = match denoiser.tick(true, 4, &second) {
            DisplayUpdate::Picture(p) => p,
            _ => next_picture(&mut denoiser, 4, &second),
        };
        assert_eq!(first_picture.samples, 2);
        assert_eq!(first_picture.rgba, reference(&scene, 2, &first));
        assert!(denoiser.in_flight, "the remembered newer sum was submitted");
        let second_picture = next_picture(&mut denoiser, 4, &second);
        assert_eq!(second_picture.samples, 4);
        assert_eq!(second_picture.rgba, reference(&scene, 4, &second));

        let final_rgba = denoiser
            .finish(6, &second, Duration::from_millis(50), || {
                Ok::<(), Infallible>(())
            })
            .unwrap()
            .expect("the thread is alive");
        assert_eq!(final_rgba, reference(&scene, 6, &second));
    }

    /// The radiance is traced on the posed stone, so the guides must come from the
    /// posed planes. A request with a stone pose gets exactly the viewer's pipeline run on the
    /// posed scene, and not the picture the as-designed planes would give.
    #[test]
    fn display_guides_follow_the_posed_stone_not_the_designed_one() {
        let mut scene = crate::test_support::scene(24, 18);
        scene.stone_pose = [60.0, 30.0, 10.0];
        let posed = posed_scene(&scene).into_owned();
        let total = sum((scene.width * scene.height) as usize, 1.0);
        let wanted = reference(&posed, 2, &total);
        assert_ne!(
            wanted,
            reference(&scene, 2, &total),
            "the pose must change the guides, or this test proves nothing"
        );

        let mut denoiser = DisplayDenoiser::spawn(&scene);
        assert!(matches!(
            denoiser.tick(true, 2, &total),
            DisplayUpdate::Nothing
        ));
        let picture = next_picture(&mut denoiser, 2, &total);
        assert_eq!(picture.rgba, wanted, "a tick picture uses the posed guides");
        let final_rgba = denoiser
            .finish(2, &total, Duration::from_millis(50), || {
                Ok::<(), Infallible>(())
            })
            .unwrap()
            .expect("the thread is alive");
        assert_eq!(
            final_rgba, wanted,
            "the final picture uses the posed guides"
        );
    }

    /// Without new samples a tick submits nothing.
    #[test]
    fn a_tick_without_new_samples_submits_nothing() {
        let scene = crate::test_support::scene(SIZE.0, SIZE.1);
        let total = sum((scene.width * scene.height) as usize, 1.0);
        let mut denoiser = DisplayDenoiser::spawn(&scene);
        assert!(matches!(
            denoiser.tick(false, 3, &total),
            DisplayUpdate::Nothing
        ));
        assert!(!denoiser.in_flight);
        assert!(matches!(
            denoiser.tick(true, 0, &total),
            DisplayUpdate::Nothing
        ));
        assert!(!denoiser.in_flight, "no picture of zero samples");
    }

    /// A request that ended (its cancel flag is up before the job is handed over) never
    /// yields a picture: the thread exits and the channel disconnects, so the denoiser
    /// reports itself gone. The flag is checked inside the denoise as well (the cancellable
    /// pipeline), so a flag raised while a job runs ends it the same way; only the
    /// "already raised" ordering is deterministic enough to assert.
    #[test]
    fn a_raised_cancel_flag_ends_the_thread_without_a_picture() {
        let scene = crate::test_support::scene(SIZE.0, SIZE.1);
        let total = sum((scene.width * scene.height) as usize, 1.0);
        let mut denoiser = DisplayDenoiser::spawn(&scene);
        denoiser.cancel.store(true, Ordering::Relaxed);
        // `Nothing`, or `Plain` when the thread already left: either way no picture.
        assert!(!matches!(
            denoiser.tick(true, 2, &total),
            DisplayUpdate::Picture(_)
        ));
        // The thread ends without sending: its sender drops, which ends this blocking receive
        // (a picture would come back as `Ok`).
        assert!(
            denoiser.pictures.recv().is_err(),
            "a cancelled request produced a picture"
        );
        assert!(
            !matches!(denoiser.tick(false, 2, &total), DisplayUpdate::Picture(_)),
            "a cancelled request produced a picture"
        );
        assert!(denoiser.gone, "the denoise thread exited");
        assert!(!denoiser.in_flight);
        // The final frame of a cancelled request is the plain tone-map.
        assert_eq!(
            denoiser
                .finish(
                    2,
                    &total,
                    Duration::from_millis(1),
                    || Ok::<(), Infallible>(())
                )
                .unwrap(),
            None
        );
    }

    /// The sum buffer travels with the job and comes back with the picture: the spare is
    /// at least a frame long after the first cycle, and the second cycle reuses the same
    /// allocation instead of copying into a fresh one.
    #[test]
    fn the_sum_buffer_is_recycled_between_jobs() {
        let scene = crate::test_support::scene(SIZE.0, SIZE.1);
        let len = (scene.width * scene.height) as usize;
        let (first, second) = (sum(len, 1.0), sum(len, 3.0));
        let mut denoiser = DisplayDenoiser::spawn(&scene);
        assert!(denoiser.spare_sum.is_none(), "nothing has run yet");

        assert!(matches!(
            denoiser.tick(true, 2, &first),
            DisplayUpdate::Nothing
        ));
        let picture = next_picture(&mut denoiser, 2, &first);
        assert_eq!(picture.rgba, reference(&scene, 2, &first));
        let spare = denoiser
            .spare_sum
            .as_ref()
            .expect("the first job came back");
        assert!(spare.capacity() >= len);
        let allocation = spare.as_ptr();

        assert!(matches!(
            denoiser.tick(true, 4, &second),
            DisplayUpdate::Nothing
        ));
        assert!(
            denoiser.spare_sum.is_none(),
            "the spare went out with the job"
        );
        let picture = next_picture(&mut denoiser, 4, &second);
        assert_eq!(
            picture.rgba,
            reference(&scene, 4, &second),
            "the reused buffer holds the new sum, not the old one"
        );
        let spare = denoiser
            .spare_sum
            .as_ref()
            .expect("the second job came back");
        assert_eq!(spare.as_ptr(), allocation, "the same allocation again");
    }

    /// A denoise thread the system refuses leaves the denoiser gone: fresh samples ask for the
    /// plain tone-map, nothing is submitted or left in flight, and the final frame reports no
    /// denoised picture at once (no wait for a thread that never ran).
    #[test]
    fn a_refused_denoise_thread_sends_plain_frames_and_hangs_nothing() {
        let scene = crate::test_support::scene(SIZE.0, SIZE.1);
        let mut display = DisplayDenoiser::spawn_with(
            &crate::blocks::thread_start::RefusingThreads::always(),
            &scene,
        );
        assert!(display.gone);
        let sum = sum((scene.width * scene.height) as usize, 1.0);
        assert!(matches!(display.tick(true, 4, &sum), DisplayUpdate::Plain));
        assert!(!display.in_flight, "nothing was submitted");
        assert_eq!(
            display
                .finish(4, &sum, Duration::from_millis(1), || Ok::<(), ()>(()))
                .unwrap(),
            None
        );
    }

    #[test]
    fn ray_display_only_uses_plain_frames_without_starting_a_denoiser() {
        let mut scene = crate::test_support::scene(SIZE.0, SIZE.1);
        scene.engine.engine = pleochroma::renderer::engine::RenderEngine::RayTraced;
        let mut display = DisplayDenoiser::spawn(&scene);
        assert!(display.gone);
        let sum = sum((scene.width * scene.height) as usize, 1.0);
        assert!(matches!(display.tick(true, 4, &sum), DisplayUpdate::Plain));
        assert_eq!(
            display
                .finish(4, &sum, Duration::from_millis(1), || Ok::<(), ()>(()))
                .unwrap(),
            None
        );
    }
}
