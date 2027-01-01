//! One design's library work, one job after another in the order it was asked for; a job that
//! failed makes way like any other. Designs do not wait for each other.

use super::SESSION;
use std::{
    collections::{HashMap, VecDeque},
    future::Future,
    pin::Pin,
};

/// A job's future.
type Running = Pin<Box<dyn Future<Output = ()>>>;

/// Work not started yet.
pub(super) type Job = Box<dyn FnOnce() -> Running>;

/// The jobs waiting, per design; a design has an entry while its jobs are being run.
pub(super) type Lanes = HashMap<String, VecDeque<Job>>;

/// Runs `work` once everything asked for design `design_id` before it has finished.
pub(super) fn run<F>(design_id: &str, work: impl FnOnce() -> F + 'static)
where
    F: Future<Output = ()> + 'static,
{
    let job: Job = Box::new(move || -> Running { Box::pin(work()) });
    let idle = SESSION.with_borrow_mut(|session| {
        if let Some(waiting) = session.lanes.get_mut(design_id) {
            waiting.push_back(job);
            false
        } else {
            session
                .lanes
                .insert(design_id.to_owned(), VecDeque::from([job]));
            true
        }
    });
    if idle {
        let lane = design_id.to_owned();
        crate::platform::spawn_local(async move {
            while let Some(job) = next(&lane) {
                job().await;
            }
        });
    }
}

/// The next job of `lane`; the lane ends when there is none.
fn next(lane: &str) -> Option<Job> {
    SESSION.with_borrow_mut(|session| {
        let job = session.lanes.get_mut(lane).and_then(VecDeque::pop_front);
        if job.is_none() {
            session.lanes.remove(lane);
        }
        job
    })
}
