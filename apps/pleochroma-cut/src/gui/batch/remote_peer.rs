//! What the batches know about their one remote: whether it answers, how many requests it takes
//! at once, and what becomes of a design that came back without a result.
//!
//! A [`RemotePeer`] exists once per batch and every dispatcher asks it before it claims a design
//! ([`RemotePeer::next_turn`]). A coordinator that is busy is waited for: the number of requests in
//! flight falls with each such answer and rises again by one after each pause. Failures of one
//! moment (every request cut off by one lost connection) count once, and after a failure one
//! design at a time tests the remote.

use super::remote_backoff::{
    REMOTE_SIT_OUT, REMOTE_SIT_OUT_AFTER, RemoteBackoff,
};
use crate::bridge::remote::remote_render::RemoteError;
use pleochroma_net::{
    client::ClientError,
    messages::{ErrorMsg, error_codes},
};
use std::{
    collections::BTreeSet,
    mem,
    sync::{Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

/// How long the dispatchers wait after the coordinator said it is busy.
const BUSY_PAUSE: Duration = Duration::from_secs(15);

/// How often a dispatcher looks again while another one tests a remote that failed.
const PROBE_LOOK: Duration = Duration::from_millis(500);

/// Failures in a row after which a batch without local lanes gives up a remote it never reached.
const FIRST_CONTACT_TRIES: u32 = 2;

/// Why a design sent to the remote came back without a result. Each holds the reason as a clause.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shortfall {
    /// The coordinator can take nothing more just now: over as soon as a worker is idle.
    Busy(String),
    /// The remote answered that it cannot do this one design.
    Refused(String),
    /// Nothing was sent: no connection, or no computer behind it that can render.
    Unreachable(String),
    /// The request was sent and no usable answer came back.
    Lost(String),
    /// This remote can never take a request of this kind: another build.
    Unfit(String),
}

impl Shortfall {
    /// The reason, as a clause.
    #[must_use]
    pub fn why(&self) -> &str {
        match self {
            Self::Busy(why)
            | Self::Refused(why)
            | Self::Unreachable(why)
            | Self::Lost(why)
            | Self::Unfit(why) => why,
        }
    }

    /// A coordinator with no computer behind it that can render.
    #[must_use]
    pub fn no_capacity() -> Self {
        Self::Unreachable("it has no computer that can render right now".to_owned())
    }
}

/// What the error reply `error` means for the request; `zoned` says whether its material has
/// color zones.
#[must_use]
pub fn of_error_reply(error: &ErrorMsg, zoned: bool) -> Shortfall {
    let (code, message) = (error.code, &error.message);
    let why = match code {
        error_codes::NO_RENDER_CAPACITY => {
            format!("the coordinator has no idle worker just now, so try again later ({message})")
        }
        error_codes::REQUEST_IN_FLIGHT | error_codes::CONNECTION_LIMIT_REACHED => format!(
            "the coordinator takes no further request just now, so try again later ({message})"
        ),
        error_codes::VALIDATION_FAILED => {
            format!("the coordinator found the request invalid (code {code}): {message}")
        }
        _ => format!("the coordinator refused the request (code {code}): {message}"),
    };
    match code {
        error_codes::NO_RENDER_CAPACITY
        | error_codes::REQUEST_IN_FLIGHT
        | error_codes::CONNECTION_LIMIT_REACHED => Shortfall::Busy(why),
        error_codes::VALIDATION_FAILED | error_codes::TRACE_PANIC => Shortfall::Refused(why),
        // Zones are this design's own; without them the refusal holds for every design.
        error_codes::UNSUPPORTED_REQUEST if zoned => Shortfall::Refused(why),
        error_codes::UNSUPPORTED_REQUEST => Shortfall::Unfit(why),
        _ => Shortfall::Lost(why),
    }
}

/// What a connection that could not be made means for the request.
#[must_use]
pub fn of_dial_error(error: &RemoteError) -> Shortfall {
    let why = format!("could not connect: {error}");
    let RemoteError::Client(client) = error else {
        return Shortfall::Unreachable(why);
    };
    match client {
        ClientError::Incompatible(_) => Shortfall::Unfit(why),
        ClientError::Refused(reply) => match reply.code {
            error_codes::BUILD_MISMATCH | error_codes::ROLE_REFUSED => Shortfall::Unfit(why),
            error_codes::CONNECTION_LIMIT_REACHED => Shortfall::Busy(why),
            _ => Shortfall::Unreachable(why),
        },
        _ => Shortfall::Unreachable(why),
    }
}

/// How many requests a busy coordinator takes, and when one more is tried.
struct Room {
    limit: u32,
    more_at: Instant,
}

#[derive(Default)]
struct PeerState {
    backoff: RemoteBackoff,
    /// Raised by every counted failure and every answer.
    epoch: u64,
    reached: bool,
    in_flight: u32,
    probing: bool,
    room: Option<Room>,
    told: bool,
    ended: Option<String>,
    /// The designs that lost one request already.
    lost_once: BTreeSet<i64>,
}

impl PeerState {
    /// The remote answered, whatever it said.
    const fn heard(&mut self) {
        self.backoff.record_success();
        self.reached = true;
        self.epoch = self.epoch.wrapping_add(1);
    }
}

/// The health of the remote of one batch, shared by all its dispatchers.
pub struct RemotePeer {
    fallback_to_local: bool,
    state: Mutex<PeerState>,
}

/// What a dispatcher may do now.
pub enum Turn<'a> {
    /// Claim a design and send it.
    Go(Attempt<'a>),
    /// Look again after this long.
    Wait(Duration),
    /// The remote was given up.
    Over,
}

/// One design's request, counted as in flight until it is dropped.
#[must_use]
pub struct Attempt<'a> {
    peer: &'a RemotePeer,
    epoch: u64,
    probe: bool,
}

/// Where a design that came back without a result goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Back {
    /// To the front of the shared pool: nothing was wrong with it.
    SharedPool,
    /// To the lanes of this computer.
    LocalLanes,
    /// It counts as failed.
    Failed,
}

impl Back {
    /// Where the design went, for the log.
    #[must_use]
    pub const fn place(self) -> &'static str {
        match self {
            Self::SharedPool => "back in the queue",
            Self::LocalLanes => "handed to the lanes of this computer",
            Self::Failed => "counted as failed",
        }
    }
}

/// What a shortfall leaves to do.
#[derive(Debug, PartialEq, Eq)]
pub struct Disposal {
    /// Where the design goes.
    pub back: Back,
    /// What the cutter is told, once per batch.
    pub notice: Option<Notice>,
}

/// What the cutter is told about the remote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    /// The remote is left alone for a while.
    SittingOut(String),
    /// The remote cannot be used for this batch.
    GivenUp(String),
}

impl Notice {
    /// The message; `work` says what this computer does alone ("traces the RI ranges").
    #[must_use]
    pub fn sentence(&self, work: &str) -> String {
        match self {
            Self::SittingOut(why) => format!(
                "The remote coordinator failed {REMOTE_SIT_OUT_AFTER} times in a row ({}). This \
                 computer {work} alone for {} minutes, then the coordinator is tried again.",
                why.trim_end_matches('.'),
                REMOTE_SIT_OUT.as_secs() / 60
            ),
            Self::GivenUp(why) => format!(
                "The remote coordinator cannot be used for this batch ({}). This computer {work} \
                 alone.",
                why.trim_end_matches('.')
            ),
        }
    }
}

impl RemotePeer {
    /// The remote of a batch; `fallback_to_local` says that lanes of this computer run beside it.
    #[must_use]
    pub fn new(fallback_to_local: bool) -> Self {
        Self {
            fallback_to_local,
            state: Mutex::new(PeerState::default()),
        }
    }

    /// Whether lanes of this computer run beside the remote.
    #[must_use]
    pub const fn has_local_lanes(&self) -> bool {
        self.fallback_to_local
    }

    fn lock(&self) -> MutexGuard<'_, PeerState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether a dispatcher may send a design at `now`.
    #[must_use]
    pub fn next_turn(&self, now: Instant) -> Turn<'_> {
        let mut state = self.lock();
        if state.ended.is_some() {
            return Turn::Over;
        }
        if let Some(delay) = state.backoff.wait_needed(now) {
            return Turn::Wait(delay);
        }
        let failing = state.backoff.consecutive_failures() > 0;
        if failing && state.probing {
            return Turn::Wait(PROBE_LOOK);
        }
        let in_flight = state.in_flight;
        if let Some(room) = &mut state.room
            && in_flight >= room.limit
        {
            if now < room.more_at {
                return Turn::Wait(room.more_at - now);
            }
            room.limit = room.limit.saturating_add(1);
            room.more_at = now + BUSY_PAUSE;
        }
        state.in_flight = state.in_flight.saturating_add(1);
        state.probing |= failing;
        Turn::Go(Attempt {
            peer: self,
            epoch: state.epoch,
            probe: failing,
        })
    }

    /// Why the remote was given up, when it was.
    #[must_use]
    pub fn ended(&self) -> Option<String> {
        self.lock().ended.clone()
    }

    /// The sentence for the summary of a batch that gave up its only side, else `""`.
    #[must_use]
    pub fn end_sentence(&self) -> String {
        match self.ended() {
            Some(why) if !self.fallback_to_local => format!(
                " The remote coordinator was given up: {}.",
                why.trim_end_matches('.')
            ),
            _ => String::new(),
        }
    }

    #[cfg(test)]
    pub(super) fn consecutive_failures(&self) -> u32 {
        self.lock().backoff.consecutive_failures()
    }

    #[cfg(test)]
    pub(super) fn in_flight(&self) -> u32 {
        self.lock().in_flight
    }
}

impl Attempt<'_> {
    /// The remote delivered a result.
    pub fn answered(self) {
        self.peer.lock().heard();
    }

    /// The design `entry_id` came back without a result.
    #[must_use]
    pub fn fell_short(self, entry_id: i64, short: &Shortfall, now: Instant) -> Disposal {
        let local = self.peer.fallback_to_local;
        let or_local = |other| if local { Back::LocalLanes } else { other };
        let mut state = self.peer.lock();
        let (back, notice) = match short {
            Shortfall::Busy(_) => {
                let limit = state.in_flight.saturating_sub(1);
                state.heard();
                state.room = Some(Room {
                    limit,
                    more_at: now + BUSY_PAUSE,
                });
                (Back::SharedPool, None)
            }
            Shortfall::Refused(_) => {
                state.heard();
                (or_local(Back::Failed), None)
            }
            Shortfall::Unreachable(why) => {
                let notice = self.count_failure(&mut state, why, now);
                (or_local(Back::SharedPool), notice)
            }
            Shortfall::Lost(why) => {
                state.reached = true;
                let notice = self.count_failure(&mut state, why, now);
                let back = if local {
                    Back::LocalLanes
                } else if state.lost_once.insert(entry_id) {
                    Back::SharedPool
                } else {
                    Back::Failed
                };
                (back, notice)
            }
            Shortfall::Unfit(why) => {
                state.ended = Some(why.clone());
                let notice = (local && !mem::replace(&mut state.told, true))
                    .then(|| Notice::GivenUp(why.clone()));
                (or_local(Back::SharedPool), notice)
            }
        };
        drop(state);
        Disposal { back, notice }
    }

    /// Counts a failure of the remote, unless one was counted or an answer came since this
    /// attempt began.
    fn count_failure(&self, state: &mut PeerState, why: &str, now: Instant) -> Option<Notice> {
        if self.epoch != state.epoch {
            return None;
        }
        state.backoff.record_failure(now);
        state.epoch = state.epoch.wrapping_add(1);
        if self.peer.fallback_to_local {
            return (state.backoff.sitting_out() && !mem::replace(&mut state.told, true))
                .then(|| Notice::SittingOut(why.to_owned()));
        }
        let tries = if state.reached {
            REMOTE_SIT_OUT_AFTER
        } else {
            FIRST_CONTACT_TRIES
        };
        if state.backoff.consecutive_failures() >= tries {
            state.ended = Some(why.to_owned());
        }
        None
    }
}

impl Drop for Attempt<'_> {
    fn drop(&mut self) {
        let mut state = self.peer.lock();
        state.in_flight = state.in_flight.saturating_sub(1);
        if self.probe {
            state.probing = false;
        }
    }
}

#[cfg(test)]
mod tests;
