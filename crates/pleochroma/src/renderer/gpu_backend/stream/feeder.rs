//! The feeder loop of a stream: one thread that takes pictures from the input queue, keeps the
//! chunk ring full and reports each picture in submission order.
//!
//! The loop is generic over a [`Stepper`], the few renderer operations it needs, so its plumbing
//! (ordering, cancel, device loss, the ring barrier, backpressure) is tested without a GPU against
//! a fake stepper. The real stepper (`engine`) runs the calls on the shared renderer.
//!
//! # Book-keeping
//!
//! Every accepted picture owns a `Slot` in submission order; it holds the picture's scratch sum and
//! stays until its verdict is known and every earlier slot has been reported, which keeps the
//! outcomes in submission order even when a later picture is declined first. A queued chunk
//! (`Pend`) names its slot by sequence number. The queue holds at most `ring - 1` chunks between
//! dispatches, so the slot `global_chunk % ring` of the next chunk is never one a queued chunk
//! still uses.

use std::{
    any::Any,
    collections::VecDeque,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc,
        atomic::Ordering,
        mpsc::{Receiver, RecvTimeoutError, Sender},
    },
    thread,
    time::{Duration, Instant},
};

use glam::Vec3;

use super::{StreamItem, StreamOutcome, StreamShared};
use crate::renderer::gpu_backend::turnstile::CHUNKS_PER_TURN;

/// How long the feeder waits for the next picture while chunks are queued before it reads one
/// back: short, so the GPU keeps its queue and the results still come out when input is slow.
const BUSY_POLL: Duration = Duration::from_millis(2);
/// How long the feeder sleeps on an empty input queue before it looks at the shutdown flag.
const IDLE_POLL: Duration = Duration::from_millis(50);
/// How often the feeder logs its counters.
const LOG_EVERY: Duration = Duration::from_secs(5);
/// How long a dying feeder waits for a submitter that is between counting and sending.
const SWEEP_PATIENCE: Duration = Duration::from_secs(2);

/// The per-slot sizes `(pixels, tuples)` a picture needs the ring to hold.
pub(super) type RingNeed = (usize, usize);

/// Why a stepper call failed, and so what the feeder does about it.
#[derive(Debug)]
pub(super) enum Fault {
    /// This picture cannot be traced (an unsupported scene, too many samples): it is declined and
    /// the stream goes on.
    Picture(&'static str),
    /// The device rejected the work and dropped the readback slots: every open picture is
    /// declined, the stream goes on.
    Rejected(&'static str),
    /// The device is lost, timed out or poisoned: every picture fails and the stream ends.
    Lost(String),
}

impl Fault {
    /// A per-picture fault in a call that is not a bind is the device rejecting the work.
    pub(super) fn or_reject(self) -> Self {
        match self {
            Self::Picture(reason) => Self::Rejected(reason),
            other => other,
        }
    }
}

/// The renderer operations the feeder needs.
pub(super) trait Stepper {
    /// A queued chunk, read back later.
    type Chunk;
    /// Where a picture's chunk sequence stands; survives a re-bind after the turn was given up.
    type Cursor: Default;
    /// One picture bound for dispatch; valid until the turn is given up.
    type Bound<'p>;

    /// The ring depth R.
    fn ring(&self) -> usize;
    /// A zeroed scratch sum of `len` pixels.
    fn scratch(&self, len: usize) -> Vec<Vec3>;
    /// Takes back a scratch sum that is not handed to the caller.
    fn recycle(&self, buffer: Vec<Vec3>);
    /// Takes the renderer turn unless it is held.
    fn acquire(&mut self) -> Result<(), Fault>;
    /// Gives the renderer turn up (nothing may be queued).
    fn release(&mut self);
    /// Whether another request waits for the renderer.
    fn yield_wanted(&self) -> bool;
    /// What the ring must grow to for a picture of `pixels` at `spp`, `None` when it holds it.
    fn ring_check(&mut self, pixels: usize, spp: u32) -> Result<Option<RingNeed>, Fault>;
    /// Grows every ring slot to `need`; nothing is queued.
    fn grow_ring(&mut self, need: RingNeed) -> Result<(), Fault>;
    /// Binds `item`'s picture and runs `f` while the binding is valid.
    fn with_bound<R>(
        &mut self,
        item: &StreamItem,
        f: impl for<'p> FnOnce(&mut Self, &mut Self::Bound<'p>) -> R,
    ) -> Result<R, Fault>;
    /// Queues the next chunk of the bound picture into slot `global_chunk % ring`; the flag is
    /// `true` for the picture's last chunk.
    fn dispatch(
        &mut self,
        bound: &mut Self::Bound<'_>,
        cursor: &mut Self::Cursor,
        global_chunk: usize,
    ) -> Result<(Self::Chunk, bool), Fault>;
    /// Reads `chunk` back, adding it into `accum` when that is `Some` (`None` waits and drops it).
    fn drain(
        &mut self,
        chunk: &Self::Chunk,
        spp: u32,
        accum: Option<&mut [Vec3]>,
    ) -> Result<(), Fault>;
}

/// What a picture's chunk loop ended with.
enum Flow {
    /// Every chunk is queued.
    Finished,
    /// The picture's cancel flag fired before the last chunk was queued.
    Cancelled,
    /// Another request waits: read everything back and give the turn up.
    Yield,
}

/// How a picture ended, until it is reported.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Verdict {
    Done,
    Declined(&'static str),
    Cancelled,
    Lost,
}

/// One accepted picture, from acceptance to its report.
struct Slot {
    id: u64,
    accum: Vec<Vec3>,
    verdict: Option<Verdict>,
}

/// One chunk queued but not yet read back.
struct Pend<C> {
    chunk: C,
    seq: u64,
    spp: u32,
    /// Draining it completes its picture.
    last: bool,
    /// Its picture was cancelled or declined: wait for it, do not sum it.
    discard: bool,
}

/// Whether `item`'s own cancel flag is set.
fn is_cancelled(item: &StreamItem) -> bool {
    item.cancel
        .as_ref()
        .is_some_and(|flag| flag.load(Ordering::Relaxed))
}

/// The state of one feeder thread.
pub(super) struct Feeder<S: Stepper> {
    rx: Receiver<StreamItem>,
    tx: Sender<StreamOutcome>,
    shared: Arc<StreamShared>,
    open: VecDeque<Slot>,
    /// Sequence number of `open`'s front.
    first_seq: u64,
    pending: VecDeque<Pend<S::Chunk>>,
    global_chunk: usize,
    chunks_this_turn: usize,
    last_log: Instant,
}

impl<S: Stepper> Feeder<S> {
    pub(super) fn new(
        rx: Receiver<StreamItem>,
        tx: Sender<StreamOutcome>,
        shared: Arc<StreamShared>,
    ) -> Self {
        Self {
            rx,
            tx,
            shared,
            open: VecDeque::new(),
            first_seq: 0,
            pending: VecDeque::new(),
            global_chunk: 0,
            chunks_this_turn: 0,
            last_log: Instant::now(),
        }
    }

    /// Runs until the stream is closed or the device is lost; `Some(why)` for a loss.
    ///
    /// `hint` sizes the ring before the first picture.
    pub(super) fn run(&mut self, step: &mut S, hint: Option<(u32, u32, u32)>) -> Option<String> {
        if let Err(fault) = Self::start(step, hint)
            && let Some(why) = self.absorb(step, fault)
        {
            return Some(why);
        }
        loop {
            let result = match self.next_item(step) {
                Ok(Some(item)) => self.handle_item(step, &item),
                Ok(None) => return None,
                Err(fault) => Err(fault),
            };
            if let Err(fault) = result
                && let Some(why) = self.absorb(step, fault)
            {
                return Some(why);
            }
        }
    }

    /// Ends the stream: reads back what is queued (unless the device is lost), reports every
    /// open picture, and turns away everything still in the input queue.
    pub(super) fn finish(&mut self, step: &mut S, mut lost: Option<String>) {
        if lost.is_none()
            && let Err(fault) = self.drain_all(step)
        {
            lost = self.absorb(step, fault);
        }
        if lost.is_some() {
            self.fail_open(step, Verdict::Lost);
        }
        self.flush(step);
        step.release();
        self.shared.dead.store(true, Ordering::SeqCst);
        sweep_queue(&self.rx, &self.tx, &self.shared, lost.is_some());
    }

    /// Takes the turn once and sizes the ring from the hint.
    fn start(step: &mut S, hint: Option<(u32, u32, u32)>) -> Result<(), Fault> {
        step.acquire()?;
        let sized = match hint {
            Some((width, height, spp)) => {
                let pixels = width as usize * height as usize;
                match step.ring_check(pixels, spp) {
                    Ok(Some(need)) => step.grow_ring(need),
                    Ok(None) => Ok(()),
                    Err(fault) => Err(fault),
                }
            }
            None => Ok(()),
        };
        step.release();
        sized
    }

    /// The next picture to work on, or `None` when the stream is closed.
    ///
    /// While chunks are queued it polls briefly, then reads the oldest back; with nothing queued it
    /// gives the renderer turn up and sleeps until a picture arrives.
    fn next_item(&mut self, step: &mut S) -> Result<Option<StreamItem>, Fault> {
        loop {
            self.log_if_due(step.ring());
            let shutdown = self.shared.shutdown.load(Ordering::SeqCst);
            if self.pending.is_empty() {
                self.flush(step);
                step.release();
                self.chunks_this_turn = 0;
                let started = Instant::now();
                let received = self.rx.recv_timeout(IDLE_POLL);
                let waited = u64::try_from(started.elapsed().as_nanos()).unwrap_or(u64::MAX);
                self.shared.wait_ns.fetch_add(waited, Ordering::Relaxed);
                match received {
                    Ok(item) => return Ok(Some(self.took(item))),
                    Err(RecvTimeoutError::Timeout) if !shutdown => {}
                    Err(_) => return Ok(None),
                }
            } else {
                match self.rx.recv_timeout(BUSY_POLL) {
                    Ok(item) => return Ok(Some(self.took(item))),
                    Err(RecvTimeoutError::Timeout) if !shutdown => {
                        if step.yield_wanted() {
                            self.drain_all(step)?;
                        } else {
                            self.drain_oldest(step)?;
                        }
                    }
                    Err(_) => return Ok(None),
                }
            }
        }
    }

    /// Counts `item` as taken out of the input queue.
    fn took(&self, item: StreamItem) -> StreamItem {
        self.shared.taken.fetch_add(1, Ordering::SeqCst);
        item
    }

    /// Cancels `item` when the stream is shutting down, traces it otherwise.
    fn handle_item(&mut self, step: &mut S, item: &StreamItem) -> Result<(), Fault> {
        if self.shared.shutdown.load(Ordering::SeqCst) {
            let seq = self.open_slot(item.id);
            self.finish_item(step, seq, Verdict::Cancelled);
            return Ok(());
        }
        self.process(step, item)
    }

    /// Traces one picture: cancel check, ring barrier, then its chunks.
    fn process(&mut self, step: &mut S, item: &StreamItem) -> Result<(), Fault> {
        let seq = self.open_slot(item.id);
        if is_cancelled(item) {
            self.finish_item(step, seq, Verdict::Cancelled);
            return Ok(());
        }
        let pixels = item.picture.num_pixels();
        self.fill_slot(seq, step.scratch(pixels));
        if pixels == 0 || item.samples == 0 {
            self.finish_item(step, seq, Verdict::Done);
            return Ok(());
        }
        step.acquire()?;
        self.ring_barrier(step, pixels, item.samples)?;
        self.dispatch_item(step, item, seq)
    }

    /// Grows the ring when the picture needs more than it holds. Every queued chunk is read back
    /// first, since a slot buffer must not be replaced while a chunk still uses it.
    fn ring_barrier(&mut self, step: &mut S, pixels: usize, spp: u32) -> Result<(), Fault> {
        let Some(need) = step.ring_check(pixels, spp)? else {
            return Ok(());
        };
        if !self.pending.is_empty() {
            self.shared.ring_barriers.fetch_add(1, Ordering::Relaxed);
            self.drain_all(step)?;
        }
        step.grow_ring(need)
    }

    /// Queues every chunk of the picture, binding it again after each turn it gave up.
    fn dispatch_item(&mut self, step: &mut S, item: &StreamItem, seq: u64) -> Result<(), Fault> {
        let mut cursor = S::Cursor::default();
        loop {
            let ran = step.with_bound(item, |me, bound| {
                self.run_chunks(me, bound, item, seq, &mut cursor)
            });
            let flow = match ran {
                Ok(Ok(flow)) => flow,
                Err(Fault::Picture(reason)) => {
                    self.finish_item(step, seq, Verdict::Declined(reason));
                    return Ok(());
                }
                Ok(Err(fault)) | Err(fault) => return Err(fault),
            };
            match flow {
                Flow::Finished => return Ok(()),
                Flow::Cancelled => {
                    self.finish_item(step, seq, Verdict::Cancelled);
                    return Ok(());
                }
                Flow::Yield => {
                    self.drain_all(step)?;
                    step.release();
                    step.acquire()?;
                }
            }
        }
    }

    /// The chunk loop of one binding: queue a chunk, read the oldest back once the ring is full.
    fn run_chunks(
        &mut self,
        step: &mut S,
        bound: &mut S::Bound<'_>,
        item: &StreamItem,
        seq: u64,
        cursor: &mut S::Cursor,
    ) -> Result<Flow, Fault> {
        loop {
            if is_cancelled(item) {
                return Ok(Flow::Cancelled);
            }
            let (chunk, last) = step.dispatch(bound, cursor, self.global_chunk)?;
            self.pending.push_back(Pend {
                chunk,
                seq,
                spp: item.samples,
                last,
                discard: false,
            });
            self.global_chunk += 1;
            self.chunks_this_turn += 1;
            self.shared.chunks.fetch_add(1, Ordering::Relaxed);
            while self.pending.len() >= step.ring() {
                self.drain_oldest(step)?;
            }
            if last {
                return Ok(Flow::Finished);
            }
            if self.chunks_this_turn >= CHUNKS_PER_TURN {
                self.chunks_this_turn = 0;
                if step.yield_wanted() {
                    return Ok(Flow::Yield);
                }
            }
        }
    }

    /// Reads the oldest queued chunk back into its picture's sum.
    fn drain_oldest(&mut self, step: &mut S) -> Result<(), Fault> {
        let Some(pend) = self.pending.pop_front() else {
            return Ok(());
        };
        let accum = match (pend.discard, self.index_of(pend.seq)) {
            (false, Some(index)) => self
                .open
                .get_mut(index)
                .map(|slot| slot.accum.as_mut_slice()),
            _ => None,
        };
        step.drain(&pend.chunk, pend.spp, accum)?;
        if pend.last && !pend.discard {
            self.resolve(pend.seq, Verdict::Done);
        }
        self.flush(step);
        Ok(())
    }

    /// Reads every queued chunk back.
    fn drain_all(&mut self, step: &mut S) -> Result<(), Fault> {
        while !self.pending.is_empty() {
            self.drain_oldest(step)?;
        }
        Ok(())
    }

    /// Acts on a fault; `Some(why)` when the stream cannot go on.
    fn absorb(&mut self, step: &S, fault: Fault) -> Option<String> {
        match fault {
            Fault::Picture(reason) | Fault::Rejected(reason) => {
                self.fail_open(step, Verdict::Declined(reason));
                None
            }
            Fault::Lost(why) => {
                self.fail_open(step, Verdict::Lost);
                Some(why)
            }
        }
    }

    /// Gives every picture without a verdict `verdict` and forgets the queued chunks (their
    /// readback slots are gone with the failure).
    fn fail_open(&mut self, step: &S, verdict: Verdict) {
        self.pending.clear();
        for slot in &mut self.open {
            if slot.verdict.is_none() {
                slot.verdict = Some(verdict);
            }
        }
        self.flush(step);
    }

    /// Opens a slot for a picture and returns its sequence number.
    fn open_slot(&mut self, id: u64) -> u64 {
        let seq = self.first_seq + u64::try_from(self.open.len()).unwrap_or(u64::MAX);
        self.open.push_back(Slot {
            id,
            accum: Vec::new(),
            verdict: None,
        });
        seq
    }

    /// Gives slot `seq` its scratch sum.
    fn fill_slot(&mut self, seq: u64, accum: Vec<Vec3>) {
        if let Some(index) = self.index_of(seq)
            && let Some(slot) = self.open.get_mut(index)
        {
            slot.accum = accum;
        }
    }

    /// The place of sequence number `seq` in `open`, `None` once it was reported.
    fn index_of(&self, seq: u64) -> Option<usize> {
        usize::try_from(seq.checked_sub(self.first_seq)?).ok()
    }

    /// Records how slot `seq` ended.
    fn resolve(&mut self, seq: u64, verdict: Verdict) {
        if let Some(index) = self.index_of(seq)
            && let Some(slot) = self.open.get_mut(index)
        {
            slot.verdict = Some(verdict);
        }
    }

    /// Ends a picture without its sum: its queued chunks are waited on but not summed.
    fn finish_item(&mut self, step: &S, seq: u64, verdict: Verdict) {
        if verdict != Verdict::Done {
            for pend in &mut self.pending {
                if pend.seq == seq {
                    pend.discard = true;
                }
            }
        }
        self.resolve(seq, verdict);
        self.flush(step);
    }

    /// Reports the pictures at the front of `open` that have a verdict.
    fn flush(&mut self, step: &S) {
        while self.open.front().is_some_and(|slot| slot.verdict.is_some()) {
            let Some(slot) = self.open.pop_front() else {
                break;
            };
            self.first_seq += 1;
            let Slot { id, accum, verdict } = slot;
            let outcome = match verdict {
                Some(Verdict::Done) => {
                    self.shared.pictures.fetch_add(1, Ordering::Relaxed);
                    StreamOutcome::Done { id, accum }
                }
                Some(Verdict::Declined(reason)) => {
                    step.recycle(accum);
                    StreamOutcome::Declined { id, reason }
                }
                Some(Verdict::Cancelled) => {
                    step.recycle(accum);
                    StreamOutcome::Cancelled { id }
                }
                Some(Verdict::Lost) | None => {
                    step.recycle(accum);
                    StreamOutcome::DeviceLost { id }
                }
            };
            // A dropped receiver means nobody wants the outcomes any more.
            let _ = self.tx.send(outcome);
        }
    }

    /// Logs the counters every [`LOG_EVERY`].
    fn log_if_due(&mut self, ring: usize) {
        if self.last_log.elapsed() < LOG_EVERY {
            return;
        }
        self.last_log = Instant::now();
        let stats = self.shared.snapshot();
        let total = stats.busy_ns.saturating_add(stats.wait_ns).max(1);
        tracing::debug!(
            target: "pleochroma_cut::render_bench",
            pictures = stats.pictures,
            chunks = stats.chunks,
            queue_len = self.shared.queue_len(),
            ring,
            busy_percent = stats.busy_ns.saturating_mul(100) / total,
            ring_barriers = stats.ring_barriers,
            "GPU stream"
        );
    }
}

/// Turns away every picture still in the input queue, and every one a submitter is about to
/// queue: `DeviceLost` after a loss, `Cancelled` after a close.
///
/// The submitters count before they send and look at `dead` after counting, so once `dead` is set
/// this waits until every counted picture was taken (or its submitter backed out).
pub(super) fn sweep_queue(
    rx: &Receiver<StreamItem>,
    tx: &Sender<StreamOutcome>,
    shared: &StreamShared,
    lost: bool,
) {
    shared.dead.store(true, Ordering::SeqCst);
    let deadline = Instant::now() + SWEEP_PATIENCE;
    loop {
        while let Ok(item) = rx.try_recv() {
            shared.taken.fetch_add(1, Ordering::SeqCst);
            let id = item.id;
            drop(item);
            let _ = tx.send(if lost {
                StreamOutcome::DeviceLost { id }
            } else {
                StreamOutcome::Cancelled { id }
            });
        }
        let taken = shared.taken.load(Ordering::SeqCst);
        let settled = taken >= shared.submitted.load(Ordering::SeqCst);
        if settled || Instant::now() >= deadline {
            return;
        }
        thread::sleep(Duration::from_micros(200));
    }
}

/// Runs one stream on `step` until it ends, then closes it down.
///
/// A panic of the feeder is caught here: every picture is reported as lost, and the panic text is
/// returned so the caller can mark the backend lost.
pub(super) fn run_stream<S: Stepper>(
    mut step: S,
    hint: Option<(u32, u32, u32)>,
    rx: Receiver<StreamItem>,
    tx: Sender<StreamOutcome>,
    shared: Arc<StreamShared>,
) -> Option<String> {
    let mut feeder = Feeder::new(rx, tx, shared);
    let ran = catch_unwind(AssertUnwindSafe(|| feeder.run(&mut step, hint)));
    let (lost, panicked) = match ran {
        Ok(lost) => (lost, None),
        Err(payload) => {
            let message = panic_message(payload.as_ref());
            tracing::error!("the GPU stream feeder panicked: {message}");
            (
                Some(format!("the GPU stream feeder panicked: {message}")),
                Some(message),
            )
        }
    };
    feeder.finish(&mut step, lost);
    panicked
}

/// The text of a panic payload.
fn panic_message(payload: &(dyn Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|text| (*text).to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown panic".to_string())
}
