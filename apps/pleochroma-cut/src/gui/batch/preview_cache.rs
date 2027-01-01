//! Decodes and caches the two cached preview PNGs (`diagram_previews.preview_front`/
//! `preview_top`) per design for `diagram_list.slint`'s two small per-row thumbnails.
//!
//! This is a synchronous Slint callback backed by a background-decoded cache, not a
//! field on `DiagramItem`: the search code that builds `DiagramItem` rows
//! (`gui::library::search`) does not decode the cached PNGs, so this resolves them lazily
//! instead. `diagram_list.slint` calls `LibraryModel.get_preview_thumbnails(item.id,
//! LibraryModel.preview_cache_version)` per visible row, and
//! [`setup_preview_thumbnail_callback`] answers purely from `item.id`.
//!
//! The callback runs on the UI thread and must return fast: a cache hit is a plain
//! `HashMap` lookup; a miss marks the entry `Loading`, queues the id for ONE decoder
//! thread and returns a placeholder immediately. The decoder takes the newest queued id
//! first (the rows on screen now, not the ones a fast scroll already left behind),
//! fetches its PNGs from SQLite one design at a time, decodes them
//! (`image::load_from_memory`) and stores the result. The queue is bounded: when it
//! overflows, the oldest request is forgotten and simply re-queued by the next
//! evaluation of its row.
//!
//! Finished decodes do not bump `preview_cache_version` one by one. The first completion
//! arms a single UI-thread timer and the bump happens when it fires, so the visible rows
//! re-evaluate against the cache at most about ten times per second however many designs
//! finished in between.
//!
//! The cache keeps at most [`MAX_CACHED_BYTES`] of decoded pixels, counted from the buffers
//! actually held, and evicts the least recently looked-up design while it holds more (the newest
//! design with pictures always stays). The limit counts pixels; a design without stored pictures
//! is remembered as such and never evicted. A database read that fails is not cached: the decoder
//! tries it again after 1, 5 and 30 seconds and then forgets the design.
//!
//! The preview batch shares the cache through [`PreviewThumbnailCache`]: after it saves a
//! design's previews it calls `invalidate`, which drops the stale entry (a placeholder
//! or the old image) and schedules the same coalesced version bump, so the card
//! re-decodes shortly after.
//!
//! The cache stores a decoded [`slint::SharedPixelBuffer<Rgba8Pixel>`], not a
//! `slint::Image`, matching this crate's convention for anything crossing from a
//! background thread to the UI thread (see `bridge::export_thread::TracingTick`).
//! `slint::Image::from_rgba8` is only ever called on the UI thread, from an
//! already-decoded buffer -- a cheap refcounted wrap, no decode work.
//!
//! A row with no cached previews yet (never generated, or still decoding) reports
//! `has_front`/`has_top: false`; `diagram_list.slint` reserves the same fixed-size box
//! either way and shows a placeholder rectangle, so no row shows a broken/stretched
//! image or shifts layout as previews arrive.

use crate::{
    LibraryModel, MainWindow, PreviewThumbnails,
    bridge::render_thread::{EnqueueError, RedrawGate, retry_in_background},
    gui::{
        MessageKind,
        background::guarded,
        show_toast,
        thread_start::{refusal_sentence, start_or_tell},
    },
};
use pleochroma_vault::db::sqlite::Database;
use slint::{ComponentHandle, Rgba8Pixel, SharedPixelBuffer};
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};
use tracing::warn;

/// How many bytes of decoded RGBA8 pixels the cache keeps: 128 MiB, about 655 front and top
/// pairs at the default 160x160. Counted from the real buffers, so larger stored pictures hold
/// fewer designs instead of growing the cache.
const MAX_CACHED_BYTES: usize = 128 << 20;

/// How many undecoded requests may wait for the decoder. Comfortably more than the rows
/// on screen, so a fast scroll overflows it only with rows long since scrolled away.
const MAX_QUEUED_REQUESTS: usize = 64;

/// The delay between the first finished decode and the `preview_cache_version` bump that
/// makes the rows pick it up; every decode finishing inside the window shares that bump.
const VERSION_BUMP_INTERVAL: Duration = Duration::from_millis(100);

/// The pauses before the first, second and third retry of a failed read.
const RETRY_DELAYS: [Duration; 3] = [
    Duration::from_secs(1),
    Duration::from_secs(5),
    Duration::from_secs(30),
];

type Pixels = SharedPixelBuffer<Rgba8Pixel>;

/// One entry's cached state. `Loading` exists so a second `get_preview_thumbnails` call
/// for the same id, arriving before the decode finishes (e.g. the row scrolls out and
/// back into view), does not queue a SECOND redundant decode for it.
enum Entry {
    Loading,
    /// `None` for a view that was never generated, or whose PNG failed to decode --
    /// both mean "show the placeholder for this view".
    Ready {
        front: Option<Pixels>,
        top: Option<Pixels>,
        /// The [`State::tick`] of the latest lookup: the eviction order.
        last_used: u64,
        /// The bytes of the two decoded buffers.
        bytes: usize,
    },
}

/// The bytes of a decoded RGBA8 buffer.
fn pixel_bytes(pixels: Option<&Pixels>) -> usize {
    pixels.map_or(0, |buffer| {
        let side = |n: u32| usize::try_from(n).unwrap_or(usize::MAX);
        side(buffer.width())
            .saturating_mul(side(buffer.height()))
            .saturating_mul(size_of::<Rgba8Pixel>())
    })
}

/// What one row callback learns about a design.
enum Lookup {
    Ready {
        front: Option<Pixels>,
        top: Option<Pixels>,
    },
    /// Queued or decoding already; the row shows its placeholder.
    Loading,
    /// Not known yet and just queued; the decoder needs waking.
    Requested,
}

/// A read that failed and waits to be tried again. It stays in [`State::retries`] while the
/// retry runs, so that the next failure knows its number.
struct Retry {
    /// How many retries were planned so far.
    tries: usize,
    /// The first moment the next one may run.
    due: Instant,
}

/// What the decoder does next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Next {
    /// Read and decode this design.
    Work(i64),
    /// Nothing is due: wait for a request, or at most this long for a retry.
    Wait(Option<Duration>),
}

/// Everything the UI thread and the decoder thread share, behind one mutex. The decoder
/// holds that mutex only for bookkeeping, never across a database read or a decode.
#[derive(Default)]
struct State {
    entries: HashMap<i64, Entry>,
    /// The bytes of pixels all entries hold.
    held_bytes: usize,
    /// The `last_used` tick of every entry that holds pixels, to its id: the eviction order.
    by_age: BTreeMap<u64, i64>,
    /// The designs whose read failed and is to be tried again.
    retries: BTreeMap<i64, Retry>,
    /// Ids waiting for the decoder, oldest first.
    queue: VecDeque<i64>,
    /// The id the decoder is working on right now.
    in_flight: Option<i64>,
    /// Set when [`Self::in_flight`] was invalidated mid-decode: the pixels about to be
    /// stored predate the new save and must be discarded.
    in_flight_stale: bool,
    /// Counts lookups; unique per lookup, so eviction never depends on hash order.
    tick: u64,
    /// Set once the window is gone; the decoder thread then returns.
    closed: bool,
}

impl State {
    /// Answers a row's lookup, refreshing the entry's recency on a hit and queueing the
    /// id (dropping the oldest queued request beyond [`MAX_QUEUED_REQUESTS`]) on a miss.
    fn lookup_or_enqueue(&mut self, entry_id: i64) -> Lookup {
        self.tick += 1;
        let tick = self.tick;
        match self.entries.get_mut(&entry_id) {
            Some(Entry::Ready {
                front,
                top,
                last_used,
                bytes,
            }) => {
                if *bytes > 0 {
                    self.by_age.remove(last_used);
                    self.by_age.insert(tick, entry_id);
                }
                *last_used = tick;
                return Lookup::Ready {
                    front: front.clone(),
                    top: top.clone(),
                };
            }
            Some(Entry::Loading) => return Lookup::Loading,
            None => {}
        }
        self.entries.insert(entry_id, Entry::Loading);
        self.queue.push_back(entry_id);
        if self.queue.len() > MAX_QUEUED_REQUESTS
            && let Some(dropped) = self.queue.pop_front()
            && matches!(self.entries.get(&dropped), Some(Entry::Loading))
        {
            self.remove_entry(dropped);
        }
        Lookup::Requested
    }

    /// Hands the decoder the newest queued id, else the retry that has been due longest, and
    /// records it as in flight. Without either it says how long until a retry is due.
    fn begin_next(&mut self, now: Instant) -> Next {
        let entry_id = if let Some(queued) = self.queue.pop_back() {
            queued
        } else {
            let earliest = self
                .retries
                .iter()
                .map(|(&id, retry)| (retry.due, id))
                .min();
            match earliest {
                Some((due, id)) if due <= now => id,
                Some((due, _)) => return Next::Wait(Some(due.saturating_duration_since(now))),
                None => return Next::Wait(None),
            }
        };
        self.in_flight = Some(entry_id);
        self.in_flight_stale = false;
        Next::Work(entry_id)
    }

    /// Stores a finished decode, unless the design was invalidated while it ran, then
    /// evicts down to [`MAX_CACHED_BYTES`].
    fn store_decoded(&mut self, entry_id: i64, front: Option<Pixels>, top: Option<Pixels>) {
        self.in_flight = None;
        self.retries.remove(&entry_id);
        if std::mem::take(&mut self.in_flight_stale) {
            return;
        }
        self.insert_ready(entry_id, front, top);
        self.evict_to_capacity(MAX_CACHED_BYTES);
    }

    /// Puts a decoded design into the cache as the most recently used one, replacing an
    /// entry of the same id, and counts its pixels.
    fn insert_ready(&mut self, entry_id: i64, front: Option<Pixels>, top: Option<Pixels>) {
        self.remove_entry(entry_id);
        self.tick += 1;
        let last_used = self.tick;
        let bytes = pixel_bytes(front.as_ref()).saturating_add(pixel_bytes(top.as_ref()));
        if bytes > 0 {
            self.held_bytes = self.held_bytes.saturating_add(bytes);
            self.by_age.insert(last_used, entry_id);
        }
        self.entries.insert(
            entry_id,
            Entry::Ready {
                front,
                top,
                last_used,
                bytes,
            },
        );
    }

    /// Takes the entry of `entry_id` out, if any, and stops counting what it held.
    fn remove_entry(&mut self, entry_id: i64) {
        if let Some(Entry::Ready {
            last_used, bytes, ..
        }) = self.entries.remove(&entry_id)
            && bytes > 0
        {
            self.held_bytes = self.held_bytes.saturating_sub(bytes);
            self.by_age.remove(&last_used);
        }
    }

    /// The decode of the design in flight could not read its pictures. It stays `Loading`
    /// and is planned again after the next of [`RETRY_DELAYS`]; after the last one it is
    /// forgotten, so the next lookup reads it afresh. A design invalidated meanwhile is left
    /// alone.
    fn read_failed(&mut self, entry_id: i64, now: Instant) {
        self.in_flight = None;
        if std::mem::take(&mut self.in_flight_stale) {
            return;
        }
        let tries = self.retries.get(&entry_id).map_or(0, |retry| retry.tries);
        if let Some(&delay) = RETRY_DELAYS.get(tries) {
            let retry = Retry {
                tries: tries + 1,
                due: now + delay,
            };
            self.retries.insert(entry_id, retry);
        } else {
            self.retries.remove(&entry_id);
            self.remove_entry(entry_id);
        }
    }

    /// Removes the least recently looked-up design with pictures while more than `limit`
    /// bytes are held, always keeping the newest one. Entries without pixels free nothing and
    /// stay.
    fn evict_to_capacity(&mut self, limit: usize) {
        while self.held_bytes > limit
            && self.by_age.len() > 1
            && let Some((_, &oldest)) = self.by_age.first_key_value()
        {
            self.remove_entry(oldest);
        }
    }

    /// Drops everything known about `entry_id` so the next lookup decodes it afresh, and
    /// marks a decode of it that is running right now as stale.
    fn forget(&mut self, entry_id: i64) {
        self.remove_entry(entry_id);
        self.retries.remove(&entry_id);
        self.queue.retain(|&queued| queued != entry_id);
        if self.in_flight == Some(entry_id) {
            self.in_flight_stale = true;
        }
    }

    /// [`Self::forget`] for each of `entry_ids`; every other design keeps its pictures.
    fn forget_all(&mut self, entry_ids: &[i64]) {
        for &entry_id in entry_ids {
            self.forget(entry_id);
        }
    }
}

/// The state, its decoder wake-up and the pending-bump flag.
struct Shared {
    state: Mutex<State>,
    /// Signalled when a request is queued or the cache is closed.
    wake: Condvar,
    /// Pending from the first finished decode until the timer it armed fires, so a burst
    /// of completions arms one timer.
    bump_gate: Arc<RedrawGate<()>>,
}

impl Shared {
    fn new() -> Self {
        Self {
            state: Mutex::new(State::default()),
            wake: Condvar::new(),
            bump_gate: Arc::new(RedrawGate::new()),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The row callback's entry point; wakes the decoder when it queued a request.
    fn lookup(&self, entry_id: i64) -> Lookup {
        let found = self.lock().lookup_or_enqueue(entry_id);
        if matches!(found, Lookup::Requested) {
            self.wake.notify_one();
        }
        found
    }

    /// Blocks the decoder until a request is queued or a retry is due; `None` once the cache
    /// is closed.
    fn next_request(&self) -> Option<i64> {
        let mut state = self.lock();
        loop {
            if state.closed {
                return None;
            }
            match state.begin_next(Instant::now()) {
                Next::Work(entry_id) => return Some(entry_id),
                Next::Wait(None) => {
                    state = self
                        .wake
                        .wait(state)
                        .unwrap_or_else(PoisonError::into_inner);
                }
                Next::Wait(Some(pause)) => {
                    state = self
                        .wake
                        .wait_timeout(state, pause)
                        .unwrap_or_else(PoisonError::into_inner)
                        .0;
                }
            }
        }
    }

    fn finish(&self, entry_id: i64, front: Option<Pixels>, top: Option<Pixels>) {
        self.lock().store_decoded(entry_id, front, top);
    }

    fn read_failed(&self, entry_id: i64) {
        self.lock().read_failed(entry_id, Instant::now());
    }

    fn close(&self) {
        self.lock().closed = true;
        self.wake.notify_all();
    }
}

/// Closes the cache when the row callback holding it is dropped, which ends the decoder
/// thread.
struct CloseOnDrop(Arc<Shared>);

impl CloseOnDrop {
    fn shared(&self) -> &Shared {
        &self.0
    }
}

impl Drop for CloseOnDrop {
    fn drop(&mut self) {
        self.0.close();
    }
}

/// The decoded-thumbnail cache `diagram_list.slint` reads; shared with the preview batch
/// so a freshly saved preview replaces the stale entry. Cheap to clone (a shared handle).
#[derive(Clone)]
pub struct PreviewThumbnailCache(Arc<Shared>);

impl PreviewThumbnailCache {
    /// Drops `entry_id`'s cached thumbnails and schedules a `preview_cache_version`
    /// bump, so the visible rows re-query and the next `get_preview_thumbnails` for that
    /// id re-decodes from the database. Safe to call from any thread: the cache is
    /// behind a mutex and the Slint property write is deferred to the event loop.
    pub fn invalidate(&self, ui_weak: &slint::Weak<MainWindow>, entry_id: i64) {
        self.0.lock().forget(entry_id);
        request_version_bump(&self.0, ui_weak);
    }
}

#[cfg(test)]
impl PreviewThumbnailCache {
    /// A cache with no decoder thread and no window, for tests that build a preview batch's
    /// `LaneShared`.
    pub(in crate::gui::batch) fn for_tests() -> Self {
        Self(Arc::new(Shared::new()))
    }
}

crate::gui::window_local::window_local! {
    /// The timer armed by [`arm_bump_timer`]; kept here so it stays alive until it fires.
    /// UI-thread-only.
    static BUMP_TIMER: Option<slint::Timer>, holds: Option::is_some;

    /// The window's cache. Dropping its owner ends the decoder thread.
    static CURRENT: Option<CloseOnDrop>, holds: Option::is_some;
}

/// Evicts an entry after its replacement or deletion committed with its persisted caches.
pub(in crate::gui) fn invalidate_committed(ui: &MainWindow, id: i64) {
    CURRENT.with(|current| {
        if let Some(cache) = current.as_ref() {
            PreviewThumbnailCache(Arc::clone(&cache.0)).invalidate(&ui.as_weak(), id);
        }
    });
}

/// [`invalidate_committed`] for many designs, with one lock and one version bump. Without a
/// cache or without an id it does nothing. UI thread only.
pub(in crate::gui) fn invalidate_all(ui: &MainWindow, entry_ids: &[i64]) {
    if entry_ids.is_empty() {
        return;
    }
    CURRENT.with(|current| {
        if let Some(cache) = current.as_ref() {
            cache.0.lock().forget_all(entry_ids);
            request_version_bump(&cache.0, &ui.as_weak());
        }
    });
}

/// Forces every visible row's thumbnail lookup to re-evaluate. UI thread only.
fn bump_cache_version(ui: &MainWindow) {
    let library = ui.global::<LibraryModel>();
    library.set_preview_cache_version(library.get_preview_cache_version() + 1);
}

/// Asks for a `preview_cache_version` bump within [`VERSION_BUMP_INTERVAL`]. A request
/// made while one is already pending is absorbed by it. Any thread.
fn request_version_bump(shared: &Arc<Shared>, ui_weak: &slint::Weak<MainWindow>) {
    let mut enqueue = {
        let shared = Arc::clone(shared);
        let ui_weak = ui_weak.clone();
        move || {
            let shared_for_timer = Arc::clone(&shared);
            ui_weak
                .upgrade_in_event_loop(move |ui| arm_bump_timer(&ui, shared_for_timer))
                .map_err(EnqueueError::from)
        }
    };
    if let Some(retry) = shared.bump_gate.post((), &mut enqueue) {
        retry_in_background(&shared.bump_gate, retry, enqueue);
    }
}

/// Starts the one-shot timer whose firing performs the bump. UI thread only.
fn arm_bump_timer(ui: &MainWindow, shared: Arc<Shared>) {
    let ui_weak = ui.as_weak();
    let timer = slint::Timer::default();
    timer.start(
        slint::TimerMode::SingleShot,
        VERSION_BUMP_INTERVAL,
        move || {
            // Cleared BEFORE bumping: a decode finishing from here on arms a fresh timer
            // instead of being absorbed by one that has already re-evaluated the rows.
            shared.bump_gate.take();
            if let Some(ui) = ui_weak.upgrade() {
                bump_cache_version(&ui);
            }
        },
    );
    BUMP_TIMER.set(Some(timer));
}

/// The decoder thread's loop: one design at a time, newest request first.
fn run_decoder(shared: &Arc<Shared>, db: &Mutex<Database>, ui_weak: &slint::Weak<MainWindow>) {
    while let Some(entry_id) = shared.next_request() {
        // The shared database lock is held for this one read only, never across the
        // decode, so the UI thread and other readers interleave between designs.
        let read = db
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_preview_images(entry_id);
        let images = match read {
            Ok(images) => images,
            Err(e) => {
                warn!("could not read the preview pictures of entry {entry_id}: {e}");
                shared.read_failed(entry_id);
                continue;
            }
        };
        let (front, top) = decode_or_nothing(
            images.front.as_deref(),
            images.top.as_deref(),
            decode_to_pixel_buffer,
        );
        shared.finish(entry_id, front, top);
        request_version_bump(shared, ui_weak);
    }
}

/// Registers the `LibraryModel.get_preview_thumbnails` callback.
///
/// The cache lives as long as the window and keeps at most [`MAX_CACHED_BYTES`] of decoded pixels.
/// Returns the shared handle so the preview batch can invalidate an entry (via
/// [`PreviewThumbnailCache::invalidate`]) after saving new previews.
pub fn setup_preview_thumbnail_callback(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
) -> PreviewThumbnailCache {
    let shared = Arc::new(Shared::new());
    let handle = PreviewThumbnailCache(Arc::clone(&shared));
    CURRENT.set(Some(CloseOnDrop(Arc::clone(&shared))));

    let decoder_shared = Arc::clone(&shared);
    let db = Arc::clone(db);
    let ui_weak = ui.as_weak();
    start_or_tell(
        "preview-image-decoder",
        &ui.as_weak(),
        |ui, error| {
            show_toast(
                ui,
                &refusal_sentence("The library previews cannot be shown", error),
                MessageKind::Error,
            );
        },
        move || run_decoder(&decoder_shared, &db, &ui_weak),
    );

    let lifetime = CloseOnDrop(shared);
    let source_window = ui.as_weak();
    // `_cache_version` exists only so the Slint call expression reads
    // `preview_cache_version`, driving re-evaluation on a cache update; unused here.
    ui.global::<LibraryModel>()
        .on_get_preview_thumbnails(move |id: i32, _cache_version: i32| {
            if source_window.upgrade().is_none_or(|ui| {
                ui.global::<crate::RemoteWorkerModel>()
                    .get_library_is_remote()
            }) {
                return PreviewThumbnails::default();
            }
            match lifetime.shared().lookup(i64::from(id)) {
                Lookup::Ready { front, top } => to_slint_thumbnails(front.as_ref(), top.as_ref()),
                Lookup::Loading | Lookup::Requested => PreviewThumbnails::default(),
            }
        });
    handle
}

/// Decodes the two stored pictures of a design. A decoder that panics gives neither, and the
/// decoder thread goes on.
fn decode_or_nothing(
    front: Option<&[u8]>,
    top: Option<&[u8]>,
    decode: impl Fn(&[u8]) -> Option<Pixels>,
) -> (Option<Pixels>, Option<Pixels>) {
    guarded("a preview image", || {
        (front.and_then(&decode), top.and_then(&decode))
    })
    .unwrap_or_default()
}

/// Decodes `png` into an RGBA8 `SharedPixelBuffer`, or `None` on any decode failure --
/// treated by [`setup_preview_thumbnail_callback`] exactly like "never generated".
fn decode_to_pixel_buffer(png: &[u8]) -> Option<Pixels> {
    let decoded = image::load_from_memory(png).ok()?.to_rgba8();
    let (width, height) = decoded.dimensions();
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(width, height);
    let dst: &mut [Rgba8Pixel] = buffer.make_mut_slice();
    let src: &[Rgba8Pixel] = bytemuck::cast_slice(decoded.as_raw());
    dst.copy_from_slice(src);
    Some(buffer)
}

fn to_slint_thumbnails(front: Option<&Pixels>, top: Option<&Pixels>) -> PreviewThumbnails {
    PreviewThumbnails {
        front: front.map_or_else(slint::Image::default, |buf| {
            crate::bridge::pixel_buffer::rgba_image(buf.clone())
        }),
        top: top.map_or_else(slint::Image::default, |buf| {
            crate::bridge::pixel_buffer::rgba_image(buf.clone())
        }),
        has_front: front.is_some(),
        has_top: top.is_some(),
    }
}

#[cfg(test)]
mod tests;
