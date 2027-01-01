//! Coordinator job limits.
//!
//! They are a global memory budget for in-flight jobs ([`MemoryBudget`])
//! and the per-viewer limits ([`ViewerQueues`]): one active job that takes joined workers
//! per viewer certificate (live views excepted, see `supersede`), first in first out, and a
//! per-viewer cap on whole-image jobs. [`JobParkedBudget`] is a job's own allowance of
//! chunks parked ahead of its merge frontier.

use pleochroma_dispatch::ParkedBudget;
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    sync::{Arc, Condvar, Mutex},
};

/// Bytes of one full-resolution `Vec3` radiance pixel.
const BYTES_PER_PIXEL: u64 = 12;

/// Full-resolution `Vec3` buffers one coordinator job holds at once regardless of how many lanes it
/// runs: the emitter's pending delta, running total and spare, and the lane pool's merged sum.
///
/// The per-lane buffers ([`FRAME_BUFFERS_PER_LANE`]) and the job's own allowance of chunks parked
/// ahead of the merge frontier ([`parked_bytes`], spent through [`JobParkedBudget`]) come on top.
pub const FRAME_BUFFERS_PER_JOB: u64 = 4;

/// Full-resolution `Vec3` buffers one lane of a job can hold at the same time, counted
/// from the code:
///
/// - a joined worker lane: the reply accumulator of the request in flight
///   (`lanes::chunk::Reply::new`'s `sum`), the running total the chunk's requests fold
///   into (`lanes::JoinedWorkerLane::run_on`'s `total`, which becomes the chunk result);
///   the chunk is forwarded to the emitter at merge time from the merger's own buffer
///   (`producer::SinkLane::chunk_merged`), so no copy is held back;
/// - the coordinator's own lane: the tracer's pending delta
///   (`stream_emit::SharedState::new`), the returned sum (`stream_emit::trace_range`'s
///   `sum`) and the hybrid calibration buffer (`calibrate_hybrid_split`'s `calib_buf`).
///   While the probe traces its CPU sample it also holds that sample's own frame
///   (`render_core::hybrid`'s `cpu_probe`), which is dropped with the probe; the tracer holds no
///   pending delta or sum at that time, so this frame does not raise the lane's peak.
///
/// - and for a joined lane also the lane's long-lived `PayloadDecoder` (its plane scratch
///   is one full frame once a compressed payload was decoded, and it stays that size) and
///   the wire payload of the frame being read (a raw frame is one frame; a compressed one
///   is smaller than that).
///
/// A joined lane peaks at four (accumulator, total, scratch, and up to one frame of
/// payload; a raw payload uses no scratch, a compressed one a payload under a frame), the own
/// lane at three, so the estimate charges four for every lane: a charge of three had no
/// margin for a compressed frame in flight.
pub const FRAME_BUFFERS_PER_LANE: u64 = 4;

/// Bytes the lane-independent part of a `width x height` job is charged against
/// [`MemoryBudget`]: `width * height * 12 * FRAME_BUFFERS_PER_JOB`.
///
/// A job with a reserved viewer contribution (`FinalImageRequest.viewer_samples > 0`)
/// and a job with an HDR map are charged more on top of this, and every lane adds
/// [`lane_bytes`]; [`job_estimate_bytes`] is the whole admission figure.
#[must_use]
pub fn job_bytes(width: u32, height: u32) -> u64 {
    frame_bytes(width, height) * FRAME_BUFFERS_PER_JOB
}

/// Bytes `lanes` lanes of a `width x height` job are charged:
/// `width * height * 12 * FRAME_BUFFERS_PER_LANE` each.
#[must_use]
pub fn lane_bytes(width: u32, height: u32, lanes: u32) -> u64 {
    frame_bytes(width, height) * FRAME_BUFFERS_PER_LANE * u64::from(lanes)
}

/// Bytes of chunks one job may park ahead of its merge frontier, with `lanes` lanes: one
/// full-resolution frame per lane plus one (`width * height * 12 * (lanes + 1)`).
///
/// A job holds this with its lane frames, so it is part of what admission checks
/// ([`job_estimate_bytes`]). A chunk the frontier cannot fold yet is parked as one more
/// frame; a job whose frontier chunk stalls therefore runs out of its own allowance after a
/// few chunks and holds its other lanes back ([`JobParkedBudget`]), and never touches memory
/// another job was promised.
#[must_use]
pub fn parked_bytes(width: u32, height: u32, lanes: u32) -> u64 {
    frame_bytes(width, height) * (u64::from(lanes) + 1)
}

/// Bytes the viewer's reserved contribution holds while it is in flight: one full-resolution
/// buffer (`stream_emit::ContributionSlot`).
#[must_use]
pub fn contribution_bytes(width: u32, height: u32) -> u64 {
    frame_bytes(width, height)
}

/// Bytes of the HDR map a job pins for its whole run.
///
/// The encoded file (shared by every lane through one `Arc`, see `assets::HeldAsset::bytes`) and,
/// when the own lane renders it, the decoded texels (`width * height * 12`). The
/// importance-sampling tables built beside the texels are not included.
#[must_use]
pub fn hdr_bytes(encoded_len: u64, decoded_texels: Option<u64>) -> u64 {
    encoded_len.saturating_add(decoded_texels.map_or(0, |texels| texels.saturating_mul(12)))
}

/// Everything a job is charged against [`MemoryBudget`].
///
/// The lane-independent frame buffers ([`job_bytes`]), `lanes` lanes ([`lane_bytes`]), the
/// parked-chunk allowance ([`parked_bytes`]) and `extra_bytes` (the [`contribution_bytes`] and
/// [`hdr_bytes`] the job holds). The producer reserves the lane-independent part and
/// `extra_bytes` when the job starts and the lane and parked parts once the lanes are checked
/// out; the sum is what must fit.
#[must_use]
#[cfg(test)]
pub fn job_estimate_bytes(width: u32, height: u32, lanes: u32, extra_bytes: u64) -> u64 {
    job_bytes(width, height)
        .saturating_add(lane_bytes(width, height, lanes))
        .saturating_add(parked_bytes(width, height, lanes))
        .saturating_add(extra_bytes)
}

/// Bytes of one full-resolution `Vec3` frame.
fn frame_bytes(width: u32, height: u32) -> u64 {
    u64::from(width) * u64::from(height) * BYTES_PER_PIXEL
}

/// A global cap on the bytes in-flight coordinator jobs may hold.
pub struct MemoryBudget {
    cap: u64,
    /// Bytes reserved now; shared with the [`OwnedReservation`]s, which outlive any borrow
    /// of this budget.
    used: Arc<Mutex<u64>>,
    /// How many reservations were asked for, granted or not (what a test observes).
    #[cfg(test)]
    attempts: std::sync::atomic::AtomicU64,
}

/// Bytes reserved from a [`MemoryBudget`], returned on drop.
pub struct Reservation<'a> {
    budget: &'a MemoryBudget,
    bytes: u64,
}

impl MemoryBudget {
    /// A budget of `cap` bytes.
    #[must_use]
    pub fn new(cap: u64) -> Self {
        Self {
            cap,
            used: Arc::default(),
            #[cfg(test)]
            attempts: std::sync::atomic::AtomicU64::new(0),
        }
    }

    /// How many reservations were asked for so far, granted or not.
    #[cfg(test)]
    pub fn reserve_attempts(&self) -> u64 {
        self.attempts.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// The cap in bytes.
    #[must_use]
    pub const fn cap(&self) -> u64 {
        self.cap
    }

    /// Reserves `bytes`, or returns the bytes already in use when that would exceed the
    /// cap (nothing is queued: the request is refused).
    ///
    /// # Errors
    ///
    /// `Err(in_use)` past the cap.
    pub fn try_reserve(&self, bytes: u64) -> Result<Reservation<'_>, u64> {
        #[cfg(test)]
        self.attempts
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let mut used = crate::blocks::lock::lock(&self.used);
        if used.saturating_add(bytes) > self.cap {
            return Err(*used);
        }
        *used += bytes;
        drop(used);
        Ok(Reservation {
            budget: self,
            bytes,
        })
    }

    /// Bytes currently reserved.
    #[must_use]
    pub fn in_use(&self) -> u64 {
        *crate::blocks::lock::lock(&self.used)
    }
}

impl Reservation<'_> {
    /// Carves `bytes` off this reservation into one of their own: the budget is charged
    /// the same in total, and each part is returned when it is dropped. `None` when this
    /// reservation holds fewer bytes.
    pub fn split(&mut self, bytes: u64) -> Option<Self> {
        self.bytes = self.bytes.checked_sub(bytes)?;
        Some(Self {
            budget: self.budget,
            bytes,
        })
    }

    /// The bytes this reservation holds.
    #[must_use]
    pub const fn bytes(&self) -> u64 {
        self.bytes
    }

    /// Like [`Self::split`], but the part borrows nothing from the budget, so a job's
    /// parked allowance can hold it for as long as parked chunks need it.
    pub fn detach(&mut self, bytes: u64) -> Option<OwnedReservation> {
        self.bytes = self.bytes.checked_sub(bytes)?;
        Some(OwnedReservation {
            used: Arc::clone(&self.budget.used),
            bytes,
        })
    }

    /// The whole reservation, borrowing nothing from the budget, for a holder that
    /// outlives the function that reserved it.
    #[must_use]
    pub fn into_owned(mut self) -> OwnedReservation {
        let bytes = std::mem::take(&mut self.bytes);
        OwnedReservation {
            used: Arc::clone(&self.budget.used),
            bytes,
        }
    }
}

/// Bytes reserved from a [`MemoryBudget`] that live with what they pay for (a job's frame
/// buffers, a parked allowance), returned on drop.
#[derive(Debug)]
pub struct OwnedReservation {
    used: Arc<Mutex<u64>>,
    bytes: u64,
}

impl Drop for OwnedReservation {
    fn drop(&mut self) {
        let mut used = crate::blocks::lock::lock(&self.used);
        *used = used.saturating_sub(self.bytes);
    }
}

/// What a job's started lanes are charged: one reservation per lane, in lane order, so a
/// lane that ends gives its own frames back, and the job's parked-chunk allowance.
pub struct LaneFrames<'a> {
    /// The frame buffers of each lane, in the order of the lane set they were charged for.
    pub lanes: Vec<Reservation<'a>>,
    /// The parked-chunk allowance ([`parked_bytes`]); held until the run ends.
    pub parked: Reservation<'a>,
}

impl<'a> LaneFrames<'a> {
    /// Charges `lanes` lanes of a `width x height` job against `budget` in one step (all or
    /// nothing), as one reservation per lane plus the parked allowance.
    ///
    /// # Errors
    ///
    /// `Err(in_use)` when the whole charge does not fit ([`MemoryBudget::try_reserve`]).
    pub fn charge(
        budget: &'a MemoryBudget,
        (width, height): (u32, u32),
        lanes: u32,
    ) -> Result<Self, u64> {
        let mut all = budget.try_reserve(
            lane_bytes(width, height, lanes).saturating_add(parked_bytes(width, height, lanes)),
        )?;
        let mut each = Vec::new();
        for _ in 0..lanes {
            let Some(one) = all.split(lane_bytes(width, height, 1)) else {
                break;
            };
            each.push(one);
        }
        Ok(Self {
            lanes: each,
            parked: all,
        })
    }
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        let mut used = crate::blocks::lock::lock(&self.budget.used);
        *used = used.saturating_sub(self.bytes);
    }
}

/// Per-viewer limits.
///
/// Each viewer (certificate) runs at most one throughput job at a time, the rest waiting in arrival
/// order; viewers do not wait on each other. Whole-image jobs take a counted slot instead and do
/// not queue behind each other up to the cap.
#[derive(Default)]
pub struct ViewerQueues {
    queues: Mutex<(u64, Queues)>,
    changed: Condvar,
    /// Whole-image jobs running per viewer; a viewer with none has no entry.
    slots: Mutex<BTreeMap<Arc<str>, u32>>,
    slot_freed: Condvar,
}

/// Each viewer's waiting and active tickets, front = active.
type Queues = HashMap<Arc<str>, VecDeque<u64>>;

/// A viewer's turn: its job is the active one until this is dropped.
pub struct Turn<'a> {
    queues: &'a ViewerQueues,
    viewer: Arc<str>,
    ticket: u64,
}

/// One of a viewer's whole-image job slots, given back when this is dropped.
pub struct SlotGuard<'a> {
    queues: &'a ViewerQueues,
    viewer: Arc<str>,
}

/// What a running job holds in its viewer's limits until it ends: its FIFO [`Turn`], one of the
/// viewer's whole-image [`SlotGuard`]s, or nothing (live-view jobs).
///
/// Everything it holds is released when it is dropped.
#[derive(Default)]
pub struct Admission<'a> {
    _turn: Option<Turn<'a>>,
    _slot: Option<SlotGuard<'a>>,
}

impl<'a> Admission<'a> {
    /// A job running in its viewer's FIFO turn.
    #[must_use]
    pub const fn turn(turn: Turn<'a>) -> Self {
        Self {
            _turn: Some(turn),
            _slot: None,
        }
    }

    /// A job running in one of its viewer's whole-image slots.
    #[must_use]
    pub const fn slot(slot: SlotGuard<'a>) -> Self {
        Self {
            _turn: None,
            _slot: Some(slot),
        }
    }
}

impl ViewerQueues {
    /// Wakes every waiting job so it reads its cancellation again. Whatever raises a job's
    /// cancel flag calls this after it (the producer's stop hook does); the waits have no time
    /// limit, so a flag set without it goes unseen until a turn or slot frees.
    pub fn wake(&self) {
        // Taking each lock first orders the wake-up after a waiter's last look: the waiter
        // either has not looked yet (and sees the flag) or already sleeps (and is woken).
        drop(crate::blocks::lock::lock(&self.queues));
        self.changed.notify_all();
        drop(crate::blocks::lock::lock(&self.slots));
        self.slot_freed.notify_all();
    }

    /// Queues a job for `viewer` and blocks until it is at the front, or returns `None`
    /// (dequeued) as soon as `cancelled()` says so. The wait sleeps on the condvar a finished
    /// turn notifies and polls nothing: `cancelled()` is read once per wake-up, and a cancel
    /// must call [`Self::wake`].
    pub fn wait_turn(&self, viewer: &Arc<str>, cancelled: impl Fn() -> bool) -> Option<Turn<'_>> {
        let mut guard = crate::blocks::lock::lock(&self.queues);
        let ticket = guard.0;
        guard.0 += 1;
        guard
            .1
            .entry(Arc::clone(viewer))
            .or_default()
            .push_back(ticket);
        loop {
            if guard.1.get(viewer).and_then(VecDeque::front) == Some(&ticket) {
                return Some(Turn {
                    queues: self,
                    viewer: Arc::clone(viewer),
                    ticket,
                });
            }
            if cancelled() {
                Self::remove(&mut guard.1, viewer, ticket);
                drop(guard);
                self.changed.notify_all();
                return None;
            }
            guard = crate::blocks::lock::wait(&self.changed, guard);
        }
    }

    /// Takes one of `viewer`'s whole-image slots, blocking until fewer than `cap` (at least one) of
    /// its whole-image jobs are running, or returns `None` as soon as `cancelled()` says so.
    ///
    /// Slots are not FIFO-ordered: whichever waiter wakes first takes a freed one. Like
    /// [`Self::wait_turn`] it sleeps until a slot frees or [`Self::wake`] is called.
    pub fn wait_slot(
        &self,
        viewer: &Arc<str>,
        cap: u32,
        cancelled: impl Fn() -> bool,
    ) -> Option<SlotGuard<'_>> {
        let cap = cap.max(1);
        let mut slots = crate::blocks::lock::lock(&self.slots);
        loop {
            if slots.get(viewer).copied().unwrap_or(0) < cap {
                *slots.entry(Arc::clone(viewer)).or_insert(0) += 1;
                return Some(SlotGuard {
                    queues: self,
                    viewer: Arc::clone(viewer),
                });
            }
            if cancelled() {
                return None;
            }
            slots = crate::blocks::lock::wait(&self.slot_freed, slots);
        }
    }

    /// Jobs queued or active for `viewer`.
    #[cfg(test)]
    #[must_use]
    pub fn queued(&self, viewer: &str) -> usize {
        crate::blocks::lock::lock(&self.queues)
            .1
            .get(viewer)
            .map_or(0, VecDeque::len)
    }

    /// Jobs queued or active over every viewer.
    #[cfg(test)]
    #[must_use]
    pub fn queued_total(&self) -> usize {
        crate::blocks::lock::lock(&self.queues)
            .1
            .values()
            .map(VecDeque::len)
            .sum()
    }

    /// Whole-image slots `viewer` holds.
    #[cfg(test)]
    #[must_use]
    pub fn slots_held(&self, viewer: &str) -> u32 {
        crate::blocks::lock::lock(&self.slots)
            .get(viewer)
            .copied()
            .unwrap_or(0)
    }

    fn remove(queues: &mut Queues, viewer: &Arc<str>, ticket: u64) {
        if let Some(queue) = queues.get_mut(viewer) {
            queue.retain(|&t| t != ticket);
            if queue.is_empty() {
                queues.remove(viewer);
            }
        }
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        let mut guard = crate::blocks::lock::lock(&self.queues.queues);
        ViewerQueues::remove(&mut guard.1, &self.viewer, self.ticket);
        drop(guard);
        self.queues.changed.notify_all();
    }
}

impl Drop for SlotGuard<'_> {
    fn drop(&mut self) {
        let mut slots = crate::blocks::lock::lock(&self.queues.slots);
        if let Some(running) = slots.get_mut(&self.viewer) {
            *running = running.saturating_sub(1);
            if *running == 0 {
                slots.remove(&self.viewer);
            }
        }
        drop(slots);
        self.queues.slot_freed.notify_all();
    }
}

/// A job's own allowance of parked chunks, as [`pleochroma_dispatch::ParkedBudget`].
///
/// A job's [`pleochroma_dispatch::Merger`] parks every chunk that finishes ahead of its merge
/// frontier as one more full frame. The allowance ([`parked_bytes`]) is reserved from the
/// coordinator's [`MemoryBudget`] with the job's lane frames, so parking charges nothing more
/// and a park beyond the allowance is refused here: a job whose frontier chunk stalls holds its
/// own lanes back (they defer) after a few chunks and never takes memory other jobs were
/// promised.
///
/// A late lane adds the frame it was charged to the allowance ([`Self::join`]) and takes it
/// off when it ends ([`Self::leave`]), at once: nothing parks beyond the smaller allowance.
/// The budget bytes behind that frame ([`OwnedReservation`]) stay reserved while chunks already
/// parked need them, and go back when those are folded or their merger is dropped.
///
/// The base allowance's own reservation lives here too ([`Self::backed`]). The merger that
/// parks in it holds this budget, so the reservation cannot go back while that merger still
/// holds a parked frame.
#[derive(Debug, Default)]
pub struct JobParkedBudget {
    state: Mutex<Allowance>,
}

/// The figures of a [`JobParkedBudget`], changed under one lock.
#[derive(Debug, Default)]
struct Allowance {
    /// The allowance reserved with the lane frames the job started with.
    base: u64,
    /// The allowance of the late lanes running now.
    active: u64,
    /// The bytes parked now.
    parked: u64,
    /// The budget bytes behind the late lanes' frames, one entry per frame.
    credits: Vec<OwnedReservation>,
    /// The budget bytes behind the base allowance, if this budget holds them.
    backing: Option<OwnedReservation>,
}

impl Allowance {
    /// Takes out the credits that neither a running late lane nor a parked chunk above the
    /// base allowance needs. The caller drops them after it released the lock.
    fn surplus(&mut self) -> Vec<OwnedReservation> {
        let needed = self.active.max(self.parked.saturating_sub(self.base));
        let mut held: u64 = self.credits.iter().map(|credit| credit.bytes).sum();
        let mut surplus = Vec::new();
        while let Some(credit) = self
            .credits
            .pop_if(move |credit| held.saturating_sub(credit.bytes) >= needed)
        {
            held = held.saturating_sub(credit.bytes);
            surplus.push(credit);
        }
        surplus
    }
}

impl JobParkedBudget {
    /// A budget of `allowance` bytes.
    #[must_use]
    pub const fn new(allowance: u64) -> Self {
        Self {
            state: Mutex::new(Allowance {
                base: allowance,
                active: 0,
                parked: 0,
                credits: Vec::new(),
                backing: None,
            }),
        }
    }

    /// A budget whose base allowance is the bytes of `reservation`, which it holds from
    /// now on: they go back when the last holder of this budget is gone, or at
    /// [`Self::settle`].
    #[must_use]
    pub fn backed(reservation: Reservation<'_>) -> Self {
        let budget = Self::new(reservation.bytes());
        crate::blocks::lock::lock(&budget.state).backing = Some(reservation.into_owned());
        budget
    }

    /// For a run that completed: with nothing parked, the base reservation goes back now (a
    /// reclaim needs the room) and nothing parks in the base allowance afterwards. While a
    /// chunk is parked this does nothing.
    pub fn settle(&self) {
        let mut state = crate::blocks::lock::lock(&self.state);
        let backing = if state.parked == 0 {
            state.base = 0;
            state.backing.take()
        } else {
            None
        };
        drop(state);
        drop(backing);
    }

    /// Changes the figures under the lock, then returns the bytes no longer needed to the
    /// [`MemoryBudget`].
    fn update(&self, change: impl FnOnce(&mut Allowance)) {
        let mut state = crate::blocks::lock::lock(&self.state);
        change(&mut state);
        let surplus = state.surplus();
        drop(state);
        drop(surplus);
    }

    /// A late lane joined the run: `credit` is its frame of the allowance.
    pub fn join(&self, credit: OwnedReservation) {
        self.update(|state| {
            state.active = state.active.saturating_add(credit.bytes);
            state.credits.push(credit);
        });
    }

    /// A late lane of `bytes` allowance ended. Chunks already parked stay, with their
    /// budget bytes; parking resumes once they are folded below the smaller allowance.
    pub fn leave(&self, bytes: u64) {
        self.update(|state| state.active = state.active.saturating_sub(bytes));
    }

    /// The bytes parked now.
    #[must_use]
    #[cfg(test)]
    pub fn parked(&self) -> u64 {
        crate::blocks::lock::lock(&self.state).parked
    }

    /// The bytes the job may park now: its allowance, late lanes' frames included.
    #[must_use]
    #[cfg(test)]
    pub fn allowance(&self) -> u64 {
        let state = crate::blocks::lock::lock(&self.state);
        let allowance = state.base.saturating_add(state.active);
        drop(state);
        allowance
    }
}

impl ParkedBudget for JobParkedBudget {
    fn reserve(&self, bytes: u64) -> bool {
        let mut state = crate::blocks::lock::lock(&self.state);
        let limit = state.base.saturating_add(state.active);
        let Some(next) = state
            .parked
            .checked_add(bytes)
            .filter(|next| *next <= limit)
        else {
            return false;
        };
        state.parked = next;
        drop(state);
        true
    }

    fn release(&self, bytes: u64) {
        self.update(|state| state.parked = state.parked.saturating_sub(bytes));
    }
}

#[cfg(test)]
mod parked_tests;
#[cfg(test)]
mod tests;
