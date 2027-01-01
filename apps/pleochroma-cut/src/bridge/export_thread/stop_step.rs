//! [`stop_step`]: the one step of the local lanes' stop protocol.
//!
//! A local lane draws work from a pool that a remote lane may still refill: a failed remote
//! chunk's remainder goes back to the pool's retry pile. So an empty claim does not mean the
//! work is done. It means done only when the remote lane has said it will return nothing more,
//! and that must be read in the right order: the flag BEFORE the claim.
//!
//! The remote lane stores its "done" flag only after its last return to the pool. An empty
//! claim that follows an observed `true` therefore has seen every returned range. Read after
//! the claim, a tail returned between the two would be lost.
//!
//! The local export loop (`batch::run_local_batches`) takes this step, so the order lives in
//! one place.

use std::sync::atomic::{AtomicBool, Ordering};

/// What a local lane does after one look at the shared pool.
#[derive(Debug, PartialEq, Eq)]
pub enum StopStep<T> {
    /// The claim found work.
    Claimed(T),
    /// The claim found nothing, but the remote lane may still return work: wait, then look again.
    Wait,
    /// The claim found nothing and the remote lane had finished before the claim: no work is
    /// left, and none will come.
    Finished,
}

/// Reads `remote_lane_done`, then runs `claim`, and says what the lane does next.
///
/// `claim` is the lane's own claim from the shared pool (`Some` with the claimed work, `None`
/// when the pool is empty). The flag is read first, with `Acquire`, pairing with the remote
/// lane's `Release` store after its last return to the pool.
pub fn stop_step<T>(
    remote_lane_done: &AtomicBool,
    claim: impl FnOnce() -> Option<T>,
) -> StopStep<T> {
    let remote_finished = remote_lane_done.load(Ordering::Acquire);
    match claim() {
        Some(work) => StopStep::Claimed(work),
        None if remote_finished => StopStep::Finished,
        None => StopStep::Wait,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    /// A claim that finds nothing, and during which the remote lane puts a tail back and raises
    /// its flag, must answer `Wait`: the flag was read before the claim. The next step then
    /// claims the tail. A step that read the flag after the claim would answer `Finished` here
    /// and lose the tail.
    #[test]
    fn a_tail_returned_during_an_empty_claim_is_claimed_by_the_next_step() {
        let pool = Cell::new(None::<u32>);
        let done = AtomicBool::new(false);

        let first = stop_step(&done, || {
            let found = pool.take();
            // The remote lane's last `return_to_local`, then its `Release` store.
            pool.set(Some(7));
            done.store(true, Ordering::Release);
            found
        });
        assert_eq!(first, StopStep::Wait);

        let second = stop_step(&done, || pool.take());
        assert_eq!(second, StopStep::Claimed(7));

        let third = stop_step(&done, || pool.take());
        assert_eq!(third, StopStep::Finished);
    }

    #[test]
    fn an_empty_pool_is_final_only_once_the_flag_was_seen() {
        let done = AtomicBool::new(false);
        assert_eq!(stop_step(&done, || None::<u32>), StopStep::Wait);
        done.store(true, Ordering::Release);
        assert_eq!(stop_step(&done, || None::<u32>), StopStep::Finished);
    }

    #[test]
    fn work_is_claimed_whatever_the_flag_says() {
        let done = AtomicBool::new(true);
        assert_eq!(stop_step(&done, || Some(3)), StopStep::Claimed(3));
        done.store(false, Ordering::Release);
        assert_eq!(stop_step(&done, || Some(4)), StopStep::Claimed(4));
    }
}
