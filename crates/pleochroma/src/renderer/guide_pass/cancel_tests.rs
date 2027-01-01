//! Mid-run cancellation of the guide prepass, driven by an injected cancel source.

use super::*;
use crate::geometry::cuts::StandardGemCuts;

/// A cancel source that reports "not cancelled" for its first `limit` polls and
/// "cancelled" for every poll after that.
struct CancelAfter {
    limit: usize,
    polls: AtomicUsize,
}

impl CancelAfter {
    fn new(limit: usize) -> Self {
        Self {
            limit,
            polls: AtomicUsize::new(0),
        }
    }
}

impl CancelSource for CancelAfter {
    fn is_cancelled(&self) -> bool {
        self.polls.fetch_add(1, Ordering::Relaxed) >= self.limit
    }
}

const WIDTH: u32 = 16;
const HEIGHT: u32 = 12;

/// The uncancelled result and the all-miss buffers every untouched row still holds.
fn reference_and_untouched(
    camera: &Camera,
    planes: &[GpuFacetPlane],
) -> (GuideBuffers, GuideBuffers) {
    (
        generate_guide_buffers_with_index(WIDTH, HEIGHT, camera, planes, 2.42),
        GuideBuffers::miss(WIDTH, HEIGHT),
    )
}

/// Whether row `y` of `a` equals row `y` of `b` in all four buffers.
fn row_equals(a: &GuideBuffers, b: &GuideBuffers, y: usize) -> bool {
    let w = WIDTH as usize;
    let (lo, hi) = (y * w, (y + 1) * w);
    a.depth[lo..hi] == b.depth[lo..hi]
        && a.normal[lo..hi] == b.normal[lo..hi]
        && a.facet_id[lo..hi] == b.facet_id[lo..hi]
        && a.path_sig[lo..hi] == b.path_sig[lo..hi]
}

/// A cancel observed after the first row (the single-thread path) makes the run
/// report cancellation, keeps the traced row exact in every buffer and leaves every later row
/// as it was.
#[test]
fn a_cancel_seen_between_rows_stops_the_single_thread_fill_and_reports_it() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let camera = Camera::new(0.60, 0.45, 2.4, 42.0).expect("a fixed pose is a valid camera");
    let (reference, untouched) = reference_and_untouched(&camera, &planes);
    // Polls: the pre-check, row 0, then row 1 sees the cancel.
    let cancel = CancelAfter::new(2);
    let job = GuideJob {
        width: WIDTH,
        height: HEIGHT,
        camera: &camera,
        planes: &planes,
        tools: PreparedTools::none(),
        n_d: 2.42,
        cancel: &cancel,
    };
    let mut out = untouched.clone();
    let finished = fill_with_threads(job, 1, &mut out);

    assert!(!finished, "a cancel seen mid-run must be reported");
    assert!(row_equals(&out, &reference, 0), "the traced row is exact");
    for y in 1..HEIGHT as usize {
        assert!(row_equals(&out, &untouched, y), "row {y} must be untouched");
    }
}

/// Buffers holding a different value in each channel that no traced pixel can have.
fn sentinels(width: u32, height: u32) -> GuideBuffers {
    let pixels = (width * height) as usize;
    GuideBuffers {
        depth: vec![-7.0; pixels],
        normal: vec![Vec3::splat(-3.0); pixels],
        facet_id: vec![-77; pixels],
        path_sig: vec![0xDEAD_BEEF; pixels],
    }
}

/// The job of a `side` x `side` prepass under `cancel`.
fn square_job<'a>(
    side: u32,
    camera: &'a Camera,
    planes: &'a [GpuFacetPlane],
    cancel: &'a dyn CancelSource,
) -> GuideJob<'a> {
    GuideJob {
        width: side,
        height: side,
        camera,
        planes,
        tools: PreparedTools::none(),
        n_d: 2.42,
        cancel,
    }
}

/// Asserts that the first `traced` rows of `out` are `reference`'s and every later row is still
/// the sentinel, channel by channel.
fn assert_traced_rows(out: &GuideBuffers, reference: &GuideBuffers, width: u32, traced: usize) {
    let height = reference.depth.len() / width as usize;
    let blank = sentinels(width, u32::try_from(height).expect("the height fits u32"));
    let split = traced * width as usize;
    assert_eq!(out.depth[..split], reference.depth[..split], "traced depth");
    assert_eq!(
        out.normal[..split],
        reference.normal[..split],
        "traced normal"
    );
    assert_eq!(
        out.facet_id[..split],
        reference.facet_id[..split],
        "traced facet"
    );
    assert_eq!(
        out.path_sig[..split],
        reference.path_sig[..split],
        "traced signature"
    );
    assert_eq!(out.depth[split..], blank.depth[split..], "untouched depth");
    assert_eq!(
        out.normal[split..],
        blank.normal[split..],
        "untouched normal"
    );
    assert_eq!(
        out.facet_id[split..],
        blank.facet_id[split..],
        "untouched facet"
    );
    assert_eq!(
        out.path_sig[split..],
        blank.path_sig[split..],
        "untouched signature"
    );
}

/// The cancel is raised by the completion of real rows, one
/// on each of three row-claiming threads, so exactly rows 0 to 2 are traced and the tail is
/// untouched. Fails when the run returns without work, traces on after the cancel, leaves part
/// of a row, or does not report the cancel. The complete and pre-cancelled runs are the
/// controls.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_cancel_seen_mid_run_stops_the_row_claiming_threads() {
    use crate::renderer::thread_audit::{Stage, WorkAudit};
    use std::sync::Arc;

    const SIDE: u32 = 129;
    let planes = StandardGemCuts::standard_round_brilliant();
    let camera = Camera::new(0.60, 0.45, 2.4, 42.0).expect("a fixed pose is a valid camera");
    let reference = generate_guide_buffers_with_index(SIDE, SIDE, &camera, &planes, 2.42);

    let never = AtomicBool::new(false);
    let mut out = sentinels(SIDE, SIDE);
    let job = square_job(SIDE, &camera, &planes, &never);
    assert!(fill_with_threads(job, 3, &mut out));
    assert_traced_rows(&out, &reference, SIDE, SIDE as usize);

    let raised = AtomicBool::new(true);
    let mut out = sentinels(SIDE, SIDE);
    let job = square_job(SIDE, &camera, &planes, &raised);
    assert!(!fill_with_threads(job, 3, &mut out));
    assert_traced_rows(&out, &reference, SIDE, 0);

    let cancel = Arc::new(AtomicBool::new(false));
    let mut out = sentinels(SIDE, SIDE);
    let (finished, _audit) = WorkAudit::capture(Stage::Guide, 3, Some(Arc::clone(&cancel)), || {
        let job = square_job(SIDE, &camera, &planes, &*cancel);
        fill_with_threads(job, 3, &mut out)
    });
    assert!(!finished, "a cancel seen mid-run must be reported");
    assert_traced_rows(&out, &reference, SIDE, 3);
}

/// A cancel that arrives only before the last row leaves
/// that row alone and is still reported.
#[test]
fn a_cancel_seen_before_the_last_row_leaves_it_untouched() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let camera = Camera::new(0.60, 0.45, 2.4, 42.0).expect("a fixed pose is a valid camera");
    let (reference, _) = reference_and_untouched(&camera, &planes);
    // Polls: the pre-check and rows 0 to 10; row 11 sees the cancel.
    let cancel = CancelAfter::new(HEIGHT as usize);
    let job = GuideJob {
        width: WIDTH,
        height: HEIGHT,
        camera: &camera,
        planes: &planes,
        tools: PreparedTools::none(),
        n_d: 2.42,
        cancel: &cancel,
    };
    let mut out = sentinels(WIDTH, HEIGHT);
    assert!(!fill_with_threads(job, 1, &mut out));
    assert_traced_rows(&out, &reference, WIDTH, HEIGHT as usize - 1);
}
