//! The viewer's share of a request and how the merger takes it: the ranges that join, the
//! contributions the merger refuses, what is forwarded to the viewer, the
//! dropped-pixel warning and the sink lane's forwarding at merge time.

use super::{finish, producer};
use pleochroma_dispatch::SampleRange;
use pleochroma_net::messages::LostLight;
use std::sync::Arc;

fn samples(first: u32, count: u32) -> SampleRange {
    SampleRange::new(first, count).expect("a valid test range")
}

/// The merger of a request with a viewer share: the server's share is added the way the
/// pool does, then the viewer's.
fn merger_with_own_share(
    own: SampleRange,
    reserved: Option<SampleRange>,
) -> pleochroma_dispatch::Merger {
    let span = producer::union_range(own, reserved).expect("the shares join");
    let merger = pleochroma_dispatch::Merger::new(1, span);
    merger
        .add(
            own.first_sample(),
            own.samples(),
            vec![glam::Vec3::splat(2.0)],
        )
        .expect("the server's share merges");
    merger
}

/// A viewer share that joins is in the total, in the same merger as the server's share.
#[test]
fn a_viewer_share_that_joins_is_in_the_total() {
    let (own, reserved) = (samples(0, 4), samples(4, 2));
    let merger = merger_with_own_share(own, Some(reserved));
    assert_eq!(merger.range(), samples(0, 6));
    producer::add_contribution(&merger, reserved, 2, vec![glam::Vec3::splat(3.0)])
        .expect("the share joins");
    let (sum, count) = merger.into_parts();
    assert_eq!((count, sum), (6, vec![glam::Vec3::splat(5.0)]));
}

/// A reserved range that leaves a gap or overlaps the server's share ends the request
/// before anything is rendered (folding what it can would drop the viewer's
/// share without a word in a release build).
#[test]
fn a_reserved_range_that_does_not_join_is_an_error_up_front() {
    let own = samples(0, 4);
    assert_eq!(producer::union_range(own, None), Ok(own));
    assert!(
        producer::union_range(own, Some(samples(6, 2))).is_err(),
        "gap"
    );
    assert!(
        producer::union_range(own, Some(samples(2, 4))).is_err(),
        "overlap"
    );
}

/// A contribution the merger refuses, or one that does not complete it, is an error: never
/// a picture missing the viewer's samples.
#[test]
fn a_viewer_share_the_merger_refuses_ends_the_request_with_the_error() {
    let own = samples(0, 4);
    // Overlapping the server's share: refused by the merger.
    let merger = merger_with_own_share(own, Some(samples(4, 2)));
    let overlap =
        producer::add_contribution(&merger, samples(2, 2), 2, vec![glam::Vec3::splat(3.0)]);
    assert!(overlap.is_err());
    // A short contribution is refused before it is added.
    let short = producer::add_contribution(&merger, samples(4, 2), 1, vec![glam::Vec3::splat(3.0)]);
    assert!(short.unwrap_err().contains("1 of its 2"));
    // A share that is not the tail leaves the merger incomplete: reported, not dropped.
    let wide = pleochroma_dispatch::Merger::new(1, samples(0, 8));
    wide.add(0, 4, vec![glam::Vec3::splat(2.0)])
        .expect("the server's share merges");
    let gap = producer::add_contribution(&wide, samples(6, 2), 2, vec![glam::Vec3::splat(3.0)]);
    assert!(gap.is_err(), "a gap leaves the merge incomplete");
}

/// A parked-bytes budget with no room at all.
#[derive(Debug)]
struct NoRoom;

impl pleochroma_dispatch::ParkedBudget for NoRoom {
    fn reserve(&self, _bytes: u64) -> bool {
        false
    }

    fn release(&self, _bytes: u64) {}
}

/// The merge of the viewer's share is never dropped. A merger that refuses the
/// share (a buffer of the wrong length at the frontier, a chunk its parked-bytes budget has
/// no room for) makes `add_contribution` return the merge error, which `finish_joined`
/// turns into the job's internal error: the request does not finish with missing samples.
#[test]
fn a_merger_that_refuses_the_viewer_share_fails_the_job_with_the_merge_error() {
    let own = samples(0, 4);
    let reserved = samples(4, 2);
    // At the frontier, but a 2-pixel buffer for a 1-pixel image.
    let merger = merger_with_own_share(own, Some(reserved));
    let wrong_length =
        producer::add_contribution(&merger, reserved, 2, vec![glam::Vec3::splat(3.0); 2])
            .unwrap_err();
    assert!(wrong_length.contains("did not join"), "{wrong_length}");
    assert!(wrong_length.contains("1 pixels") || wrong_length.contains("holds 2"));
    assert_eq!(merger.total(), 4, "the refused share is not counted");
    // Ahead of the frontier (the server's share is not in), and no budget room to park.
    let budgeted =
        pleochroma_dispatch::Merger::new(1, samples(0, 6)).with_parked_budget(Arc::new(NoRoom));
    let refused = producer::add_contribution(&budgeted, reserved, 2, vec![glam::Vec3::splat(3.0)])
        .unwrap_err();
    assert!(refused.contains("did not join"), "{refused}");
    assert!(refused.contains("budget"), "{refused}");
    assert_eq!(budgeted.total(), 0);
}

/// The viewer's share goes to the emitter (the viewer's `FRAME`) only when the
/// merger accepted it, and it is the merger's validated buffer that is forwarded.
/// Forwarded first, the share would show the viewer samples the authoritative total then
/// refuses.
#[test]
fn a_viewer_share_is_forwarded_only_when_the_merger_accepted_it() {
    let (own, reserved) = (samples(0, 4), samples(4, 2));
    // Refused (a 2-pixel buffer for a 1-pixel image): nothing is forwarded.
    let merger = merger_with_own_share(own, Some(reserved));
    let mut forwarded = Vec::new();
    let refused = finish::add_contribution_observed(
        &merger,
        reserved,
        2,
        vec![glam::Vec3::splat(3.0); 2],
        &mut |sum| forwarded.push(sum.to_vec()),
    );
    assert!(refused.is_err());
    assert!(forwarded.is_empty(), "a refused share is never shown");
    // Accepted, with one pixel that is not finite: the merger's zeroed buffer is forwarded.
    let merger = merger_with_own_share(own, Some(reserved));
    let mut forwarded = Vec::new();
    finish::add_contribution_observed(
        &merger,
        reserved,
        2,
        vec![glam::Vec3::new(f32::NAN, 1.0, 1.0)],
        &mut |sum| forwarded.push(sum.to_vec()),
    )
    .expect("the share joins");
    assert_eq!(forwarded, vec![vec![glam::Vec3::ZERO]]);
    assert_eq!(merger.dropped_pixels(), 1);
}

/// The warning about zeroed pixels names where they came from, the render lanes or
/// the viewer's own upload, and says nothing for a source with none.
#[test]
fn the_dropped_pixel_warning_names_its_source() {
    assert_eq!(finish::dropped_pixel_notes(0, 0), [] as [String; 0]);
    let lanes = finish::dropped_pixel_notes(3, 0);
    assert_eq!(lanes.len(), 1);
    assert!(
        lanes[0].starts_with("3 pixel(s) of the render lanes' chunks"),
        "{lanes:?}"
    );
    let viewer = finish::dropped_pixel_notes(0, 2);
    assert_eq!(viewer.len(), 1);
    assert!(viewer[0].contains("the viewer's own share"), "{viewer:?}");
    assert_eq!(finish::dropped_pixel_notes(1, 1).len(), 2);
}

/// A [`producer::SinkLane`] holds no copy of its chunks; when the pool lends the
/// merged buffer it forwards exactly that chunk, and only then.
#[test]
fn a_sink_lane_forwards_the_chunk_the_pool_lends_at_merge_time() {
    struct Recorder(std::sync::Mutex<Vec<(u32, Vec<glam::Vec3>, LostLight)>>);
    impl producer::ChunkTarget for Recorder {
        fn add_chunk(&self, done: u32, sum: &[glam::Vec3], lost: LostLight) {
            crate::blocks::lock::lock(&self.0).push((done, sum.to_vec(), lost));
        }
    }
    struct Inner(std::sync::atomic::AtomicU32);
    impl pleochroma_dispatch::WorkerLane for Inner {
        fn name(&self) -> &'static str {
            "inner"
        }
        fn render_chunk(
            &self,
            _scene: &pleochroma_net::SceneState,
            _range: SampleRange,
            _cancel: &pleochroma_dispatch::CancelToken,
        ) -> pleochroma_dispatch::ChunkResult {
            pleochroma_dispatch::ChunkResult::failed("unused".to_string())
        }
        fn chunk_merged(
            &self,
            _range: SampleRange,
            _done: u32,
            _sum: &[glam::Vec3],
            _lost: LostLight,
        ) {
            self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    }
    let recorder = Arc::new(Recorder(std::sync::Mutex::new(Vec::new())));
    let inner = Arc::new(Inner(std::sync::atomic::AtomicU32::new(0)));
    let lane = producer::SinkLane {
        inner: Arc::clone(&inner) as Arc<dyn pleochroma_dispatch::WorkerLane>,
        target: Arc::clone(&recorder) as Arc<dyn producer::ChunkTarget>,
    };
    assert!(
        recorder.0.lock().unwrap().is_empty(),
        "nothing is forwarded before the merge"
    );
    let lent = vec![glam::Vec3::splat(1.5), glam::Vec3::splat(2.5)];
    let lost = LostLight {
        solves: 5,
        pixels: 2,
    };
    pleochroma_dispatch::WorkerLane::chunk_merged(&lane, samples(8, 3), 3, &lent, lost);
    assert_eq!(*recorder.0.lock().unwrap(), vec![(3, lent, lost)]);
    assert_eq!(
        inner.0.load(std::sync::atomic::Ordering::Relaxed),
        1,
        "the wrapped lane sees the merge too"
    );
}
