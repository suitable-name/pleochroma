//! Test probe of the pose tracer: which cells were traced and delivered, by which thread.
//!
//! Every prepared evaluation carries its own probe, so requests on different evaluations never
//! see each other's work and no count is global or belongs to one thread.

use std::{
    cell::Cell,
    sync::{Mutex, MutexGuard, PoisonError},
    thread::ThreadId,
};

use super::PoseFrame;

thread_local! {
    /// Test probe: how many poses this thread has asked the tracer for.
    static POSES_ASKED: Cell<usize> = const { Cell::new(0) };
}

/// How many poses this thread has asked the tracer for, against any evaluation: the count for
/// a caller that prepares its stone itself and so keeps its probe out of reach.
pub(in crate::color::metrics) fn poses_on_this_thread() -> usize {
    POSES_ASKED.with(Cell::get)
}

/// The most cell events one probe keeps; a `48` x `48` pose makes 4,608.
const MAX_EVENTS: usize = 1 << 17;

/// Where in the trace a cell event was recorded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::color::metrics) enum PosePhase {
    /// A worker is about to run the chain of the cell.
    Traced,
    /// The calling thread is about to hand the cell to the sink.
    Delivered,
}

/// One cell of one pose in one phase.
#[derive(Clone, Copy, Debug)]
pub(in crate::color::metrics) struct CellEvent {
    pub(in crate::color::metrics) pose: PoseFrame,
    pub(in crate::color::metrics) row: u16,
    pub(in crate::color::metrics) column: u16,
    pub(in crate::color::metrics) phase: PosePhase,
    pub(in crate::color::metrics) thread: ThreadId,
}

#[derive(Default)]
struct PoseLog {
    requests: Vec<PoseFrame>,
    events: Vec<CellEvent>,
    dropped: usize,
}

/// The record of the poses traced against one evaluation.
#[derive(Default)]
pub(in crate::color::metrics) struct PoseProbe {
    log: Mutex<PoseLog>,
}

impl PoseProbe {
    fn log(&self) -> MutexGuard<'_, PoseLog> {
        self.log.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// One pose is about to be traced.
    pub(super) fn request(&self, pose: PoseFrame) {
        POSES_ASKED.with(|asked| asked.set(asked.get() + 1));
        self.log().requests.push(pose);
    }

    /// One cell of `pose` reached `phase` on the current thread.
    pub(super) fn cell(&self, pose: PoseFrame, row: u16, column: u16, phase: PosePhase) {
        let event = CellEvent {
            pose,
            row,
            column,
            phase,
            thread: std::thread::current().id(),
        };
        let mut log = self.log();
        if log.events.len() < MAX_EVENTS {
            log.events.push(event);
        } else {
            log.dropped += 1;
        }
    }

    /// The traced poses, in the order they were asked for.
    pub(in crate::color::metrics) fn requests(&self) -> Vec<PoseFrame> {
        self.log().requests.clone()
    }

    /// The cell events in a stable order: by the pose's place among the requests, then phase,
    /// row and column. Panics when events did not fit, so no count is silently short.
    pub(in crate::color::metrics) fn events(&self) -> Vec<CellEvent> {
        let (requests, mut events, dropped) = {
            let log = self.log();
            (log.requests.clone(), log.events.clone(), log.dropped)
        };
        assert_eq!(dropped, 0, "the probe holds {MAX_EVENTS} events");
        events.sort_by_key(|event| {
            let request = requests.iter().position(|pose| *pose == event.pose);
            (request, event.phase, event.row, event.column)
        });
        events
    }
}
