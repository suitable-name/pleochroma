//! The whole-image pictures each machine holds, for placing the next one where it is done
//! first.
//!
//! [`LoadBook`] is shared coordinator-wide. `place::place_whole_image` books every
//! whole-image picture on the machine it runs on -- the own lane, or a joined computer by its
//! [`LaneKey`], which covers all `join --slots` connections of one certificate -- and
//! on the computer it waits for when that one is expected to finish it first although all
//! its connections are busy. [`decide`] weighs those bookings.
//!
//! # The model
//!
//! A machine traces the pictures it holds side by side and shares its throughput equally
//! between them: the own lane's `GpuBackend` and a joined worker's both interleave
//! concurrent requests turn by turn. A joined computer holds at most one picture per
//! connection; the own lane has no such limit. A picture waiting for a connection starts
//! when one comes free, after the pictures that have waited longer.
//!
//! Each machine keeps a clock that advances by `dt / n` while `n` booked chunks trace on it.
//! A chunk that ran from clock `a` to clock `b` had `(b - a) * rate` pixel-samples of the
//! machine, so a finished chunk measures the machine's whole throughput (`work / (b - a)`)
//! however many pictures shared it, and a chunk in flight is estimated `(now - a) * rate`
//! along. The rate book's rates are per connection and per request instead (a lane that
//! shares its machine with another measures about half the machine's speed): they only
//! stand in until a machine's throughput has been measured here.

use super::{LaneKey, RateBook};
use pleochroma_dispatch::{CancelToken, ChunkResult, SampleRange, WorkerLane};
use pleochroma_net::{SceneState, messages::LostLight};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex, MutexGuard},
    time::Instant,
};

/// The share of a running picture's untraced work it is still assumed to have once its
/// estimate says it should be done: it is running all the same.
const OVERRUN_LEFT: f64 = 0.05;

/// How far one new throughput measurement moves a machine's estimate.
const RATE_WEIGHT: f64 = 0.3;

/// The shortest chunk, in machine-clock seconds, whose throughput counts: a shorter one
/// says more about timers and scheduling than about the machine.
const MIN_MEASURED: f64 = 0.02;

/// A machine's processor-sharing clock: seconds of `1 / n` of the machine while `n` booked
/// chunks trace on it (see the module doc).
#[derive(Debug, Clone, Copy)]
struct Clock {
    /// The reading at `at`.
    value: f64,
    /// Booked chunks tracing since `at`.
    tracing: u32,
    at: Instant,
}

impl Clock {
    const fn new(at: Instant) -> Self {
        Self {
            value: 0.0,
            tracing: 0,
            at,
        }
    }

    /// The reading at `now`.
    fn read(&self, now: Instant) -> f64 {
        if self.tracing == 0 {
            return self.value;
        }
        self.value + now.saturating_duration_since(self.at).as_secs_f64() / f64::from(self.tracing)
    }

    /// From `now` on, `tracing` chunks share the machine.
    fn set_tracing(&mut self, now: Instant, tracing: u32) {
        self.value = self.read(now);
        self.at = now;
        self.tracing = tracing;
    }
}

/// One booked picture.
#[derive(Debug, Clone, Copy)]
struct Picture {
    /// Its pixel-samples (`width * height * samples`).
    work: f64,
    /// The pixel-samples of its chunks that ended.
    done: f64,
    /// It waits for a connection of the machine instead of running on it.
    waiting: bool,
    /// The machine's clock when its chunk in flight began, while one is.
    chunk_began: Option<f64>,
}

impl Picture {
    /// Its pixel-samples not traced yet, at machine clock `now` and throughput `rate`.
    fn left(&self, now: f64, rate: f64) -> f64 {
        let left = (self.work - self.done).max(0.0);
        let traced = self
            .chunk_began
            .map_or(0.0, |began| (now - began).max(0.0) * rate);
        (left - traced).max(left * OVERRUN_LEFT)
    }
}

/// One machine's bookings and measured throughput.
#[derive(Debug)]
struct Machine {
    clock: Clock,
    /// Its measured throughput, pixel-samples per second.
    rate: Option<f64>,
    /// Booked pictures by ticket number, running and waiting alike: a lower number was
    /// booked earlier.
    pictures: BTreeMap<u64, Picture>,
}

impl Machine {
    const fn new(now: Instant) -> Self {
        Self {
            clock: Clock::new(now),
            rate: None,
            pictures: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Default)]
struct Books {
    next_ticket: u64,
    machines: BTreeMap<LaneKey, Machine>,
    /// The work of every picture ever booked ([`LoadBook::book`]), in booking order: lets a
    /// test see what was booked after the tickets are gone.
    #[cfg(test)]
    booked: Vec<f64>,
    /// The time the book reads instead of the monotonic clock; only tests set it.
    pinned_now: Option<Instant>,
}

impl Books {
    /// The time every change of a machine's clock and every reading of it takes.
    fn now(&self) -> Instant {
        self.pinned_now.unwrap_or_else(Instant::now)
    }

    fn add(&mut self, key: LaneKey, id: u64, work: f64, waiting: bool) {
        let now = self.now();
        self.machines
            .entry(key)
            .or_insert_with(|| Machine::new(now))
            .pictures
            .insert(
                id,
                Picture {
                    work,
                    done: 0.0,
                    waiting,
                    chunk_began: None,
                },
            );
    }

    /// Ends picture `id`'s booking on `key`; a chunk it still had in flight stops counting.
    fn remove(&mut self, key: &LaneKey, id: u64) -> Option<Picture> {
        let now = self.now();
        let machine = self.machines.get_mut(key)?;
        let picture = machine.pictures.remove(&id)?;
        if picture.chunk_began.is_some() {
            let tracing = machine.clock.tracing.saturating_sub(1);
            machine.clock.set_tracing(now, tracing);
        }
        Some(picture)
    }
}

/// Booked whole-image pictures and measured throughput per machine (see the module doc).
#[derive(Debug, Default)]
pub(in crate::coordinator) struct LoadBook {
    inner: Mutex<Books>,
}

/// What a placement reads of one machine's bookings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Booked {
    /// Pictures running on it.
    pub running: usize,
    /// Pictures waiting for one of its connections ahead of the asking one.
    pub waiting_ahead: usize,
}

impl LoadBook {
    fn lock(&self) -> MutexGuard<'_, Books> {
        crate::blocks::lock::lock(&self.inner)
    }

    /// Books a picture of `work` pixel-samples on `key`: running on it, or `waiting` for one
    /// of its connections. The booking lasts as long as the returned [`Ticket`].
    pub(super) fn book(this: &Arc<Self>, key: LaneKey, work: f64, waiting: bool) -> Ticket {
        let mut books = this.lock();
        let id = books.next_ticket;
        books.next_ticket += 1;
        #[cfg(test)]
        books.booked.push(work);
        books.add(key.clone(), id, work, waiting);
        drop(books);
        Ticket {
            book: Arc::clone(this),
            key,
            id,
        }
    }

    /// Books a batch item of `work` pixel-samples running on `key`'s batch lane.
    ///
    /// Unlike [`Self::book`] it never touches the machine clock's count of tracing chunks:
    /// its remaining work stays work until the returned [`Ticket`] drops (conservative, as
    /// stream items trace one after another). So [`decide`] and [`Self::finish_secs`] see a
    /// machine's batch load.
    pub(in crate::coordinator) fn book_stream_item(
        this: &Arc<Self>,
        key: LaneKey,
        work: f64,
    ) -> Ticket {
        Self::book(this, key, work, false)
    }

    /// Averages `work / busy_secs` into `key`'s machine rate, as a finished chunk does.
    ///
    /// A span under the shortest measured chunk, or a non-positive `work`, is ignored.
    pub(in crate::coordinator) fn note_stream_rate(
        &self,
        key: &LaneKey,
        work: f64,
        busy_secs: f64,
    ) {
        if !work.is_finite() || work <= 0.0 || !busy_secs.is_finite() || busy_secs < MIN_MEASURED {
            return;
        }
        let measured = work / busy_secs;
        let mut books = self.lock();
        let now = books.now();
        let machine = books
            .machines
            .entry(key.clone())
            .or_insert_with(|| Machine::new(now));
        machine.rate = Some(
            machine
                .rate
                .map_or(measured, |old| RATE_WEIGHT.mul_add(measured - old, old)),
        );
        drop(books);
    }

    /// Drops every machine that holds no picture and is a joined worker not among
    /// `registered`: it left, and its clock and throughput go with it. The own
    /// lane's machine and any machine with a picture booked stay. Returns how many went.
    pub(in crate::coordinator) fn forget_departed(&self, registered: &BTreeSet<LaneKey>) -> usize {
        let mut books = self.lock();
        let before = books.machines.len();
        books.machines.retain(|key, machine| {
            matches!(key, LaneKey::Own) || !machine.pictures.is_empty() || registered.contains(key)
        });
        let dropped = before - books.machines.len();
        drop(books);
        dropped
    }

    /// The work (pixel-samples) of every picture booked so far, in booking order.
    #[cfg(test)]
    pub(super) fn booked_work(&self) -> Vec<f64> {
        self.lock().booked.clone()
    }

    /// From now on the book reads `at` instead of the monotonic clock.
    #[cfg(test)]
    fn set_now(&self, at: Instant) {
        self.lock().pinned_now = Some(at);
    }

    /// How many machines the book holds.
    #[cfg(test)]
    pub(super) fn machines(&self) -> usize {
        self.lock().machines.len()
    }

    /// `key`'s measured throughput in pixel-samples per second, if any.
    pub(in crate::coordinator) fn rate(&self, key: &LaneKey) -> Option<f64> {
        self.lock()
            .machines
            .get(key)
            .and_then(|machine| machine.rate)
    }

    /// What a placement reads of `key`'s bookings. `before` is the asking picture's ticket
    /// number (`u64::MAX` for one not booked yet): only pictures waiting longer are ahead.
    pub(super) fn booked(&self, key: &LaneKey, before: u64) -> Booked {
        let books = self.lock();
        let Some(machine) = books.machines.get(key) else {
            return Booked {
                running: 0,
                waiting_ahead: 0,
            };
        };
        let running = machine.pictures.values().filter(|p| !p.waiting).count();
        let waiting_ahead = machine
            .pictures
            .range(..before)
            .filter(|(_, p)| p.waiting)
            .count();
        drop(books);
        Booked {
            running,
            waiting_ahead,
        }
    }

    /// Seconds until a new picture of `work` pixel-samples would be done on `key`.
    ///
    /// At most `cap` pictures run there at once; the new one comes after the pictures
    /// running and those waiting ahead of ticket `before` (see [`Self::booked`]). `rate`
    /// stands in for a throughput not measured yet; `None` without either.
    pub(super) fn finish_secs(
        &self,
        key: &LaneKey,
        rate: Option<f64>,
        cap: usize,
        work: f64,
        before: u64,
    ) -> Option<f64> {
        let books = self.lock();
        let machine = books.machines.get(key);
        let rate = machine
            .and_then(|m| m.rate)
            .or(rate)
            .filter(|r| r.is_finite() && *r > 0.0)?;
        let mut running = Vec::new();
        let mut waiting = Vec::new();
        if let Some(machine) = machine {
            let now = machine.clock.read(books.now());
            for (&id, picture) in &machine.pictures {
                let left = picture.left(now, rate);
                match (picture.waiting, id < before) {
                    (false, _) => running.push(left),
                    (true, true) => waiting.push(left),
                    (true, false) => {}
                }
            }
        }
        drop(books);
        Some(shared_finish_secs(rate, cap, &running, &waiting, work))
    }
}

/// One booked picture; dropping it ends the booking.
#[derive(Debug)]
pub(in crate::coordinator) struct Ticket {
    book: Arc<LoadBook>,
    key: LaneKey,
    id: u64,
}

impl Ticket {
    /// Its number: a lower one was booked earlier.
    pub(super) const fn id(&self) -> u64 {
        self.id
    }

    /// The machine it is booked on.
    pub(super) const fn key(&self) -> &LaneKey {
        &self.key
    }

    /// Books the picture on `key` instead, running or `waiting`, keeping its number and with
    /// it its place among the pictures waiting there.
    pub(super) fn rebook(&mut self, key: LaneKey, waiting: bool) {
        let mut books = self.book.lock();
        if key == self.key {
            if let Some(picture) = books
                .machines
                .get_mut(&key)
                .and_then(|machine| machine.pictures.get_mut(&self.id))
            {
                picture.waiting = waiting;
            }
            return;
        }
        let work = books
            .remove(&self.key, self.id)
            .map_or(0.0, |picture| picture.work);
        books.add(key.clone(), self.id, work, waiting);
        drop(books);
        self.key = key;
    }

    /// Its chunk starts tracing now.
    fn chunk_begins(&self) {
        let mut books = self.book.lock();
        let now = books.now();
        let Some(machine) = books.machines.get_mut(&self.key) else {
            return;
        };
        let Some(picture) = machine.pictures.get_mut(&self.id) else {
            return;
        };
        if picture.chunk_began.is_some() {
            return;
        }
        picture.chunk_began = Some(machine.clock.read(now));
        let tracing = machine.clock.tracing.saturating_add(1);
        machine.clock.set_tracing(now, tracing);
        drop(books);
    }

    /// Its chunk in flight ended having traced `traced` pixel-samples. A `complete` chunk
    /// measures the machine's throughput.
    fn chunk_ends(&self, traced: f64, complete: bool) {
        let mut books = self.book.lock();
        let now = books.now();
        let Some(machine) = books.machines.get_mut(&self.key) else {
            return;
        };
        let Some(picture) = machine.pictures.get_mut(&self.id) else {
            return;
        };
        let Some(began) = picture.chunk_began.take() else {
            return;
        };
        picture.done += traced;
        let span = machine.clock.read(now) - began;
        let tracing = machine.clock.tracing.saturating_sub(1);
        machine.clock.set_tracing(now, tracing);
        if complete && traced > 0.0 && span >= MIN_MEASURED {
            let measured = traced / span;
            machine.rate = Some(
                machine
                    .rate
                    .map_or(measured, |old| RATE_WEIGHT.mul_add(measured - old, old)),
            );
        }
        drop(books);
    }
}

impl Drop for Ticket {
    fn drop(&mut self) {
        self.book.lock().remove(&self.key, self.id);
    }
}

/// A whole-image job's lane, booked in the coordinator's [`LoadBook`] for as long as it
/// lives: its chunks drive the machine's clock and measure its throughput.
pub(super) struct BookedLane {
    inner: Arc<dyn WorkerLane>,
    ticket: Ticket,
    /// The picture's pixels, to turn traced samples into pixel-samples.
    pixels: f64,
}

impl BookedLane {
    /// `inner`, booked under `ticket`, for a picture of `pixels` pixels.
    pub(super) const fn new(inner: Arc<dyn WorkerLane>, ticket: Ticket, pixels: f64) -> Self {
        Self {
            inner,
            ticket,
            pixels,
        }
    }
}

impl WorkerLane for BookedLane {
    fn name(&self) -> &str {
        self.inner.name()
    }

    fn lost(&self) -> bool {
        self.inner.lost()
    }

    /// The wrapped lane's own answer, so the booking does not hide the reason that ends the
    /// run.
    fn fatal(&self) -> Option<String> {
        self.inner.fatal()
    }

    /// The wrapped lane's request to give its connection up between chunks.
    fn should_yield(&self) -> bool {
        self.inner.should_yield()
    }

    /// The merge hook of the wrapped lane: the pool lends the folded chunk to the lane it
    /// came from, and this wrapper sits between.
    fn chunk_merged(&self, range: SampleRange, done: u32, sum: &[glam::Vec3], lost: LostLight) {
        self.inner.chunk_merged(range, done, sum, lost);
    }

    fn render_chunk(
        &self,
        scene: &SceneState,
        range: SampleRange,
        cancel: &CancelToken,
    ) -> ChunkResult {
        self.ticket.chunk_begins();
        let result = self.inner.render_chunk(scene, range, cancel);
        let complete = result.error.is_none() && result.done == range.samples();
        self.ticket
            .chunk_ends(self.pixels * f64::from(result.done), complete);
        result
    }
}

/// Seconds until a new picture of `work` pixel-samples is done on a machine tracing `rate`
/// pixel-samples per second in all.
///
/// The machine shares its throughput equally between the pictures it holds, at most `cap`
/// (at least one) at once: `running` are the pixel-samples left of the pictures it traces
/// now, `waiting` those of the pictures queued ahead of the new one, which start in that
/// order as pictures finish. Nothing queued after the new picture counts.
fn shared_finish_secs(rate: f64, cap: usize, running: &[f64], waiting: &[f64], work: f64) -> f64 {
    if !rate.is_finite() || rate <= 0.0 {
        return f64::INFINITY;
    }
    let cap = cap.max(1);
    // Each held picture's pixel-samples left, the new one marked `true`.
    let mut held: Vec<(f64, bool)> = running.iter().map(|&left| (left.max(0.0), false)).collect();
    let mut queue = waiting
        .iter()
        .map(|&left| (left.max(0.0), false))
        .chain(std::iter::once((work.max(0.0), true)));
    let mut elapsed = 0.0;
    loop {
        held.extend(queue.by_ref().take(cap.saturating_sub(held.len())));
        // The held picture with the least left finishes first; until then every held one
        // gets `rate / held` and so traces that least amount too.
        let Some(least) = held.iter().map(|&(left, _)| left).min_by(f64::total_cmp) else {
            return elapsed;
        };
        elapsed = least.mul_add(held.len() as f64 / rate, elapsed);
        let mut new_done = false;
        held.retain_mut(|(left, new)| {
            *left -= least;
            let finished = *left <= 0.0;
            new_done |= finished && *new;
            !finished
        });
        if new_done {
            return elapsed;
        }
    }
}

/// A joined computer as a placement sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct MachineView {
    /// The computer.
    pub key: LaneKey,
    /// Its connections that can take the picture.
    pub connections: usize,
    /// How many of those are idle now.
    pub idle: usize,
}

/// Where a whole-image picture goes (see [`decide`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Decision {
    /// The plain rule, while a speed to weigh is unknown: the fastest idle joined worker,
    /// else the own lane, else the first joined worker to come idle.
    FirstIdle,
    /// An idle connection of this computer, now.
    Take(LaneKey),
    /// The own lane, now.
    Own,
    /// A connection of this busy computer once one comes free: it is done first all the
    /// same.
    Wait(LaneKey),
}

/// Where a picture of `work` pixel-samples is done first: on an idle connection of one of
/// `machines`, on the own lane (`own`: the coordinator has one), or by waiting for a busy
/// computer.
///
/// `ticket` is the picture's booking number while it waits (`None` before its first
/// decision): pictures that have waited longer stay ahead of it, and an idle connection
/// goes to them first. A machine's throughput comes from `load`, else from `rates` (one
/// connection's rate: a cautious stand-in). [`Decision::FirstIdle`] decides while an idle
/// computer's or the own lane's speed is unknown, so that each gets measured; a busy
/// computer of unknown speed, or one whose connections all serve other jobs, is not waited
/// for. A tie goes to the joined computer.
pub(super) fn decide(
    machines: &[MachineView],
    own: bool,
    rates: &RateBook,
    load: &LoadBook,
    work: f64,
    ticket: Option<u64>,
) -> Decision {
    let before = ticket.unwrap_or(u64::MAX);
    let known = |key: &LaneKey| load.rate(key).or_else(|| rates.pixel_rate(key)).is_some();
    if machines.iter().any(|m| m.idle > 0 && !known(&m.key)) || (own && !known(&LaneKey::Own)) {
        return Decision::FirstIdle;
    }
    let mut best: Option<(f64, Decision)> = None;
    for machine in machines {
        let booked = load.booked(&machine.key, before);
        // Busy connections that no booked picture accounts for serve other jobs.
        let others = machine
            .connections
            .saturating_sub(machine.idle)
            .saturating_sub(booked.running);
        let cap = machine.connections.saturating_sub(others);
        if cap == 0 {
            continue;
        }
        let Some(secs) = load.finish_secs(
            &machine.key,
            rates.pixel_rate(&machine.key),
            cap,
            work,
            before,
        ) else {
            continue;
        };
        if best.as_ref().is_none_or(|(first, _)| secs < *first) {
            let choice = if machine.idle > booked.waiting_ahead {
                Decision::Take(machine.key.clone())
            } else {
                Decision::Wait(machine.key.clone())
            };
            best = Some((secs, choice));
        }
    }
    if own
        && let Some(secs) = load.finish_secs(
            &LaneKey::Own,
            rates.pixel_rate(&LaneKey::Own),
            usize::MAX,
            work,
            before,
        )
        && best.as_ref().is_none_or(|(first, _)| secs < *first)
    {
        best = Some((secs, Decision::Own));
    }
    best.map_or(Decision::FirstIdle, |(_, decision)| decision)
}

#[cfg(test)]
mod tests;
