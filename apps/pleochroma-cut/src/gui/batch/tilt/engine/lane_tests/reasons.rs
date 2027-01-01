//! What the summary line says about designs that failed and about a coordinator that was given
//! up.

use super::*;
use crate::gui::batch::{scripted_clock::ScriptedClock, tilt::wiring::report_of};

/// What a batch without local lanes came to.
struct Ended {
    waits: Vec<Duration>,
    counts: Counts,
    left: usize,
    line: String,
}

/// Runs one dispatcher without local lanes over `library(3)` with `fetch`.
fn remote_only(fetch: &RemoteFetch<'_>) -> Ended {
    let (db, ids) = library(3);
    let parts = Parts::of(&ids, false);
    let ctx = BatchContext::for_tests(&db, &parts.angle);
    let sweep = |_: &ResolvedDesign, _: &AtomicBool| -> Option<TiltPerformanceCurves> {
        panic!("no local lane runs here")
    };
    let clock = ScriptedClock::new();
    let now = || clock.now();
    let wait = |total: Duration, stop: &dyn Fn() -> bool| clock.wait(total, stop);
    let scripted = LaneClock {
        now: &now,
        wait: &wait,
    };
    let shared = lanes(&ctx, &parts, 3, &sweep, Some(fetch), scripted);
    run_remote_lane(&shared, &Weak::default(), fetch, parts.queue.may_return());
    let line = report_of(&ctx, &parts.tally, &parts.peer, 3, 0, false).line();
    Ended {
        waits: clock.waits(),
        counts: parts.tally.counts(),
        left: std::iter::from_fn(|| parts.queue.claim_shared()).count(),
        line,
    }
}

#[test]
fn remote_only_with_a_dead_coordinator_ends_with_its_reason() {
    let calls = AtomicU32::new(0);
    let fetch = |_: &ResolvedDesign,
                 _: &AtomicBool|
     -> Result<TiltPerformanceCurves, FetchEnd> {
        calls.fetch_add(1, Ordering::SeqCst);
        Err(FetchEnd::Short(Shortfall::Unreachable(
            "could not connect".into(),
        )))
    };
    let ended = remote_only(&fetch);
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert_eq!(ended.waits, [Duration::from_secs(1)]);
    assert_eq!(ended.counts, Counts::default());
    assert_eq!(ended.left, 3);
    assert_eq!(
        ended.line,
        "Computed tilt curves for 0 designs, 3 not reached. The remote coordinator was given up: \
         could not connect."
    );
}

#[test]
fn a_refused_design_is_named_under_remote_only() {
    let fetch = |resolved: &ResolvedDesign,
                 _: &AtomicBool|
     -> Result<TiltPerformanceCurves, FetchEnd> {
        if resolved.title == "Design 1" {
            Err(FetchEnd::Short(Shortfall::Refused(
                "the coordinator cannot take a material with color zones".into(),
            )))
        } else {
            Ok(flat_curves(2.0))
        }
    };
    let ended = remote_only(&fetch);
    assert_eq!(ended.waits, [] as [Duration; 0]);
    assert_eq!((ended.counts.computed, ended.counts.failed), (2, 1));
    assert_eq!(
        ended.line,
        "Computed tilt curves for 2 designs, 1 failed. Failed: 1 failed on the remote \
         coordinator (first: \"Design 1\": the coordinator cannot take a material with color \
         zones)."
    );
}

/// How the one design of a fresh library ends on a local lane, and what the batch notes.
fn local_end(
    claim: Option<i64>,
    sweep: impl Fn(&Mutex<Database>, i64, &AtomicBool) -> Option<TiltPerformanceCurves> + Sync,
) -> (Outcome, String) {
    let (db, ids) = library(1);
    let id = ids[0];
    let angle = Mutex::new(BTreeSet::new());
    let ctx = BatchContext::for_tests(&db, &angle);
    let sweep = |_: &ResolvedDesign, cancel: &AtomicBool| -> Option<TiltPerformanceCurves> {
        sweep(&db, id, cancel)
    };
    let outcome = process_local_entry(&ctx, &sweep, claim.unwrap_or(id), &AtomicBool::new(false));
    (outcome, ctx.failures.summary())
}

#[test]
fn every_failed_design_has_its_kind() {
    let angle = Mutex::new(BTreeSet::new());
    let no_facets = " Failed: 1 gave no stone to measure (first: \"Design 0\": it has no facets).";

    let unreadable = Refusing::new();
    unreadable.free();
    unreadable
        .raw
        .lock()
        .expect("lock")
        .execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE diagram_details;")
        .expect("the table is dropped");
    let ctx = BatchContext::for_tests(&unreadable.db, &angle);
    let never = |_: &ResolvedDesign, _: &AtomicBool| -> Option<TiltPerformanceCurves> {
        panic!("an unreadable record is not swept")
    };
    let outcome = process_local_entry(&ctx, &never, unreadable.id, &AtomicBool::new(false));
    assert_eq!(outcome, Outcome::Failed);
    let summary = ctx.failures.summary();
    assert!(
        summary.starts_with(" Failed: 1 could not be read (first: "),
        "{summary}"
    );

    let (outcome, summary) = local_end(None, |_, _, _| None);
    assert_eq!((outcome, summary.as_str()), (Outcome::Failed, no_facets));

    let (db, ids) = library(1);
    let ctx = BatchContext::for_tests(&db, &angle);
    let fetch = |_: &ResolvedDesign,
                 _: &AtomicBool|
     -> Result<TiltPerformanceCurves, FetchEnd> { Err(FetchEnd::NotMeasurable) };
    let step = process_remote_entry(&ctx, &fetch, ids[0], &AtomicBool::new(false), |_| {});
    assert_eq!(step, RemoteStep::Unsent(Outcome::Failed));
    assert_eq!(ctx.failures.summary(), no_facets);

    let refusing = Refusing::new();
    let ctx = BatchContext {
        retry_wait: &|_, _| true,
        ..BatchContext::for_tests(&refusing.db, &angle)
    };
    let sweep = |_: &ResolvedDesign, _: &AtomicBool| Some(flat_curves(2.0));
    let outcome = process_local_entry(&ctx, &sweep, refusing.id, &AtomicBool::new(false));
    assert_eq!(outcome, Outcome::Failed);
    let summary = ctx.failures.summary();
    assert!(
        summary.starts_with(" Failed: 1 could not be saved (first: \"Design 0\": "),
        "{summary}"
    );
    assert!(summary.contains("disk full"), "{summary}");
}

#[test]
fn a_panic_is_an_internal_failure_and_what_did_not_fail_notes_nothing() {
    let (db, ids) = library(1);
    let parts = Parts::of(&ids, true);
    let ctx = BatchContext::for_tests(&db, &parts.angle);
    let boom = |_: &ResolvedDesign, _: &AtomicBool| -> Option<TiltPerformanceCurves> {
        panic!("boom")
    };
    let shared = lanes(&ctx, &parts, 1, &boom, None, LaneClock::real());
    run_local_lane(&shared, &Weak::default());
    assert_eq!(parts.tally.counts().failed, 1);
    assert_eq!(
        ctx.failures.summary(),
        " Failed: 1 stopped by an internal error (first: boom)."
    );

    let gone = local_end(Some(999_999), |_, _, _| None);
    assert_eq!(gone, (Outcome::Gone, String::new()));
    let cancelled = local_end(None, |_, _, cancel| {
        cancel.store(true, Ordering::Relaxed);
        None
    });
    assert_eq!(cancelled, (Outcome::Cancelled, String::new()));
    let stale = local_end(None, |db, id, _| {
        db.lock()
            .expect("lock")
            .set_diagram_frosting(id, &[StoredTierFrosting::whole(1)])
            .expect("the frosting stores");
        Some(flat_curves(2.0))
    });
    assert_eq!(stale, (Outcome::Stale, String::new()));

    let (db, _) = library(0);
    let broken = store_titled_design_file(
        &db.lock().expect("lock"),
        "Broken",
        "broken.psdd",
        b"not a design".to_vec(),
    );
    let angle = Mutex::new(BTreeSet::new());
    let ctx = BatchContext::for_tests(&db, &angle);
    let sweep = |_: &ResolvedDesign, _: &AtomicBool| Some(flat_curves(2.0));
    let outcome = process_local_entry(&ctx, &sweep, broken, &AtomicBool::new(false));
    assert_eq!(outcome, Outcome::Skipped);
    assert_eq!(ctx.failures.summary(), "");
    let skipped = ctx.skipped.summary();
    assert!(skipped.starts_with(" Skipped 1 design: 1 "), "{skipped}");
}
