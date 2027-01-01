//! What a test writes down before a run: the library's size, the connection's answers, the
//! moment of the Cancel and the pictures.

use std::time::Duration;

/// What a run is scripted against.
#[derive(Clone)]
pub(in super::super) struct Script {
    pub designs: usize,
    pub credits: u16,
    pub batch_size: usize,
    pub fallback_to_local: bool,
    pub streams_batches: bool,
    /// Design 0 has the stored pair "old front", "old top".
    pub prior_pair: bool,
    /// The scripted time of one poll.
    pub step: Duration,
    pub dials: Vec<Dial>,
    pub replies: Vec<Reply>,
    pub on_cancel: OnCancel,
    pub cancel_at: Option<CancelAt>,
    pub single: Single,
    pub pictures: Pictures,
    /// The request budget is this many items of Design 0; `Some(0)` is one byte, `None` the
    /// real budget.
    pub room_for: Option<usize>,
    /// The remote was already given up for this reason.
    pub over_before: Option<&'static str>,
}

impl Script {
    /// Eight credits, requests of ten, a local lane, 100 ms per poll, every request answered.
    pub fn new(designs: usize) -> Self {
        Self {
            designs,
            credits: 8,
            batch_size: 10,
            fallback_to_local: true,
            streams_batches: false,
            prior_pair: false,
            step: Duration::from_millis(100),
            dials: vec![Dial::Accepted],
            replies: vec![Reply::ALL],
            on_cancel: OnCancel::Acks,
            cancel_at: None,
            single: Single::Renders,
            pictures: Pictures::Good,
            room_for: None,
            over_before: None,
        }
    }
}

/// What one dial comes to.
#[derive(Clone, Copy)]
pub(in super::super) enum Dial {
    Accepted,
    /// The server grants no batch credits.
    TakesNoBatches,
    Refused,
}

/// What the connection does with one request.
#[derive(Clone, Copy)]
pub(in super::super) enum Reply {
    /// `quiet` polls without an answer, then `answered` pictures, one per poll, then the end.
    Batch {
        quiet: usize,
        answered: usize,
        end: End,
    },
    /// The write times out.
    SendFails,
    /// The request is refused on this computer, before anything is written.
    NotSent,
}

impl Reply {
    /// Every picture, then `BATCH_DONE`.
    pub const ALL: Self = Self::Batch {
        quiet: 0,
        answered: usize::MAX,
        end: End::Done,
    };
    /// No answer at all.
    pub const SILENT: Self = Self::Batch {
        quiet: usize::MAX,
        answered: 0,
        end: End::Done,
    };
}

/// How a request ends.
#[derive(Clone, Copy)]
pub(in super::super) enum End {
    Done,
    Refused(u32),
    /// A refusal that names no batch.
    ConnectionRefused,
    ConnectionLost,
    /// `BATCH_DONE (cancelled)` although nobody asked for it.
    WorkerCancelled,
    Panic,
}

/// What the connection answers to a Cancel.
#[derive(Clone, Copy)]
pub(in super::super) enum OnCancel {
    Acks,
    Silent,
    PictureThenAck,
}

/// When the cutter presses Cancel.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in super::super) enum CancelAt {
    Start,
    Dial(usize),
    Send(usize),
    Poll(usize),
    Pause(usize),
    Single(usize),
}

/// What the single-picture renderer does.
#[derive(Clone, Copy)]
pub(in super::super) enum Single {
    /// Renders the picture named by its design and view.
    Renders,
    Unsupported,
    /// The request fails.
    Fails,
    /// The picture may not be sent at all.
    Refused,
}

/// What the pictures are like.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in super::super) enum Pictures {
    Good,
    /// Every picture, batched and single, says it lost light.
    LostLight,
    /// As [`Self::LostLight`], and the first batched picture has no byte.
    FirstEmpty,
}
