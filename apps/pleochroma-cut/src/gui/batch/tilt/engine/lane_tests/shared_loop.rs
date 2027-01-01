//! The tilt dispatchers on the shared loop: one record of the coordinator for the whole batch,
//! and every end of one remote design.

use super::*;
use crate::gui::batch::scripted_clock::ScriptedClock;

/// The answer of a coordinator whose connection was cut.
fn lost() -> Result<TiltPerformanceCurves, FetchEnd> {
    Err(FetchEnd::Short(Shortfall::Lost("cut off".into())))
}

/// A fetch that always ends as `end`.
fn answering(
    end: FetchEnd,
) -> impl Fn(&ResolvedDesign, &AtomicBool) -> Result<TiltPerformanceCurves, FetchEnd> + Sync {
    move |_: &ResolvedDesign, _: &AtomicBool| Err(end.clone())
}

/// What `process_remote_entry` makes of `id`, and the titles it reports.
fn sent(ctx: &BatchContext<'_>, id: i64, fetch: &RemoteFetch<'_>) -> (RemoteStep, Vec<String>) {
    let mut titles = Vec::new();
    let step = process_remote_entry(ctx, fetch, id, &AtomicBool::new(false), |title| {
        titles.push(title.to_owned());
    });
    (step, titles)
}

#[test]
fn five_failures_in_all_pause_every_dispatcher() {
    let (db, ids) = library(8);
    let parts = Parts::of(&ids, true);
    let ctx = BatchContext::for_tests(&db, &parts.angle);
    let sweep = |_: &ResolvedDesign, _: &AtomicBool| -> Option<TiltPerformanceCurves> {
        panic!("no local lane runs here")
    };
    let calls = AtomicU32::new(0);
    let fetch = |_: &ResolvedDesign,
                 _: &AtomicBool|
     -> Result<TiltPerformanceCurves, FetchEnd> {
        calls.fetch_add(1, Ordering::SeqCst);
        lost()
    };
    let clock = ScriptedClock::new();
    let waits = Mutex::new(Vec::new());
    let now = || clock.now();
    let wait = |total: Duration, stop: &dyn Fn() -> bool| {
        waits.lock().expect("lock").push(total.as_secs());
        if total == Duration::from_secs(120) {
            parts.cancel.store(true, Ordering::Relaxed);
        } else {
            clock.wait(total, stop);
        }
    };
    let scripted = LaneClock {
        now: &now,
        wait: &wait,
    };
    let shared = lanes(&ctx, &parts, 8, &sweep, Some(&fetch), scripted);

    for _ in 0..4 {
        parts.cancel.store(false, Ordering::Relaxed);
        run_remote_lane(&shared, &Weak::default(), &fetch, parts.queue.may_return());
    }
    assert_eq!(calls.load(Ordering::SeqCst), 5);
    assert_eq!(
        *waits.lock().expect("lock"),
        [1, 2, 4, 8, 120, 120, 120, 120]
    );
    for &id in &ids[..5] {
        assert_eq!(parts.queue.claim_local(), Some(id), "handed back");
    }
    assert_eq!(parts.queue.claim_local(), Some(ids[5]), "the shared pool");

    clock.wait(Duration::from_secs(120), &|| false);
    parts.cancel.store(false, Ordering::Relaxed);
    run_remote_lane(&shared, &Weak::default(), &fetch, parts.queue.may_return());
    assert_eq!(calls.load(Ordering::SeqCst), 6);
    assert_eq!(waits.lock().expect("lock").last(), Some(&120));
    assert_eq!(parts.tally.counts(), Counts::default());
}

#[test]
fn a_design_the_remote_lost_is_computed_here_exactly_once() {
    let (db, ids) = library(2);
    let parts = Parts::of(&ids, true);
    let ctx = BatchContext::for_tests(&db, &parts.angle);
    let swept = Mutex::new(Vec::new());
    let sweep = |resolved: &ResolvedDesign, _: &AtomicBool| -> Option<TiltPerformanceCurves> {
        swept.lock().expect("lock").push(resolved.title.clone());
        Some(flat_curves(1.0))
    };
    let calls = AtomicU32::new(0);
    let fetch = |_: &ResolvedDesign,
                 _: &AtomicBool|
     -> Result<TiltPerformanceCurves, FetchEnd> {
        if calls.fetch_add(1, Ordering::SeqCst) == 0 {
            lost()
        } else {
            Ok(flat_curves(2.0))
        }
    };
    let clock = ScriptedClock::new();
    let now = || clock.now();
    let wait = |total: Duration, stop: &dyn Fn() -> bool| clock.wait(total, stop);
    let scripted = LaneClock {
        now: &now,
        wait: &wait,
    };
    let shared = lanes(&ctx, &parts, 2, &sweep, Some(&fetch), scripted);

    run_remote_lane(&shared, &Weak::default(), &fetch, parts.queue.may_return());
    assert_eq!(parts.queue.returns_open(), 0);
    run_local_lane(&shared, &Weak::default());

    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert_eq!(clock.waits(), [Duration::from_secs(1)]);
    assert_eq!(*swept.lock().expect("lock"), ["Design 0"]);
    assert_eq!(
        parts.tally.counts(),
        Counts {
            computed: 2,
            ..Counts::default()
        }
    );
    assert_eq!(stored(&db, ids[0]), Some(flat_curves(1.0)));
    assert_eq!(stored(&db, ids[1]), Some(flat_curves(2.0)));
    assert_eq!(ctx.failures.summary(), "");
}

#[test]
fn each_end_of_a_remote_design_is_named() {
    let expected_titles = ["Design 0"];

    let (db, _) = library(1);
    let angle = Mutex::new(BTreeSet::new());
    let ctx = BatchContext::for_tests(&db, &angle);
    let never = |_: &ResolvedDesign,
                 _: &AtomicBool|
     -> Result<TiltPerformanceCurves, FetchEnd> {
        panic!("a design that is gone is never sent")
    };
    let (step, titles) = sent(&ctx, 999_999, &never);
    assert_eq!(step, RemoteStep::Unsent(Outcome::Gone));
    assert_eq!(titles, [] as [String; 0]);

    for (end, expected) in [
        (FetchEnd::Cancelled, RemoteStep::Unsent(Outcome::Cancelled)),
        (
            FetchEnd::NotMeasurable,
            RemoteStep::Unsent(Outcome::Failed),
        ),
        (
            FetchEnd::Short(Shortfall::Busy("x".into())),
            RemoteStep::Short {
                title: "Design 0".to_owned(),
                short: Shortfall::Busy("x".into()),
            },
        ),
    ] {
        let (db, ids) = library(1);
        let ctx = BatchContext::for_tests(&db, &angle);
        let (step, titles) = sent(&ctx, ids[0], &answering(end));
        assert_eq!(step, expected);
        assert_eq!(titles, expected_titles);
        assert_eq!(stored(&db, ids[0]), None);
    }

    let arrived = |_: &ResolvedDesign, _: &AtomicBool| -> Result<TiltPerformanceCurves, FetchEnd> {
        Ok(flat_curves(2.0))
    };
    let (db, ids) = library(1);
    let ctx = BatchContext::for_tests(&db, &angle);
    let (step, titles) = sent(&ctx, ids[0], &arrived);
    assert_eq!(step, RemoteStep::Answered(Outcome::Computed));
    assert_eq!(titles, expected_titles);
    assert_eq!(stored(&db, ids[0]), Some(flat_curves(2.0)));

    let (db, ids) = library(1);
    let ctx = BatchContext::for_tests(&db, &angle);
    let id = ids[0];
    let frosting = |_: &ResolvedDesign,
                    _: &AtomicBool|
     -> Result<TiltPerformanceCurves, FetchEnd> {
        db.lock()
            .expect("lock")
            .set_diagram_frosting(id, &[StoredTierFrosting::whole(1)])
            .expect("the frosting stores");
        Ok(flat_curves(2.0))
    };
    let (step, titles) = sent(&ctx, id, &frosting);
    assert_eq!(step, RemoteStep::Answered(Outcome::Stale));
    assert_eq!(titles, expected_titles);
    assert_eq!(stored(&db, id), None);

    let refusing = Refusing::new();
    let ctx = BatchContext {
        retry_wait: &|_, _| true,
        ..BatchContext::for_tests(&refusing.db, &angle)
    };
    let (step, titles) = sent(&ctx, refusing.id, &arrived);
    assert_eq!(step, RemoteStep::Answered(Outcome::Failed));
    assert_eq!(titles, expected_titles);
    assert_eq!(stored(&refusing.db, refusing.id), None);
}
