//! The script of a batched run: a connection, a single-picture renderer, a clock and a pause
//! over a library of designs. No test sleeps: the clock and the pause are the script's.
//!
//! All counts start at 1 and run over all connections; the last entry of
//! [`Script::dials`] and of [`Script::replies`] repeats.

use super::{
    super::{LaneHealth, RemoteSide, run_remote_lane_with},
    BatchExit, BatchLink, RemoteIo, run_batch_loop,
};
use budget::request_budget;
use crate::{
    MainWindow,
    bridge::{
        preview_render::PreviewView,
        preview_wait::RemoteShortfall,
        remote::{
            RemoteRefusal,
            remote_render::{BatchEvent, RemoteError},
        },
    },
    gui::batch::{
        batch_queue::WorkQueue,
        preview::{
            engine::{
                BatchContext, LaneShared, LiveProgress, PreviewItem, ResolvedDesign,
                test_lane::LaneParts, update_remote,
            },
            wiring::PreviewBatchOutcome,
        },
        test_records::{design_file_text, store_titled_design_file},
    },
    settings::WorkerSettings,
};
use pleochroma::optics::raytracer::FrameSolveReport;
use pleochroma_cut_core::material::MaterialSelection;
use pleochroma_net::messages::{BatchItem, error_codes};
use pleochroma_vault::{db::sqlite::Database, model::material_match::RiPresetCandidate};
use slint::Weak;
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeSet, VecDeque},
    io,
    panic::{AssertUnwindSafe, catch_unwind},
    rc::Rc,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

mod budget;
mod plan;

pub(super) use plan::{CancelAt, Dial, End, OnCancel, Pictures, Reply, Script, Single};

/// One picture of the batch: design index and view.
pub(super) type Picture = (usize, PreviewView);

/// The stored front and top picture of one design.
pub(super) type StoredPictures = (Option<Vec<u8>>, Option<Vec<u8>>);

/// What a run left behind.
pub(super) struct Ran {
    /// `None` when the run unwound, or for [`run_lane`].
    pub exit: Option<BatchExit>,
    /// The consecutive failures at the end; 0 for [`run_lane`].
    pub failures: u32,
    pub all: Vec<Picture>,
    /// The local lane's retry pile.
    pub pile: Vec<Picture>,
    pub pool: Vec<Picture>,
    pub stored: Vec<StoredPictures>,
    pub outcome: PreviewBatchOutcome,
    pub in_flight: u32,
    pub dials: usize,
    /// The size of each request.
    pub requests: Vec<usize>,
    /// The polls made before each request.
    pub sent_at: Vec<usize>,
    /// The remote status line before each poll.
    pub titles: Vec<String>,
    pub pool_at_poll: Vec<usize>,
    pub cancels: Vec<u32>,
    pub pauses: Vec<Duration>,
    /// `"Design n:View"` of every single-picture request.
    pub singles: Vec<String>,
    /// What the run told its `met` closure.
    pub met: Vec<bool>,
    /// The pictures in the pool each time it told it.
    pub pool_at_met: Vec<usize>,
}

impl Ran {
    /// Pile, pool and stored pictures together: equal to `all` when nothing is lost or
    /// doubled.
    pub fn accounted(&self) -> Vec<Picture> {
        let mut pictures: Vec<Picture> = self.pile.iter().chain(&self.pool).copied().collect();
        for (design, (front, top)) in self.stored.iter().enumerate() {
            if front.is_some() {
                pictures.push((design, PreviewView::Front));
            }
            if top.is_some() {
                pictures.push((design, PreviewView::Top));
            }
        }
        sorted(pictures)
    }
}

/// By design, `Front` before `Top`.
fn sorted(mut pictures: Vec<Picture>) -> Vec<Picture> {
    pictures.sort_by_key(|&(design, view)| (design, view != PreviewView::Front));
    pictures
}

/// The picture the scripted batch connection answers with: 8 x 8, the size of
/// `BatchContext::for_tests`.
pub(super) fn batch_answer() -> Vec<u8> {
    pleochroma::render_setup::encode_preview_png(8, 8, &[glam::Vec3::splat(0.5); 64], 1)
        .expect("an 8 x 8 picture encodes")
}

/// A library of `designs` stored designs titled "Design 0", "Design 1", ... and their ids.
pub(super) fn library(designs: usize) -> (Mutex<Database>, Vec<i64>) {
    let db = Database::new(Some(":memory:")).expect("in-memory database opens");
    let file = design_file_text(MaterialSelection::none(), None, None);
    let ids = (0..designs)
        .map(|n| {
            store_titled_design_file(
                &db,
                &format!("Design {n}"),
                &format!("d{n}.psdd"),
                file.clone().into_bytes(),
            )
        })
        .collect();
    (Mutex::new(db), ids)
}

/// The one built-in candidate the scripted designs pick from.
pub(super) fn quartz() -> [RiPresetCandidate; 1] {
    [RiPresetCandidate {
        name: "Quartz".to_string(),
        refractive_index: 1.545,
    }]
}

/// A connection of its own over `parts` that nothing has been sent on.
pub(super) fn idle_link(parts: &LaneParts) -> Box<dyn BatchLink> {
    Box::new(Link {
        world: World::new(&Script::new(2), parts),
        dial: Dial::Accepted,
        open: Vec::new(),
    })
}

/// Runs the batched mode alone.
pub(super) fn run_batch(script: &Script) -> Ran {
    drive(script, false)
}

/// Runs one whole dispatcher (`run_remote_lane_with`).
pub(super) fn run_lane(script: &Script) -> Ran {
    drive(script, true)
}

/// What the run did to the scripted world.
#[derive(Default)]
struct Log {
    dials: usize,
    polls: usize,
    requests: Vec<usize>,
    sent_at: Vec<usize>,
    titles: Vec<String>,
    pool_at_poll: Vec<usize>,
    cancels: Vec<u32>,
    pauses: Vec<Duration>,
    singles: Vec<String>,
    met: Vec<bool>,
    pool_at_met: Vec<usize>,
}

/// The scripted world one run lives in.
struct World {
    script: Script,
    cancel: Arc<AtomicBool>,
    progress: Arc<Mutex<LiveProgress>>,
    queue: Arc<WorkQueue<PreviewItem>>,
    base: Instant,
    offset: Cell<Duration>,
    log: RefCell<Log>,
}

impl World {
    fn new(script: &Script, parts: &LaneParts) -> Rc<Self> {
        Rc::new(Self {
            script: script.clone(),
            cancel: Arc::clone(&parts.cancel),
            progress: Arc::clone(&parts.progress),
            queue: Arc::clone(&parts.queue),
            base: Instant::now(),
            offset: Cell::new(Duration::ZERO),
            log: RefCell::new(Log::default()),
        })
    }

    fn now(&self) -> Instant {
        self.base + self.offset.get()
    }

    fn advance(&self, by: Duration) {
        self.offset.set(self.offset.get() + by);
    }

    /// Raises the Cancel when it is due `at`; `true` when it was.
    fn due(&self, at: CancelAt) -> bool {
        let due = self.script.cancel_at == Some(at);
        if due {
            self.cancel.store(true, Ordering::Relaxed);
        }
        due
    }

    fn dial(world: &Rc<Self>) -> Result<Box<dyn BatchLink>, RemoteError> {
        let number = {
            let mut log = world.log.borrow_mut();
            log.dials += 1;
            log.dials
        };
        if world.due(CancelAt::Dial(number)) {
            return Err(RemoteError::Io(io::ErrorKind::Interrupted.into()));
        }
        match nth(&world.script.dials, number) {
            Dial::Refused => Err(RemoteError::Io(io::Error::new(
                io::ErrorKind::ConnectionRefused,
                "nobody listens",
            ))),
            dial => Ok(Box::new(Link {
                world: Rc::clone(world),
                dial,
                open: Vec::new(),
            })),
        }
    }

    /// The pause after a failure: nothing when `stop` already says so.
    fn pause(&self, total: Duration, stop: &dyn Fn() -> bool) {
        if stop() {
            return;
        }
        let number = {
            let mut log = self.log.borrow_mut();
            log.pauses.push(total);
            log.pauses.len()
        };
        self.due(CancelAt::Pause(number));
        self.advance(total);
    }

    fn render(
        &self,
        design: &ResolvedDesign,
        view: PreviewView,
    ) -> Result<(Vec<u8>, FrameSolveReport), RemoteShortfall> {
        let picture = format!("{}:{view:?}", design.title);
        let number = {
            let mut log = self.log.borrow_mut();
            log.singles.push(picture.clone());
            log.singles.len()
        };
        if self.due(CancelAt::Single(number)) {
            return Err(RemoteShortfall::Cancelled);
        }
        match self.script.single {
            Single::Renders => {
                let mut lost = FrameSolveReport::default();
                if self.script.pictures != Pictures::Good {
                    lost.add_counts(1, 1);
                }
                Ok((picture.into_bytes(), lost))
            }
            Single::Unsupported => Err(RemoteShortfall::Unsupported("not here".to_owned())),
            Single::Fails => Err(RemoteShortfall::Failed(
                "the single request failed".to_owned(),
            )),
            Single::Refused => Err(RemoteShortfall::Refused(
                RemoteRefusal::UnrepresentableInclusions,
            )),
        }
    }
}

/// Entry `number` (from 1) of a script list whose last entry repeats.
fn nth<T: Copy>(list: &[T], number: usize) -> T {
    list[number.min(list.len()) - 1]
}

/// What a request delivers, one step per poll.
enum Step {
    Event(BatchEvent),
    Lost,
    Panic,
}

/// One request the connection has not ended.
struct Open {
    batch_id: u32,
    first_item: u32,
    /// The request delivers once more polls than this were made.
    ready_after: usize,
    steps: VecDeque<Step>,
}

struct Link {
    world: Rc<World>,
    dial: Dial,
    open: Vec<Open>,
}

impl Link {
    fn picture(&self, batch_id: u32, item_id: u32, empty: bool) -> Step {
        Step::Event(BatchEvent::ItemDone {
            batch_id,
            item_id,
            samples_done: 1,
            png: if empty { Vec::new() } else { batch_answer() },
            lost_light: self.world.script.pictures != Pictures::Good,
        })
    }

    fn done(batch_id: u32, cancelled: bool) -> Step {
        Step::Event(BatchEvent::BatchDone {
            batch_id,
            cancelled,
        })
    }

    /// The steps of request `number`, which carries `items`.
    fn steps(
        &self,
        number: usize,
        batch_id: u32,
        items: &[BatchItem],
        answered: usize,
        end: End,
    ) -> VecDeque<Step> {
        let first_empty = number == 1 && self.world.script.pictures == Pictures::FirstEmpty;
        let mut steps: VecDeque<Step> = items
            .iter()
            .take(answered)
            .enumerate()
            .map(|(index, item)| {
                self.picture(batch_id, item.item_id, first_empty && index == 0)
            })
            .collect();
        let refused = |batch_id, code| {
            Step::Event(BatchEvent::Refused {
                batch_id,
                code,
                message: "refused by the script".to_owned(),
            })
        };
        steps.push_back(match end {
            End::Done => Self::done(batch_id, false),
            End::Refused(code) => refused(Some(batch_id), code),
            End::ConnectionRefused => refused(None, error_codes::VALIDATION_FAILED),
            End::ConnectionLost => Step::Lost,
            End::WorkerCancelled => Self::done(batch_id, true),
            End::Panic => Step::Panic,
        });
        steps
    }
}

impl BatchLink for Link {
    fn takes_batches(&self) -> bool {
        !matches!(self.dial, Dial::TakesNoBatches)
    }

    fn streams_batches(&self) -> bool {
        self.world.script.streams_batches
    }

    fn batch_credits(&self) -> u16 {
        self.world.script.credits
    }

    fn takes_zoning(&self) -> bool {
        true
    }

    fn send(&mut self, items: Vec<BatchItem>) -> Result<u32, RemoteError> {
        let (number, polls) = {
            let mut log = self.world.log.borrow_mut();
            let polls = log.polls;
            log.requests.push(items.len());
            log.sent_at.push(polls);
            (log.requests.len(), polls)
        };
        self.world.due(CancelAt::Send(number));
        match nth(&self.world.script.replies, number) {
            Reply::SendFails => Err(RemoteError::Io(io::Error::new(
                io::ErrorKind::TimedOut,
                "the send stalled",
            ))),
            Reply::NotSent => Err(RemoteError::RequestRefused(
                "the request is too large".to_owned(),
            )),
            Reply::Batch {
                quiet,
                answered,
                end,
            } => {
                let batch_id = u32::try_from(number).expect("a few sends");
                let steps = self.steps(number, batch_id, &items, answered, end);
                self.open.push(Open {
                    batch_id,
                    first_item: items.first().map_or(0, |item| item.item_id),
                    ready_after: polls.saturating_add(quiet),
                    steps,
                });
                Ok(batch_id)
            }
        }
    }

    fn cancel(&mut self, batch_id: u32) -> Result<(), RemoteError> {
        self.world.log.borrow_mut().cancels.push(batch_id);
        let Some(index) = self.open.iter().position(|o| o.batch_id == batch_id) else {
            return Ok(());
        };
        let done = Self::done(batch_id, true);
        let steps = match self.world.script.on_cancel {
            OnCancel::Acks => VecDeque::from([done]),
            OnCancel::Silent => VecDeque::new(),
            OnCancel::PictureThenAck => VecDeque::from([
                self.picture(batch_id, self.open[index].first_item, false),
                done,
            ]),
        };
        self.open[index].ready_after = 0;
        self.open[index].steps = steps;
        Ok(())
    }

    fn poll(&mut self, _timeout: Duration) -> Result<Option<BatchEvent>, RemoteError> {
        let mut title = String::new();
        update_remote(&self.world.progress, |remote| {
            remote.title().clone_into(&mut title);
        });
        let polls = {
            let mut log = self.world.log.borrow_mut();
            log.titles.push(title);
            log.pool_at_poll.push(self.world.queue.shared_len());
            log.polls += 1;
            log.polls
        };
        self.world.advance(self.world.script.step);
        self.world.due(CancelAt::Poll(polls));
        let ready = self
            .open
            .iter()
            .position(|o| polls > o.ready_after && !o.steps.is_empty());
        let Some(index) = ready else {
            return Ok(Some(BatchEvent::Heartbeat {
                samples_done: 5,
                rows_done: 0,
            }));
        };
        let step = self.open[index].steps.pop_front();
        if self.open[index].steps.is_empty() {
            self.open.remove(index);
        }
        match step {
            Some(Step::Event(event)) => Ok(Some(event)),
            Some(Step::Lost) => Err(RemoteError::Io(io::ErrorKind::ConnectionReset.into())),
            Some(Step::Panic) => panic!("the connection died"),
            None => Ok(None),
        }
    }

    fn outstanding(&self) -> usize {
        self.open.len()
    }
}

/// Stores a front and a top picture for a design, as an earlier batch left them.
fn store_old_pair(db: &Mutex<Database>, id: i64) {
    let guard = db.lock().unwrap_or_else(PoisonError::into_inner);
    let stamp = guard.entry_updated_at(id).expect("the entry reads");
    let stored = guard
        .save_preview_images(id, Some(b"old front"), Some(b"old top"), 1, "old", stamp)
        .expect("the pair is written");
    drop(guard);
    assert!(stored);
}

fn drive(script: &Script, whole_lane: bool) -> Ran {
    let (db, ids) = library(script.designs);
    if script.prior_pair {
        store_old_pair(&db, ids[0]);
    }
    let candidates = quartz();
    let angle_table_entries = Mutex::new(BTreeSet::new());
    let ctx = BatchContext {
        material_candidates: &candidates,
        ..BatchContext::for_tests(&db, &angle_table_entries)
    };
    let parts = LaneParts::new(&ids);
    if script.cancel_at == Some(CancelAt::Start) {
        parts.cancel.store(true, Ordering::Relaxed);
    }
    let shared = LaneShared {
        remote_batch_size: script.batch_size,
        ..parts.shared(&ctx)
    };
    if let Some(why) = script.over_before {
        shared
            .remote_over
            .set(why.to_owned())
            .expect("nobody gave the remote up yet");
    }
    let budget = request_budget(&ctx, ids[0], script.room_for);
    let world = World::new(script, &parts);
    let connect = |_: &WorkerSettings, _: &AtomicBool| World::dial(&world);
    let render = |_: &BatchContext<'_>,
                  _: &WorkerSettings,
                  design: &ResolvedDesign,
                  view: PreviewView,
                  _: &AtomicBool|
     -> Result<(Vec<u8>, FrameSolveReport), RemoteShortfall> {
        world.render(design, view)
    };
    let clock = || world.now();
    let pause = |total: Duration, stop: &dyn Fn() -> bool| world.pause(total, stop);
    let met = |streams: bool| {
        let mut log = world.log.borrow_mut();
        log.met.push(streams);
        log.pool_at_met.push(world.queue.shared_len());
    };
    let io = RemoteIo {
        connect: &connect,
        render: &render,
        clock: &clock,
        pause: &pause,
        request_budget: budget,
    };
    let worker = WorkerSettings::default();
    let side = RemoteSide {
        worker: &worker,
        fallback_to_local: script.fallback_to_local,
    };
    let ui_weak = Weak::<MainWindow>::default();
    let (exit, failures) = if whole_lane {
        let dispatcher = shared.queue.may_return();
        run_remote_lane_with(&shared, &ui_weak, side, Some(&met), dispatcher, io);
        assert_eq!(shared.queue.returns_open(), 0, "the dispatcher counted out");
        (None, 0)
    } else {
        let mut health = LaneHealth::default();
        let exit = catch_unwind(AssertUnwindSafe(|| {
            run_batch_loop(&shared, &ui_weak, side, &mut health, Some(&met), io)
        }))
        .ok();
        (exit, health.backoff.consecutive_failures())
    };
    let remote_over = shared.remote_over.get().cloned();
    collect(&world, &parts, &db, &ids, exit, failures, remote_over)
}

/// Reads what the run left in the queue, the library and the status.
fn collect(
    world: &World,
    parts: &LaneParts,
    db: &Mutex<Database>,
    ids: &[i64],
    exit: Option<BatchExit>,
    failures: u32,
    remote_over: Option<String>,
) -> Ran {
    let picture = |item: PreviewItem| {
        let design = ids
            .iter()
            .position(|&id| id == item.entry_id)
            .expect("an item of the batch");
        (design, item.view)
    };
    // The pool first: a local claim falls back to it once the retry pile is empty.
    let mut pool = Vec::new();
    while !parts.queue.shared_is_empty() {
        pool.extend(parts.queue.claim_shared().map(picture));
    }
    let mut pile = Vec::new();
    while let Some(item) = parts.queue.claim_local() {
        pile.push(picture(item));
    }
    let all = sorted(
        (0..ids.len())
            .flat_map(|design| [(design, PreviewView::Front), (design, PreviewView::Top)])
            .collect(),
    );
    let guard = db.lock().unwrap_or_else(PoisonError::into_inner);
    let stored = ids
        .iter()
        .map(|&id| {
            let images = guard.get_preview_images(id).expect("the row reads");
            (images.front, images.top)
        })
        .collect();
    drop(guard);
    let mut in_flight = 0;
    update_remote(&parts.progress, |remote| in_flight = remote.in_flight());
    let log = world.log.take();
    let completed = parts
        .progress
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .completed();
    let designs = u32::try_from(ids.len()).expect("a test holds few designs");
    Ran {
        exit,
        failures,
        all,
        pile: sorted(pile),
        pool: sorted(pool),
        stored,
        outcome: PreviewBatchOutcome {
            not_reached: designs.saturating_sub(completed),
            remote_over,
            ..PreviewBatchOutcome::from_tally(&parts.tally, 0, false)
        },
        in_flight,
        dials: log.dials,
        requests: log.requests,
        sent_at: log.sent_at,
        titles: log.titles,
        pool_at_poll: log.pool_at_poll,
        cancels: log.cancels,
        pauses: log.pauses,
        singles: log.singles,
        met: log.met,
        pool_at_met: log.pool_at_met,
    }
}
