//! The index contract of a lane feed: the i-th lane a call of `next` returns gets
//! the event index `first_index + i`, and a lane the pool does not start is reported back
//! with exactly that index, so the feed can give back what it reserved for it.

use super::{
    fake::{Failure, FakeLane, Values},
    resilience::with_epoch_of,
    *,
};

/// A feed whose first call claims every unclaimed sample of the run (the last samples are
/// claimed "while the feed looked") and returns two lanes; it records every index it is told
/// about and closes the roster once both lanes are accounted for.
struct ClaimsEverything<'a> {
    epoch: &'a epoch::Epoch<'a>,
    first_indices: Mutex<Vec<usize>>,
    declined: Mutex<Vec<usize>>,
}

impl LaneFeed for ClaimsEverything<'_> {
    fn next(
        &self,
        first_index: usize,
        _wait: Duration,
        _over: &RunOver,
    ) -> Vec<(Arc<dyn WorkerLane>, RateModel)> {
        self.first_indices.lock().unwrap().push(first_index);
        while self.epoch.cursor.claim_any(u32::MAX).is_some() {}
        (0..2)
            .map(|number| {
                let lane = FakeLane::new(
                    &format!("late {number}"),
                    Values::Integer,
                    Duration::ZERO,
                    Failure::Never,
                );
                (
                    Arc::new(lane) as Arc<dyn WorkerLane>,
                    RateModel::new(1000.0),
                )
            })
            .collect()
    }

    fn declined(&self, index: usize) {
        let mut declined = self.declined.lock().unwrap();
        declined.push(index);
        if declined.len() == 2 {
            // Both lanes are accounted for: the run is over for this feed.
            self.epoch.roster.leave();
        }
    }
}

/// Two lanes offered when nothing is left to claim are both declined, with the indices
/// `first_index` and `first_index + 1`, and none of them is registered in the pool: the pool
/// still counts no lane. A pool that dropped them without telling the feed (or that told it
/// the wrong index) leaves the feed's reservation for them held for ever.
#[test]
fn lanes_the_pool_does_not_start_are_declined_with_their_promised_indices() {
    let config = config(ChunkPolicy::fixed(4));
    with_epoch_of(10, &config, Vec::new(), 1, &|_: PoolEvent| {}, |epoch| {
        let feed = ClaimsEverything {
            epoch,
            first_indices: Mutex::new(Vec::new()),
            declined: Mutex::new(Vec::new()),
        };
        std::thread::scope(|scope| feed::feed_lanes(scope, epoch, &feed));
        assert_eq!(*feed.first_indices.lock().unwrap(), [0]);
        assert_eq!(*feed.declined.lock().unwrap(), [0, 1]);
        assert_eq!(epoch.lane_count(), 0, "a declined lane is never registered");
    });
}
