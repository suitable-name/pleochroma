//! A cancel that arrives inside a CPU batch of the local loop earns no
//! progress and costs at most one more sample of each thread.

use super::*;
use crate::bridge::{
    export_thread::batch::{BatchEnd, LocalRate},
    render_thread::RenderContext,
};
use pleochroma::renderer::gpu_backend::GpuAccumulate;
use std::{
    sync::{
        Arc, PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
};

/// Samples of the loop's claims, and the frame edge (64 pixels).
const CLAIM: u32 = 4;
pub(super) const EDGE: u32 = 8;
/// The questions of one claim: one before every sample of every pixel.
const QUESTIONS_PER_CLAIM: usize = (EDGE * EDGE * CLAIM) as usize;

/// What the scripted graphics card of one run does, and what the loop is given.
#[derive(Default)]
pub(super) struct Card {
    /// The outcomes of its calls, in order; the backend is asked once they are used up.
    pub(super) script: Vec<GpuAccumulate>,
    /// Whether its next call panics.
    pub(super) panics: bool,
    /// The claim the loop asks for; [`CLAIM`] samples without one.
    pub(super) claim: Option<ClaimSize>,
    /// Whether the loop gets no buffer for the card's sums.
    pub(super) no_buffer: bool,
}

/// What one run of the local loop left behind.
pub(super) struct LocalRun {
    pub(super) end: BatchEnd,
    /// Every report of a finished batch: the samples traced so far and the sums at that moment.
    pub(super) reports: Vec<(u32, Vec<Vec3>)>,
    /// How often the CPU loops asked for the cancel flag.
    pub(super) asked: usize,
    /// The `(first_sample, spp)` of every call of the card.
    pub(super) card_asked: Vec<(u32, u32)>,
    /// Whether each report carried the card's buffer.
    pub(super) with_card: Vec<bool>,
    /// Whether the card was retired at the end.
    pub(super) gpu_retired: bool,
    /// The speed the loop has published at the end.
    pub(super) local_rate: Option<f64>,
}

/// The default scene.
pub(super) fn capture() -> SceneSnapshot {
    SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("Diamond resolves")
}

/// Runs `body` on the context of an 8 x 8 export whose graphics card does what `card` says.
pub(super) fn with_scripted_ctx<R>(
    card: &Card,
    cancel: &AtomicBool,
    body: impl FnOnce(&ExportCtx<'_>) -> R,
) -> R {
    let scene = capture();
    let gpu = GpuBackend::disabled();
    with_export_ctx(
        CtxBase {
            scene: &scene,
            pose: (scene.yaw, scene.pitch),
            size: (EDGE, EDGE),
            gpu: &gpu,
            ray_gpu: None,
            cancel,
        },
        |ctx| {
            let ctx = ctx.expect("the context is built");
            ctx.gpu_probe
                .script
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .extend(card.script.iter().copied());
            ctx.gpu_probe
                .panic_next
                .store(card.panics, Ordering::SeqCst);
            body(ctx)
        },
    )
}

/// What one run of the local loop is given, beside the card.
#[derive(Clone, Copy, Default)]
struct LocalCase {
    /// The samples of the export.
    samples: u32,
    /// The split the run starts with.
    gpu_frac: Option<f64>,
    /// The question at which the cancel flag is raised.
    cancel_at: Option<usize>,
    /// The report after which the cancel flag is raised.
    cancel_after: Option<usize>,
    /// The report after which the other lane abandons the render.
    abandon_after: Option<usize>,
    /// Whether all the samples were claimed by the remote lane and given back.
    returned: bool,
    /// The speed carried into the run.
    local_rate: Option<f64>,
}

/// The run of `case` with a card that is not scripted.
fn local_run(case: LocalCase) -> LocalRun {
    run_case(&Card::default(), case)
}

/// Runs the local loop over `samples` samples of an 8 x 8 export with the split `gpu_frac`,
/// raising the cancel flag at question `cancel_at`.
pub(super) fn local_run_on(
    card: &Card,
    samples: u32,
    gpu_frac: Option<f64>,
    cancel_at: Option<usize>,
) -> LocalRun {
    let case = LocalCase {
        samples,
        gpu_frac,
        cancel_at,
        ..LocalCase::default()
    };
    run_case(card, case)
}

fn run_case(card: &Card, case: LocalCase) -> LocalRun {
    let LocalCase {
        samples,
        mut gpu_frac,
        cancel_at,
        returned,
        local_rate,
        ..
    } = case;
    let local_rate = LocalRate::starting_at(local_rate);
    let cancel = Arc::new(AtomicBool::new(false));
    let abandoned = AtomicBool::new(false);
    let asked = Arc::new(AtomicUsize::new(0));
    let claim = card.claim.unwrap_or(ClaimSize {
        samples: CLAIM,
        limit: CLAIM,
    });
    with_scripted_ctx(
        card,
        &cancel,
        |ctx| {
            let (raised, counted) = (Arc::clone(&cancel), Arc::clone(&asked));
            let _ = ctx.polls.hook.set(Box::new(move || {
                let question = counted.fetch_add(1, Ordering::SeqCst) + 1;
                if Some(question) == cancel_at {
                    raised.store(true, Ordering::SeqCst);
                }
            }));
            let cursor = SampleCursor::new(0, samples);
            if returned {
                let whole = cursor.claim(samples).expect("the export has samples");
                cursor.return_to_local(whole);
            }
            let no_remote = AtomicBool::new(true);
            let pixels = (EDGE * EDGE) as usize;
            let (mut accum, mut gpu_accum) = (vec![Vec3::ZERO; pixels], vec![Vec3::ZERO; pixels]);
            let mut reports = Vec::new();
            let mut with_card = Vec::new();
            let end = run_local_batches(
                ctx,
                SharedLanes {
                    cursor: &cursor,
                    stop: LaneStop {
                        cancel: &cancel,
                        abandoned: &abandoned,
                    },
                    remote_lane_done: &no_remote,
                    local_rate: &local_rate,
                },
                |_| claim,
                &mut gpu_frac,
                (
                    &mut accum,
                    (!card.no_buffer).then_some(gpu_accum.as_mut_slice()),
                ),
                |traced, sums, card_sums| {
                    reports.push((traced, sums.to_vec()));
                    with_card.push(card_sums.is_some());
                    if case.cancel_after == Some(reports.len()) {
                        cancel.store(true, Ordering::SeqCst);
                    }
                    if case.abandon_after == Some(reports.len()) {
                        abandoned.store(true, Ordering::SeqCst);
                    }
                },
            );
            let card_asked = ctx
                .gpu_probe
                .asked
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            LocalRun {
                end,
                reports,
                asked: asked.load(Ordering::SeqCst),
                card_asked,
                with_card,
                gpu_retired: ctx.gpu_retired.load(Ordering::SeqCst),
                local_rate: local_rate.get(),
            }
        },
    )
}

#[test]
fn a_refused_gpu_half_renders_on_the_caller() {
    use crate::harness_support::refuse_next_thread;

    let card = Card {
        claim: Some(ClaimSize { samples: 8, limit: 8 }),
        ..Card::default()
    };
    let normal = local_run_on(&card, 8, Some(0.5), None);
    let fault = refuse_next_thread("export-gpu");
    let fallback = local_run_on(&card, 8, Some(0.5), None);
    assert!(fault.reached());
    assert_eq!(normal.end, BatchEnd::Done);
    assert_eq!(fallback.end, normal.end);
    assert_eq!(normal.card_asked, [(0, 4)]);
    assert_eq!(fallback.card_asked, normal.card_asked);
    assert_eq!(normal.reports.len(), 1);
    assert_eq!(fallback.reports.len(), 1);
    let (normal_done, normal_pixels) = &normal.reports[0];
    let (fallback_done, fallback_pixels) = &fallback.reports[0];
    assert_eq!((*normal_done, *fallback_done), (8, 8));
    let bits = |pixel: Vec3| pixel.to_array().map(f32::to_bits);
    assert!(
        normal_pixels.iter().copied().map(bits).eq(fallback_pixels.iter().copied().map(bits))
    );
    assert!(!normal.gpu_retired);
    assert!(!fallback.gpu_retired);
}

/// Fails if a batch cut off by a cancel is reported as progress, if the reported sums are not
/// those of a clean run, or if the CPU loops go on past the samples already started. Both the
/// CPU-only branch and the CPU share of a hybrid batch (its GPU declines here) are covered.
#[test]
fn a_cancel_inside_a_batch_earns_no_progress_and_bounds_the_work() {
    let threads = thread::available_parallelism().map_or(8, std::num::NonZero::get);
    let run = |samples, gpu_frac, cancel_at| {
        local_run(LocalCase {
            samples,
            gpu_frac,
            cancel_at,
            ..LocalCase::default()
        })
    };
    let clean = run(CLAIM, None, None);
    assert_eq!(clean.end, BatchEnd::Done);
    assert_eq!(clean.reports.len(), 1);

    let whole = run(3 * CLAIM, None, None);
    assert_eq!(whole.end, BatchEnd::Done, "control: three claims");
    assert_eq!(
        whole.reports.iter().map(|(n, _)| *n).collect::<Vec<_>>(),
        [CLAIM, 2 * CLAIM, 3 * CLAIM]
    );

    // The tenth question of the second claim.
    let cancel_at = QUESTIONS_PER_CLAIM + 10;
    let cut = run(3 * CLAIM, None, Some(cancel_at));
    assert_eq!(cut.end, BatchEnd::Cancelled);
    assert_eq!(
        cut.reports, clean.reports,
        "only the first claim is progress"
    );
    // Each thread asks at most once more: the question that tells it to stop.
    assert!(
        cut.asked <= cancel_at + threads,
        "{} questions after a cancel at {cancel_at}",
        cut.asked
    );

    // The split is dropped once the GPU declines, so the hybrid batch is the first one.
    let hybrid = run(3 * CLAIM, Some(0.5), Some(10));
    assert_eq!(hybrid.end, BatchEnd::Cancelled);
    assert_eq!(hybrid.reports, [] as [(u32, Vec<Vec3>); 0]);
    assert!(hybrid.asked < QUESTIONS_PER_CLAIM, "{}", hybrid.asked);
}

/// The loop measures itself and starts from a carried speed.
#[test]
fn the_local_loop_tells_its_speed() {
    let run = |samples, local_rate| {
        local_run(LocalCase {
            samples,
            local_rate,
            ..LocalCase::default()
        })
        .local_rate
    };
    let measured = run(2 * CLAIM, None).expect("two claims are timed");
    assert!(measured.is_finite() && measured > 0.0, "{measured}");
    assert_eq!(run(0, None), None);
    assert_eq!(run(0, Some(7.0)), Some(7.0));
    let blended = run(2 * CLAIM, Some(7.0)).expect("a speed stays");
    assert_ne!(blended.to_bits(), 7.0_f64.to_bits());
}

/// Fails if a range the remote lane gave back is claimed larger than the loop's claim size.
#[test]
fn a_returned_range_is_traced_in_claims_of_the_usual_size() {
    let run = |returned| {
        local_run(LocalCase {
            samples: 10 * CLAIM,
            returned,
            ..LocalCase::default()
        })
    };
    let returned = run(true);
    let fresh = run(false);

    assert_eq!(returned.end, BatchEnd::Done);
    assert_eq!(
        returned
            .reports
            .iter()
            .map(|(n, _)| *n)
            .collect::<Vec<_>>(),
        (1..=10).map(|claim| claim * CLAIM).collect::<Vec<_>>()
    );
    assert_eq!(returned.reports.last(), fresh.reports.last());
}

/// Fails if a cancel is not seen between two claims of a returned range.
#[test]
fn a_cancel_reaches_a_returned_range() {
    let run = local_run(LocalCase {
        samples: 10 * CLAIM,
        returned: true,
        cancel_at: Some(QUESTIONS_PER_CLAIM + 10),
        ..LocalCase::default()
    });

    assert_eq!(run.end, BatchEnd::Cancelled);
    assert_eq!(
        run.reports.iter().map(|(n, _)| *n).collect::<Vec<_>>(),
        [CLAIM]
    );
}

/// The other lane's failure ends the loop after the claim it is tracing; the user's cancel
/// wins over it.
#[test]
fn the_local_loop_ends_after_the_claim_in_which_the_other_lane_failed() {
    let mut case = LocalCase {
        samples: 100 * CLAIM,
        abandon_after: Some(1),
        ..LocalCase::default()
    };
    let abandoned = local_run(case);
    case.cancel_after = Some(1);
    let cancelled = local_run(case);

    for (run, end) in [
        (abandoned, BatchEnd::Abandoned),
        (cancelled, BatchEnd::Cancelled),
    ] {
        assert_eq!(run.end, end);
        assert_eq!(
            run.reports.iter().map(|(n, _)| *n).collect::<Vec<_>>(),
            [CLAIM]
        );
    }
}
