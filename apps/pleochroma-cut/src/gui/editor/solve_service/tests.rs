//! Tests for [`super`]: the answers of the service, its cancellation and drop, and the request
//! kinds. The service runs here over a channel in place of the event loop.

use super::*;
use crate::harness_support::refuse_next_thread;
use pleochroma::geometry::meet_solver::{Block, MeetConstraint, classify_blocks};
use pleochroma_cut_core::{ConstraintTier, PreformSpec, ScheduleMeta};
use pleochroma_cut_ui_units::{on_ui_thread, pump};
use std::sync::mpsc;

/// Long enough for a loaded machine, short enough that a hang fails the test.
const WAIT: Duration = Duration::from_secs(60);

fn dummy_request(generation: u64) -> SolveRequest {
    SolveRequest {
        design: Arc::new(Design::fresh(
            PreformSpec::block(2.0, 1.0, 2.0),
            96,
            8,
            1.54,
        )),
        generation,
        kind: SolveKind::Full,
    }
}

fn round_brilliant() -> Design {
    Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    )
}

// --- The service over a channel ---

type Gate = Arc<dyn Fn() + Send + Sync>;

/// A gate that holds the first solve until it is opened: the gate, the signal that the solve
/// stands at it, and the way to open it.
fn gate() -> (Gate, mpsc::Receiver<()>, mpsc::Sender<()>) {
    let (arrived, at_gate) = mpsc::channel();
    let (open, opened) = mpsc::channel::<()>();
    let waiting = Mutex::new(Some((arrived, opened)));
    let gate: Gate = Arc::new(move || {
        let held = waiting.lock().expect("gate").take();
        if let Some((arrived, opened)) = held {
            arrived.send(()).expect("the test listens");
            opened.recv_timeout(WAIT).expect("the test opens the gate");
        }
    });
    (gate, at_gate, open)
}

/// What the service of a test posted and showed.
struct Inbox {
    posted: mpsc::Receiver<Box<dyn FnOnce() + Send>>,
    results: mpsc::Receiver<SolveResult>,
    reports: mpsc::Receiver<SolveProgressReport>,
}

impl Inbox {
    /// Runs what is posted until the next answer is there.
    fn next(&self) -> SolveResult {
        loop {
            if let Ok(result) = self.results.try_recv() {
                return result;
            }
            let run = self
                .posted
                .recv_timeout(WAIT)
                .expect("an answer is posted");
            run();
        }
    }

    /// Whether nothing more was posted and nothing can be posted any more.
    fn is_closed(&self) -> bool {
        matches!(
            self.posted.recv_timeout(WAIT),
            Err(mpsc::RecvTimeoutError::Disconnected)
        )
    }
}

fn service(gate: Option<Gate>) -> (SolveService, Inbox) {
    let (post_into, posted) = mpsc::channel::<Box<dyn FnOnce() + Send>>();
    let (show_result, results) = mpsc::channel::<SolveResult>();
    let (show_progress, reports) = mpsc::channel::<SolveProgressReport>();
    let answers = Answers {
        post: Arc::new(move |run: Box<dyn FnOnce() + Send>| {
            let _ = post_into.send(run);
        }),
        result: Arc::new(move |result: SolveResult| {
            let _ = show_result.send(result);
        }),
        progress: Arc::new(move |report: SolveProgressReport| {
            let _ = show_progress.send(report);
        }),
        before_solve: gate,
    };
    let inbox = Inbox {
        posted,
        results,
        reports,
    };
    (SolveService::with_answers(answers), inbox)
}

/// The outcome of a plain solve as text, to compare two of them.
fn described(outcome: &SolveOutcome) -> String {
    match outcome {
        SolveOutcome::Solved(Ok(masts)) => format!("{masts:?}"),
        SolveOutcome::Solved(Err(error)) => error.to_string(),
        _ => panic!("expected SolveOutcome::Solved"),
    }
}

#[test]
fn every_request_is_answered_once() {
    on_ui_thread(|| {
        let (gate, at_gate, open) = gate();
        let (service, inbox) = service(Some(gate));
        let one = service.submit(dummy_request(1)).expect("the worker starts");
        at_gate.recv_timeout(WAIT).expect("request 1 is at the gate");
        let two = service.submit(dummy_request(2)).expect("accepted");
        let three = service.submit(dummy_request(3)).expect("accepted");

        let first = inbox.next();
        assert_eq!(first.generation, 2);
        assert!(matches!(first.outcome, SolveOutcome::Displaced));
        open.send(()).expect("the solve is held");
        let second = inbox.next();
        assert_eq!(second.generation, 1);
        assert!(matches!(second.outcome, SolveOutcome::Displaced));
        let third = inbox.next();
        assert_eq!(third.generation, 3);
        let expected = run_solve(&dummy_request(3), &AtomicBool::new(false), &|_| {});
        assert_eq!(described(&third.outcome), described(&expected));

        drop((one, two, three, service));
        assert!(inbox.is_closed());
    });
}

#[test]
fn cancelling_a_waiting_request_answers_it() {
    on_ui_thread(|| {
        let (gate, at_gate, open) = gate();
        let (service, inbox) = service(Some(gate));
        let one = service.submit(dummy_request(1)).expect("the worker starts");
        at_gate.recv_timeout(WAIT).expect("request 1 is at the gate");
        let two = service.submit(dummy_request(2)).expect("accepted");

        two.cancel();
        let first = inbox.next();
        assert_eq!(first.generation, 2);
        assert_cancelled(first.outcome);
        one.cancel();
        open.send(()).expect("the solve is held");
        let second = inbox.next();
        assert_eq!(second.generation, 1);
        assert_cancelled(second.outcome);

        one.cancel();
        let _three = service
            .submit(SolveRequest {
                design: Arc::new(round_brilliant()),
                ..dummy_request(3)
            })
            .expect("accepted");
        let third = inbox.next();
        assert_eq!(third.generation, 3);
        assert!(matches!(third.outcome, SolveOutcome::Solved(Ok(_))));
    });
}

#[test]
fn the_end_of_a_request_is_chosen_in_one_order() {
    fn tag(outcome: &SolveOutcome) -> &'static str {
        match outcome {
            SolveOutcome::Solved(Ok(_)) => "solved",
            SolveOutcome::Solved(Err(DesignSolveError::Solve(SolveError::Cancelled))) => {
                "solve cancelled"
            }
            SolveOutcome::Verified(Err(DesignSolveError::Solve(SolveError::Cancelled))) => {
                "verify cancelled"
            }
            SolveOutcome::Displaced => "displaced",
            _ => "other",
        }
    }
    let solved = || SolveOutcome::Solved(Ok(Vec::new()));
    let verified = SolveKind::Verified {
        targets: ExternalProportions::default(),
        compute_baseline: false,
    };
    let failed = SolveOutcome::Verified(Err(DesignSolveError::Solve(SolveError::Cancelled)));
    let rows = [
        (&SolveKind::Full, false, false, solved(), "solved"),
        (&SolveKind::Full, true, false, solved(), "solve cancelled"),
        (&SolveKind::Full, true, true, solved(), "solve cancelled"),
        (&SolveKind::Full, false, true, solved(), "displaced"),
        (&verified, true, false, failed, "verify cancelled"),
        (&SolveKind::GhostPreview, true, false, solved(), "solve cancelled"),
    ];
    for (row, (kind, cancelled, superseded, outcome, expected)) in rows.into_iter().enumerate() {
        let end = end_of(kind, cancelled, superseded, outcome);
        assert_eq!(tag(&end), expected, "row {row}");
    }
}

#[test]
fn dropping_the_service_stops_the_running_solve() {
    on_ui_thread(|| {
        // The newest request runs.
        let (held, at_gate, open) = gate();
        let (running, inbox) = service(Some(held));
        let one = running.submit(dummy_request(1)).expect("the worker starts");
        at_gate.recv_timeout(WAIT).expect("request 1 is at the gate");
        drop(running);
        open.send(()).expect("the solve is held");
        let answer = inbox.next();
        assert_eq!(answer.generation, 1);
        assert_cancelled(answer.outcome);
        drop(one);
        assert!(inbox.is_closed());

        // The newest request waits.
        let (held, at_gate, open) = gate();
        let (waiting, inbox) = service(Some(held));
        let one = waiting.submit(dummy_request(1)).expect("the worker starts");
        at_gate.recv_timeout(WAIT).expect("request 1 is at the gate");
        let two = waiting.submit(dummy_request(2)).expect("accepted");
        drop(waiting);
        let first = inbox.next();
        assert_eq!(first.generation, 2);
        assert_cancelled(first.outcome);
        open.send(()).expect("the solve is held");
        let second = inbox.next();
        assert_eq!(second.generation, 1);
        assert!(matches!(second.outcome, SolveOutcome::Displaced));
        drop((one, two));
        assert!(inbox.is_closed());

        // No request at all.
        let (idle, inbox) = service(None);
        drop(idle);
        assert!(inbox.is_closed());
        assert!(inbox.results.try_recv().is_err());
    });
}

#[test]
fn a_refused_worker_is_an_error_and_the_next_request_solves() {
    on_ui_thread(|| {
        let (service, inbox) = service(None);
        let fault = refuse_next_thread("editor-solve");
        assert!(service.submit(dummy_request(1)).is_err());
        assert!(fault.reached());
        let _two = service.submit(dummy_request(2)).expect("the worker starts");
        let answer = inbox.next();
        assert_eq!(answer.generation, 2);
        assert!(matches!(answer.outcome, SolveOutcome::Solved(_)));
    });
}

#[test]
fn an_injected_panic_request_is_reported_and_the_next_request_still_solves() {
    on_ui_thread(|| {
        let (service, inbox) = service(None);
        let mut poisoned = dummy_request(1);
        poisoned.kind = SolveKind::PanicForTest;
        let _one = service.submit(poisoned).expect("the worker starts");
        let first = inbox.next();
        assert_eq!(first.generation, 1);
        assert!(
            matches!(first.outcome, SolveOutcome::Panicked(ref message) if message == "injected solver panic"),
            "the injected request must come back as Panicked"
        );
        let _two = service.submit(dummy_request(2)).expect("accepted");
        let second = inbox.next();
        assert_eq!(second.generation, 2);
        assert!(matches!(second.outcome, SolveOutcome::Solved(_)));
    });
}

#[test]
fn the_service_reports_the_last_state_of_a_solve() {
    on_ui_thread(|| {
        let (service, inbox) = service(None);
        let _handle = service
            .submit(SolveRequest {
                design: Arc::new(round_brilliant()),
                ..dummy_request(7)
            })
            .expect("the worker starts");
        assert_eq!(inbox.next().generation, 7);
        let reports: Vec<SolveProgressReport> = inbox.reports.try_iter().collect();
        assert!(!reports.is_empty(), "the solve reports its progress");
        assert!(reports.iter().all(|report| report.generation == 7));
        pump(500);
        assert_eq!(inbox.reports.try_iter().count(), 0, "nothing follows the result");
    });
}

// --- Request kinds ---

#[test]
fn a_ghost_preview_request_produces_a_plain_solve_outcome() {
    let request = SolveRequest {
        kind: SolveKind::GhostPreview,
        ..dummy_request(7)
    };
    let outcome = run_solve(&request, &AtomicBool::new(false), &|_| {});
    assert!(
        matches!(outcome, SolveOutcome::Solved(_)),
        "a ghost preview reports a plain solve, never a verified one"
    );
}

// --- Cancellation, on the largest real fixture ---

/// "PC 05.115 CrackOtto-Step" by Ottorino Invernizzi, 103 tiers -- the same
/// fixture `pleochroma-cut-core`'s own
/// `resolve_dirty_speed_on_a_large_real_design`/`cost_probe_large_real_meet_derived_design`
/// tests measure a 5.9s full solve against. Read from the design library
/// (`pleochroma_vault::test_designs`), `None` when the library or the design is missing.
fn crackotto_step_asc() -> Option<String> {
    pleochroma_vault::test_designs::asc(pleochroma_vault::test_designs::TestDesign::CrackOttoStep)
}

/// Rebuilds the SAME "mostly implicit `MeetExisting`, one `ScaleReference`
/// anchor per block" structure `pleochroma-cut-core`'s own (private)
/// `design_with_real_meet_structure` test helper builds, using only this
/// crate's public API: `Design::from_asc_schedule` pins every tier to
/// `ScaleReference` at import, but keeps each tier's real original classification
/// in `ConstraintTier::imported_meet` -- restoring that for every tier except
/// one anchor per block reproduces the real, mostly-non-anchor solve shape a
/// cancellation test needs (a design where every tier is already pinned solves
/// almost instantly, which would prove nothing about mid-solve cancellation).
fn crackotto_step_with_real_meet_structure() -> Option<Design> {
    let text = crackotto_step_asc()?;
    let schedule = pleochroma_formats::asc::parse_asc(&text).expect("fixture must parse");
    let mut design = Design::from_asc_schedule(PreformSpec::block(2.0, 1.0, 2.0), &schedule);
    assert_eq!(
        design.tiers.len(),
        103,
        "fixture must have its real tier count"
    );

    let inputs = design.meet_tier_inputs();
    let blocks = classify_blocks(&inputs);
    let mut anchor_kept = [false; 3];
    let block_slot = |b: Block| match b {
        Block::Crown => 0,
        Block::Pavilion => 1,
        Block::Girdle => 2,
    };
    for (i, tier) in design.tiers.iter_mut().enumerate() {
        let slot = block_slot(blocks[i]);
        if !anchor_kept[slot] {
            // Keep this tier's import-pinned ScaleReference as the block's one
            // anchor -- required by `Design::solve_with`'s missing-anchor check.
            anchor_kept[slot] = true;
            continue;
        }
        if let Some(original) = tier.imported_meet.clone() {
            tier.constraint = original;
        }
    }
    // Sanity: this fixture's tiers are documented as "every one... implicit
    // MeetExisting" (see `pleochroma-cut-core`'s own doc comment on the
    // equivalent test), so almost all 103 should now be non-anchor.
    let non_anchor = design
        .tiers
        .iter()
        .filter(|t| !matches!(t.constraint, MeetConstraint::ScaleReference(_)))
        .count();
    assert!(
        non_anchor > 90,
        "fixture must be mostly non-anchor for this to be a meaningful cancellation test, got {non_anchor}"
    );
    Some(design)
}

/// The one assertion both cancellation tests share: the outcome of a `SolveKind::Full` request
/// is the solver's `Cancelled` error, not a finished solve, another error or another kind.
fn assert_cancelled(outcome: SolveOutcome) {
    match outcome {
        SolveOutcome::Solved(Err(DesignSolveError::Solve(SolveError::Cancelled))) => {}
        SolveOutcome::Solved(Ok(_)) => {
            panic!("expected a cancelled solve, got a completed one")
        }
        SolveOutcome::Solved(Err(other)) => {
            panic!("expected a cancelled solve, got a different error: {other}")
        }
        SolveOutcome::Verified(_) | SolveOutcome::Panicked(_) | SolveOutcome::Displaced => {
            panic!("expected SolveKind::Full to produce SolveOutcome::Solved")
        }
    }
}

/// A request whose cancel flag is already set is cancelled by the
/// worker's own solve entry, on a controlled library-free design. This is the cancellation
/// assertion that never depends on an external fixture, a sleep or the clock.
#[test]
fn a_precancelled_request_is_cancelled_on_a_controlled_design() {
    let request = SolveRequest {
        design: Arc::new(round_brilliant()),
        generation: 0,
        kind: SolveKind::Full,
    };
    let cancel = AtomicBool::new(true);
    assert_cancelled(run_solve(&request, &cancel, &|_| {}));
    // The same request, not cancelled, finishes: the flag is what stopped the one above.
    let free = AtomicBool::new(false);
    assert!(matches!(
        run_solve(&request, &free, &|_| {}),
        SolveOutcome::Solved(Ok(_))
    ));
}

/// Cancelling in the middle of the largest real solve. The solver's
/// own first progress report is the worker-entry signal and raises the flag, so the cancel
/// always arrives after the solve is under way, whatever the scheduler does. The assertions are
/// that progress was reported (the solve was entered) and that the outcome is `Cancelled`; how
/// quickly it stops is a performance probe, not asserted here. Without the library the test
/// is skipped, which `asc` reports; the controlled-design test above still covers the
/// cancellation itself.
#[test]
fn cancel_during_a_large_real_solve_is_observed_after_the_solve_was_entered() {
    let Some(design) = crackotto_step_with_real_meet_structure() else {
        return;
    };
    let request = SolveRequest {
        design: Arc::new(design),
        generation: 0,
        kind: SolveKind::Full,
    };
    let cancel = AtomicBool::new(false);
    let reports = AtomicU64::new(0);
    let outcome = run_solve(&request, &cancel, &|_| {
        reports.fetch_add(1, Ordering::SeqCst);
        cancel.store(true, Ordering::SeqCst);
    });
    assert!(
        reports.load(Ordering::SeqCst) >= 1,
        "the solve reported no progress, so it was never entered"
    );
    assert_cancelled(outcome);
}

