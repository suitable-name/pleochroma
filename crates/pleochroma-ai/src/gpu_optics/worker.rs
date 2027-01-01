//! One persistent CUDA owner with a bounded cross-candidate microbatch queue.
use super::{
    OpticalDiagnostics, OpticalError, ScoredOptics,
    collection::{self, Request},
    diagnostics::Counters,
    fan::{FanGeometry, StoneExtent},
    runtime::CudaState,
    submission::OpticalWork,
};
use pleochroma::{
    color::metrics::FinishedStone,
    geometry::{
        GpuFacetPlane,
        tool::{StoneGeometry, ToolPrimitive},
    },
    optics::{
        materials::GemMaterial,
        raytracer::{FacetFinish, LightingPreset},
    },
};
use pleochroma_cut_core::optimize::ObjectiveFidelity;
use std::{
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    time::{Duration, Instant},
};

pub(super) struct Candidate {
    pub planes: Vec<GpuFacetPlane>,
    pub tools: Vec<ToolPrimitive>,
    pub finishes: Vec<FacetFinish>,
    pub material: GemMaterial,
    pub fidelity: ObjectiveFidelity,
    pub preset: LightingPreset,
    pub cancel: Arc<AtomicBool>,
    pub scope: Option<Arc<AtomicBool>>,
    pub fan: FanGeometry,
    admitted: Instant,
    reply: SyncSender<Result<ScoredOptics, OpticalError>>,
}
impl Candidate {
    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
            || self
                .scope
                .as_ref()
                .is_some_and(|scope| scope.load(Ordering::Relaxed))
    }

    pub fn stone(&self) -> FinishedStone<'_> {
        FinishedStone::new(
            StoneGeometry {
                planes: &self.planes,
                tools: &self.tools,
            },
            &self.finishes,
        )
    }
}

pub(super) struct Worker {
    sender: Option<SyncSender<Candidate>>,
    counters: Arc<Counters>,
    handle: Option<std::thread::JoinHandle<()>>,
}
impl Worker {
    pub fn new(device_ordinal: usize, max_poses: usize) -> Result<Self, OpticalError> {
        let coalesce_setting = std::env::var("PLEOCHROMA_AI_OPTICS_COALESCE_US").ok();
        let counters = Arc::new(Counters {
            coalesce_window_micros: collection::coalesce_micros(coalesce_setting.as_deref()),
            ..Counters::default()
        });
        let state = CudaState::new(device_ordinal, max_poses, Arc::clone(&counters))?;
        let queue_capacity = counters.capacity.get().map_or(16, |c| c.queue_capacity);
        let (sender, receiver) = mpsc::sync_channel(queue_capacity);
        let owner_counters = Arc::clone(&counters);
        let handle = std::thread::Builder::new()
            .name(format!("ai-optics-cuda-{device_ordinal}"))
            .spawn(move || {
                let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    run(state, &receiver, &owner_counters)
                }));
                if let Err(payload) = outcome {
                    let reason = payload
                        .downcast_ref::<String>()
                        .cloned()
                        .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_owned()))
                        .unwrap_or_else(|| "unknown panic".into());
                    owner_counters.fail(format!("native CUDA optical worker panicked: {reason}"));
                }
                if let Some(reason) = owner_counters.error() {
                    for request in receiver.try_iter() {
                        let _ = request
                            .reply
                            .send(Err(OpticalError::Runtime(reason.clone())));
                    }
                }
                owner_counters.active.store(0, Ordering::Relaxed);
                owner_counters.queued.store(0, Ordering::Relaxed);
            })
            .map_err(|e| OpticalError::Unavailable(format!("CUDA optical worker: {e}")))?;
        Ok(Self {
            sender: Some(sender),
            counters,
            handle: Some(handle),
        })
    }

    pub fn diagnostics(&self) -> OpticalDiagnostics {
        self.counters.snapshot()
    }

    fn disconnected(&self) -> OpticalError {
        OpticalError::Runtime(
            self.counters
                .error()
                .unwrap_or_else(|| "CUDA optical worker disconnected".into()),
        )
    }

    pub fn prepare(
        &self,
        stone: FinishedStone<'_>,
        material: &GemMaterial,
        fidelity: ObjectiveFidelity,
        preset: LightingPreset,
        extent: Option<StoneExtent>,
    ) -> Result<OpticalWork, OpticalError> {
        if let Some(reason) = self.counters.error() {
            return Err(OpticalError::Runtime(reason));
        }
        let geometry = stone.geometry();
        let fan = extent.map_or_else(
            || FanGeometry::for_planes(geometry.planes),
            FanGeometry::from_extent,
        );
        if !fan.is_finite() {
            return Err(OpticalError::InvalidInput(
                "unrepresentable optical fan extent".into(),
            ));
        }
        super::prepare::validate_packed_material(material, fan)?;
        let (reply, receive) = mpsc::sync_channel(1);
        let cancel = Arc::new(AtomicBool::new(false));
        let mut work = OpticalWork::new(
            receive,
            Arc::clone(&cancel),
            Arc::clone(&self.counters.error),
        );
        work.request = Some(Candidate {
            planes: geometry.planes.to_vec(),
            tools: geometry.tools.to_vec(),
            finishes: stone
                .finishes()
                .iter()
                .take(geometry.planes.len() + geometry.tools.len())
                .copied()
                .collect(),
            material: material.clone(),
            fidelity,
            preset,
            cancel,
            scope: None,
            reply,
            fan,
            admitted: Instant::now(),
        });
        Ok(work)
    }

    pub fn try_submit(&self, work: &mut OpticalWork) -> Result<bool, OpticalError> {
        let Some(candidate) = work.request.as_ref() else {
            return Ok(true);
        };
        let sender = self.sender.as_ref().ok_or_else(|| self.disconnected())?;
        // Serialize admission with the first fatal error. Once failure is latched,
        // queue draining can reply to all admitted requests without a late arrival.
        let error = self
            .counters
            .error
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(reason) = error.as_ref() {
            return Err(OpticalError::Runtime(reason.clone()));
        }
        if candidate.is_cancelled() {
            return Err(OpticalError::Cancelled);
        }
        self.counters.queued.fetch_add(1, Ordering::Relaxed);
        let admitted = super::submission::try_admit(sender, &mut work.request);
        drop(error);
        match admitted {
            Ok(true) => Ok(true),
            Ok(false) => {
                self.counters.dequeue(1);
                Ok(false)
            }
            Err(_) => {
                self.counters.dequeue(1);
                Err(self.disconnected())
            }
        }
    }

    pub fn evaluate(
        &self,
        stone: FinishedStone<'_>,
        material: &GemMaterial,
        fidelity: ObjectiveFidelity,
        preset: LightingPreset,
        cancel: &AtomicBool,
        extent: Option<StoneExtent>,
    ) -> Result<ScoredOptics, OpticalError> {
        if cancel.load(Ordering::Relaxed) {
            return Err(OpticalError::Cancelled);
        }
        let mut work = self.prepare(stone, material, fidelity, preset, extent)?;
        loop {
            if cancel.load(Ordering::Relaxed) {
                work.cancel();
                return Err(OpticalError::Cancelled);
            }
            if self.try_submit(&mut work)? && work.poll() {
                return work.complete();
            }
            // Only the explicitly synchronous compatibility API waits. Training keeps
            // the owned ticket in its coordinator and releases the CPU worker instead.
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        // Closing the sole sender makes the owner stop after in-flight requests. Join
        // before releasing the run so no CUDA allocations or worker survive shutdown.
        drop(self.sender.take());
        if let Some(handle) = self.handle.take() {
            if handle.join().is_err() {
                self.counters
                    .fail("native CUDA optical owner failed during shutdown".into());
            }
        }
    }
}

fn run(mut state: CudaState, receiver: &Receiver<Candidate>, counters: &Counters) {
    let fast_candidates = counters
        .capacity
        .get()
        .map_or(16, |c| c.max_fast_candidates);
    let mut pending = VecDeque::new();
    loop {
        let first = match pending.pop_front().or_else(|| receiver.recv().ok()) {
            Some(first) => first,
            None => return,
        };
        if first.is_cancelled() {
            counters.dequeue(1);
            counters.completed.fetch_add(1, Ordering::Relaxed);
            let _ = first.reply.send(Err(OpticalError::Cancelled));
            continue;
        }
        if matches!(first.fidelity, ObjectiveFidelity::Full) {
            if evaluate_full(&mut state, first, counters) {
                reply_to_abandoned(receiver, pending, counters);
                return;
            }
            continue;
        }
        let batch = collect_fast_batch(
            first,
            receiver,
            &mut pending,
            fast_candidates,
            counters.coalesce_window_micros,
            counters,
        );
        if evaluate_fast(&mut state, batch, counters) {
            reply_to_abandoned(receiver, pending, counters);
            return;
        }
    }
}

fn reply_to_abandoned(
    receiver: &Receiver<Candidate>,
    pending: VecDeque<Candidate>,
    counters: &Counters,
) {
    let reason = counters
        .error()
        .unwrap_or_else(|| "native CUDA optical worker stopped".into());
    for candidate in pending.into_iter().chain(receiver.try_iter()) {
        counters.dequeue(1);
        counters.completed.fetch_add(1, Ordering::Relaxed);
        let error = if candidate.is_cancelled() {
            OpticalError::Cancelled
        } else {
            OpticalError::Runtime(reason.clone())
        };
        let _ = candidate.reply.send(Err(error));
    }
}

fn evaluate_fast(state: &mut CudaState, batch: Vec<Candidate>, counters: &Counters) -> bool {
    counters.dequeue(batch.len());
    let batch: Vec<_> = batch
        .into_iter()
        .filter_map(|candidate| {
            if candidate.is_cancelled() {
                counters.completed.fetch_add(1, Ordering::Relaxed);
                let _ = candidate.reply.send(Err(OpticalError::Cancelled));
                None
            } else {
                Some(candidate)
            }
        })
        .collect();
    if batch.is_empty() {
        return false;
    }
    counters.active.store(batch.len(), Ordering::Relaxed);
    counters.batches.fetch_add(1, Ordering::Relaxed);
    counters
        .batch_candidates
        .fetch_add(batch.len() as u64, Ordering::Relaxed);
    counters.max_batch.fetch_max(batch.len(), Ordering::Relaxed);
    let service_start = Instant::now();
    let result = state.evaluate_fast_batch(&batch);
    counters.service_micros.fetch_add(
        u64::try_from(service_start.elapsed().as_micros()).unwrap_or(u64::MAX),
        Ordering::Relaxed,
    );
    counters
        .completed
        .fetch_add(batch.len() as u64, Ordering::Relaxed);
    counters.active.store(0, Ordering::Relaxed);
    match result {
        Ok(results) => {
            if results.len() != batch.len() {
                let error = OpticalError::Runtime(
                    "CUDA optical batch returned a mismatched request count".into(),
                );
                counters.fail(error.to_string());
                for candidate in batch {
                    let _ = candidate.reply.send(Err(error.clone()));
                }
                return true;
            }
            for (candidate, score) in batch.into_iter().zip(results) {
                let result = if candidate.is_cancelled() {
                    Err(OpticalError::Cancelled)
                } else {
                    Ok(score)
                };
                let _ = candidate.reply.send(result);
            }
        }
        Err(error) => {
            let fatal = error.is_service_failure();
            if fatal {
                counters.fail(error.to_string());
            }
            for candidate in batch {
                let _ = candidate.reply.send(Err(error.clone()));
            }
            return fatal;
        }
    }

    false
}

/// Collect a bounded Fast batch, preserving the next live Full request for the next iteration.
fn collect_fast_batch(
    first: Candidate,
    receiver: &Receiver<Candidate>,
    pending: &mut VecDeque<Candidate>,
    fast_candidates: usize,
    coalesce_us: u64,
    counters: &Counters,
) -> Vec<Candidate> {
    let (batch, timing) = collection::collect_fast(
        first,
        pending,
        fast_candidates,
        Duration::from_micros(coalesce_us),
        Instant::now,
        |timeout| collection::receive(receiver, timeout),
        |candidate| {
            if candidate.is_cancelled() {
                counters.dequeue(1);
                counters.completed.fetch_add(1, Ordering::Relaxed);
                let _ = candidate.reply.send(Err(OpticalError::Cancelled));
                Request::Cancelled
            } else if matches!(candidate.fidelity, ObjectiveFidelity::Fast) {
                Request::Fast(candidate)
            } else {
                Request::Full(candidate)
            }
        },
    );
    let micros = |duration: Duration| u64::try_from(duration.as_micros()).unwrap_or(u64::MAX);
    counters
        .collection_micros
        .fetch_add(micros(timing.elapsed), Ordering::Relaxed);
    counters
        .coalesce_wait_micros
        .fetch_add(micros(timing.waited), Ordering::Relaxed);
    counters
        .coalesce_overshoot_micros
        .fetch_add(micros(timing.overshoot), Ordering::Relaxed);
    let service_ready = Instant::now();
    for candidate in &batch {
        counters.queue_micros.fetch_add(
            u64::try_from(service_ready.duration_since(candidate.admitted).as_micros())
                .unwrap_or(u64::MAX),
            Ordering::Relaxed,
        );
    }
    batch
}

fn evaluate_full(state: &mut CudaState, request: Candidate, counters: &Counters) -> bool {
    counters.queue_micros.fetch_add(
        u64::try_from(request.admitted.elapsed().as_micros()).unwrap_or(u64::MAX),
        Ordering::Relaxed,
    );
    counters.dequeue(1);
    counters.active.store(1, Ordering::Relaxed);
    let start = Instant::now();
    let result = state.evaluate(
        request.stone(),
        &request.material,
        request.fidelity,
        request.preset,
        &|| request.is_cancelled(),
        request.fan,
    );
    counters.service_micros.fetch_add(
        u64::try_from(start.elapsed().as_micros()).unwrap_or(u64::MAX),
        Ordering::Relaxed,
    );
    counters.completed.fetch_add(1, Ordering::Relaxed);
    counters.active.store(0, Ordering::Relaxed);
    let fatal = result
        .as_ref()
        .err()
        .filter(|error| error.is_service_failure());
    if let Some(error) = fatal {
        counters.fail(error.to_string());
    }
    let fatal = fatal.is_some();
    let _ = request.reply.send(result);
    fatal
}

#[cfg(test)]
#[path = "worker_batch_tests.rs"]
mod batch_tests;
#[cfg(test)]
#[path = "worker_submission_tests.rs"]
mod submission_tests;
