//! The worker of the diagnostic map: the newest job wins, one retained result. No render or UI
//! lock while tracing.
use super::snapshot::OpticalSnapshot;
use crate::gui::{
    latest_worker::{LatestWorker, Turn},
    thread_start::refusal_sentence,
};
use pleochroma::{
    color::metrics::{
        OpticalImage, OpticalImageError, OpticalImageRequest, evaluate_optical_image_threaded,
    },
    renderer::tonemap::live_cpu_budget,
};
use pleochroma_editor::optical_view::passes::{PASSES, pass_extent};
#[cfg(test)]
use std::{sync::Condvar, time::Duration};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
/// The optional channels of a pass; each costs extra traces, so each is traced only while
/// its layer is on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Channels {
    /// The F/C companion traces of returned rays.
    pub fire: bool,
    /// The five rock cameras of the scintillation layer.
    pub scintillation: bool,
}
#[derive(Clone)]
pub struct Job {
    pub serial: u64,
    pub scene: Arc<OpticalSnapshot>,
    pub width: u32,
    pub height: u32,
    pub channels: Channels,
}
pub struct Completed {
    pub serial: u64,
    /// The map, or why the pass failed.
    pub result: Result<Arc<OpticalImage>, String>,
    pub refined: bool,
}

/// Where a worker leaves its newest answer for the beat of the window.
pub(super) struct Answer<T>(Arc<Slot<T>>);

struct Slot<T> {
    newest: Mutex<Option<T>>,
    #[cfg(test)]
    landed: Condvar,
}

impl<T> Clone for Answer<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T> Default for Answer<T> {
    fn default() -> Self {
        Self(Arc::new(Slot {
            newest: Mutex::new(None),
            #[cfg(test)]
            landed: Condvar::new(),
        }))
    }
}

impl<T> Answer<T> {
    fn lock(&self) -> MutexGuard<'_, Option<T>> {
        self.0.newest.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Leaves `value` in place of what lies there.
    pub(super) fn put(&self, value: T) {
        *self.lock() = Some(value);
        #[cfg(test)]
        self.0.landed.notify_all();
    }

    /// Takes the answer, if one lies there.
    pub(super) fn take(&self) -> Option<T> {
        self.lock().take()
    }

    /// Drops the answer, if one lies there.
    pub(super) fn clear(&self) {
        drop(self.take());
    }

    /// Blocks until an answer lies there, and takes it.
    #[cfg(test)]
    pub(super) fn wait(&self) -> T {
        let (mut newest, _) = self
            .0
            .landed
            .wait_timeout_while(self.lock(), Duration::from_secs(60), |newest| newest.is_none())
            .unwrap_or_else(PoisonError::into_inner);
        newest.take().expect("no answer landed")
    }
}

/// The worker that traces the diagnostic map. Its thread starts with the first job.
pub(super) struct MapWorker {
    worker: LatestWorker<Job>,
    answer: Answer<Completed>,
}

impl MapWorker {
    pub(super) fn new() -> Self {
        Self::with_passes(trace_passes)
    }

    /// A worker whose jobs are run by `passes`.
    fn with_passes(
        passes: impl Fn(&Job, &(dyn Fn() -> bool + Sync), &mut dyn FnMut(Completed)) + Send + 'static,
    ) -> Self {
        let answer = Answer::default();
        let delivered = answer.clone();
        let lost = answer.clone();
        let worker = LatestWorker::new(
            "optical-map",
            |job: &Job| job.serial,
            move |job: Job, turn: &Turn| {
                passes(&job, &|| turn.superseded(), &mut |done| delivered.put(done));
            },
            move |serial, _text: &str| {
                lost.put(Completed {
                    serial,
                    result: Err("the pass stopped because of an internal error".to_owned()),
                    refined: false,
                });
            },
        );
        Self { worker, answer }
    }

    /// Traces `job` in place of what runs or waits.
    ///
    /// # Errors
    ///
    /// The sentence of a refused thread; the next call starts it again.
    pub(super) fn submit(&self, job: Job) -> Result<(), String> {
        self.answer.clear();
        self.worker.submit(job).map(drop).map_err(|refused| {
            refusal_sentence("The diagnostic map could not be traced", &refused.error)
        })
    }

    /// Ends the running job, drops the waiting one and empties the answer.
    pub(super) fn cancel(&self) {
        drop(self.worker.cancel());
        self.answer.clear();
    }

    /// Takes the finished pass, if any.
    pub(super) fn take(&self) -> Option<Completed> {
        self.answer.take()
    }

    /// Puts `completed` where the worker's own answer goes, for the controller's tests.
    #[cfg(test)]
    pub(super) fn hand(&self, completed: Completed) {
        self.answer.put(completed);
    }
}

/// The two passes of one job, each delivered when it is done. Nothing is delivered for a
/// superseded job.
fn trace_passes(
    job: &Job,
    superseded: &(dyn Fn() -> bool + Sync),
    deliver: &mut dyn FnMut(Completed),
) {
    let longest = job.width.max(job.height);
    // The live render's tracer owns `partition().0` threads, so the overlay takes the
    // display share (a quarter of the cores, at least one): it runs beside the render
    // without taking a trace thread, and takes no lease, so it never blocks a CPU pass.
    let threads = live_cpu_budget::partition().1;
    let finishes = job.scene.stone.finishes();
    // A pose that makes no camera fails the job like any other invalid input.
    let Ok(camera) = job.scene.camera() else {
        deliver(Completed {
            serial: job.serial,
            result: Err(OpticalImageError::InvalidInput.to_string()),
            refined: false,
        });
        return;
    };
    for (edge, samples, refined) in PASSES {
        let request = OpticalImageRequest {
            camera: &camera,
            width: pass_extent(job.width, edge, longest),
            height: pass_extent(job.height, edge, longest),
            samples,
            projection_size: Some([job.width, job.height]),
            tile_origin: None,
            geometry: job.scene.geometry(),
            finishes: &finishes,
            material: &job.scene.stone.material,
            environment: job.scene.environment(),
            want_fire: job.channels.fire,
            want_scintillation: job.channels.scintillation,
            pose: Some(job.scene.pose),
        };
        let result = evaluate_optical_image_threaded(&request, threads, superseded);
        if superseded() {
            return;
        }
        let failed = result.is_err();
        deliver(Completed {
            serial: job.serial,
            result: result.map(Arc::new).map_err(|error| error.to_string()),
            refined,
        });
        if failed {
            return;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::render_thread::RenderContext;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc,
    };
    fn job(serial: u64) -> Job {
        let mut ctx = RenderContext::default();
        Job {
            serial,
            scene: Arc::new(OpticalSnapshot::capture(&mut ctx).expect("default scene")),
            width: 16,
            height: 12,
            channels: Channels::default(),
        }
    }
    /// What [`trace_passes`] delivers for `job`; the job counts as superseded once
    /// `stop_after` deliveries are made.
    fn passes(
        job: &Job,
        superseded: &(dyn Fn() -> bool + Sync),
        stop_after: Option<usize>,
    ) -> Vec<Completed> {
        let count = AtomicUsize::new(0);
        let mut delivered = Vec::new();
        trace_passes(
            job,
            &|| superseded() || stop_after.is_some_and(|n| count.load(Ordering::SeqCst) >= n),
            &mut |done| {
                count.fetch_add(1, Ordering::SeqCst);
                delivered.push(done);
            },
        );
        delivered
    }
    /// The serial, the pass and the samples of an answer.
    fn shape(done: &Completed) -> (u64, bool, Option<u32>) {
        (
            done.serial,
            done.refined,
            done.result.as_ref().ok().map(|map| map.samples),
        )
    }
    /// An odd 321 by 163 frame is traced at 128 by 65 (65 is 163 x 128 / 321, rounded) and
    /// refined at 320 by 162.
    #[test]
    fn an_odd_frame_is_traced_at_the_shared_pass_sizes() {
        let mut odd = job(1);
        (odd.width, odd.height) = (321, 163);
        let sizes: Vec<_> = passes(&odd, &|| false, None)
            .into_iter()
            .map(|done| {
                let map = done.result.expect("a map");
                (map.width, map.height, map.samples)
            })
            .collect();
        assert_eq!(sizes, [(128, 65, 1), (320, 162, 4)]);
    }
    #[test]
    fn the_passes_end_with_a_failure_or_a_newer_job() {
        let both: Vec<_> = passes(&job(1), &|| false, None).iter().map(shape).collect();
        assert_eq!(both, [(1, false, Some(1)), (1, true, Some(4))]);

        let mut broken = job(1);
        let mut scene = (*broken.scene).clone();
        scene.pose[2] = f32::NAN;
        broken.scene = Arc::new(scene);
        let failed = passes(&broken, &|| false, None);
        assert_eq!(failed.len(), 1);
        assert!(!failed[0].refined);
        assert_eq!(
            failed[0].result.as_ref().err().map(String::as_str),
            Some("Invalid Input")
        );

        let draft_only: Vec<_> = passes(&job(1), &|| false, Some(1)).iter().map(shape).collect();
        assert_eq!(draft_only, [(1, false, Some(1))]);

        assert!(passes(&job(1), &|| true, None).is_empty());
    }
    #[test]
    fn a_refused_map_worker_says_why_and_the_next_request_is_traced() {
        let worker = MapWorker::new();
        let fault = crate::harness_support::refuse_next_thread("optical-map");
        let text = worker.submit(job(1)).expect_err("the thread is refused");
        assert!(
            text.starts_with(
                "The diagnostic map could not be traced: the worker thread could not be created ("
            ),
            "{text}"
        );
        assert!(fault.reached());
        assert!(worker.take().is_none());
        assert_eq!(worker.submit(job(2)), Ok(()));
        let answered = worker.answer.wait();
        assert_eq!(answered.serial, 2);
        assert!(answered.result.is_ok());
    }
    #[test]
    fn a_panicking_pass_is_a_failed_answer_and_a_cancel_drops_the_job() {
        let worker = MapWorker::with_passes(|_, _, _| panic!("boom"));
        worker.submit(job(7)).expect("the worker starts");
        let failed = worker.answer.wait();
        assert_eq!(failed.serial, 7);
        assert!(!failed.refined);
        assert_eq!(
            failed.result.as_ref().err().map(String::as_str),
            Some("the pass stopped because of an internal error")
        );

        let (running, started) = mpsc::channel();
        let (open, gate) = mpsc::channel::<()>();
        let (told, seen) = mpsc::channel();
        let worker = MapWorker::with_passes(move |_, superseded, _| {
            let _ = running.send(());
            let _ = gate.recv();
            let _ = told.send(superseded());
        });
        worker.submit(job(1)).expect("the worker starts");
        started.recv().expect("the job runs");
        worker.hand(Completed {
            serial: 1,
            result: Err("waiting".to_owned()),
            refined: false,
        });
        worker.cancel();
        assert!(worker.take().is_none());
        open.send(()).expect("the job waits");
        assert_eq!(seen.recv(), Ok(true));
    }
    #[test]
    fn the_scintillation_channel_reaches_the_pass_with_the_scene_pose() {
        let mut scintillating = job(1);
        scintillating.channels.scintillation = true;
        let draft = passes(&scintillating, &|| false, Some(1))
            .pop()
            .expect("the draft");
        let map = draft.result.expect("a pose accompanies the request");
        assert!(map.scint_computed);
        assert!(!map.fire_computed, "channels are independent");
    }
}
