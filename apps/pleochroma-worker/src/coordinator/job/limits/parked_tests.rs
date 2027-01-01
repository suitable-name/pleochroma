//! The parked-chunk allowance of one job ([`JobParkedBudget`]) and its relation to the
//! shared [`MemoryBudget`].

use super::*;

/// A job parks chunks only up to its own allowance; the cap of the shared budget
/// is not what stops it, and what it parked is given back by `release`. The old budget
/// charged the shared cap with no per-job limit, so one stalled frontier could park
/// the whole cap.
#[test]
fn a_job_parks_no_more_than_its_own_allowance() {
    let frame = 12;
    let budget = JobParkedBudget::new(parked_bytes(1, 1, 2));
    assert_eq!(parked_bytes(1, 1, 2), 3 * frame, "lanes + 1 frames");
    for _ in 0..3 {
        assert!(budget.reserve(frame));
    }
    assert!(!budget.reserve(frame), "the fourth park is refused");
    assert_eq!(budget.parked(), 3 * frame);
    budget.release(frame);
    assert!(budget.reserve(frame), "a folded chunk makes room");
    budget.release(10 * frame);
    assert_eq!(budget.parked(), 0, "a release never goes below zero");
}

/// A job that parks its whole allowance leaves the shared budget alone, so
/// another job is still admitted; the allowance itself was reserved with the lane frames.
#[test]
fn a_stalled_jobs_parking_never_takes_what_another_job_was_promised() {
    let (w, h) = (100, 10);
    let lanes = 3;
    let shared = MemoryBudget::new(job_estimate_bytes(w, h, lanes, 0) * 2);
    let first = shared
        .try_reserve(job_estimate_bytes(w, h, lanes, 0))
        .expect("the first job fits");
    let parked = JobParkedBudget::new(parked_bytes(w, h, lanes));
    let frame = frame_bytes(w, h);
    while parked.reserve(frame) {}
    assert_eq!(parked.parked(), frame * (u64::from(lanes) + 1));
    assert_eq!(
        shared.in_use(),
        first_bytes(&first),
        "parking charged the shared budget nothing more"
    );
    assert!(
        shared
            .try_reserve(job_estimate_bytes(w, h, lanes, 0))
            .is_ok(),
        "the second job still fits"
    );
}

/// A lane that joins grows the allowance by the frame it was charged and takes it
/// off when it ends; the shared budget keeps that frame until the chunk parked in it is
/// released.
#[test]
fn a_late_lane_grows_the_allowance_and_its_frame_stays_charged_while_parked_in() {
    let shared = MemoryBudget::new(100);
    let mut frames = shared.try_reserve(12).expect("room");
    let credit = frames.detach(12).expect("all of it");
    let budget = JobParkedBudget::new(24);
    assert!(budget.reserve(24));
    assert!(!budget.reserve(12));
    budget.join(credit);
    assert!(budget.reserve(12));
    budget.leave(12);
    assert!(
        !budget.reserve(12),
        "back at the allowance of the first lanes"
    );
    assert_eq!(shared.in_use(), 12, "the parked chunk is still charged");
    budget.release(12);
    assert_eq!(shared.in_use(), 0, "its release frees the frame");
    assert!(
        !JobParkedBudget::new(0).reserve(1),
        "an allowance of zero parks nothing"
    );
}

/// End to end: a merger whose frontier chunk never arrives takes the parks of the
/// other lanes only up to the job's allowance (`lanes + 1` frames) and refuses the next
/// one, so the lanes behind it are held back (they defer) instead of filling the
/// coordinator's memory; folding the frontier gives the parked bytes back.
#[test]
fn a_stalled_frontier_stops_taking_parks_after_the_allowance() {
    let lanes = 2;
    let parked = Arc::new(JobParkedBudget::new(parked_bytes(1, 1, lanes)));
    let Some(range) = pleochroma_dispatch::SampleRange::new(0, 100) else {
        panic!("a valid range");
    };
    let merger = pleochroma_dispatch::Merger::new(1, range)
        .with_parked_budget(Arc::clone(&parked) as Arc<dyn ParkedBudget>);
    let chunk = || vec![glam::Vec3::ONE];
    for first in 1..=3 {
        merger
            .add(first, 1, chunk())
            .expect("the first parks fit the allowance");
    }
    assert!(
        merger.add(4, 1, chunk()).is_err(),
        "the fourth park is refused: the job's own allowance is spent"
    );
    assert_eq!(parked.parked(), 3 * 12);
    merger.add(0, 1, chunk()).expect("the frontier chunk folds");
    assert_eq!(parked.parked(), 0, "the folded parks were given back");
}

/// The bytes a reservation holds.
fn first_bytes(reservation: &Reservation<'_>) -> u64 {
    reservation.bytes
}
