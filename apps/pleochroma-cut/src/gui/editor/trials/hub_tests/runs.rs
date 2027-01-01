//! The hub's two runs, "Re-score Trials" and "Measure the Pattern": how each one ends, a refused
//! thread, and the Baseline figures that are kept.

use super::{
    super::{Hub, pattern_measure, rescore, test_support::brilliant},
    keep, measurement_started, shows_pattern, two_trials,
};
use crate::{
    gui::{
        background::PolledJob,
        editor::{material_lookup::design_stone_material, state::EditorState},
        messages::MessageKind,
        thread_start::refusal_sentence,
    },
    harness_support::refuse_next_thread,
};
use pleochroma::color::metrics::PatternFigures;
use pleochroma_editor::{
    sweep::{Cancelled, NoStoneReason, ScoreOutcome},
    trials::{MeasuredPattern, NoPattern},
};
use std::{
    sync::{Arc, Mutex, atomic::AtomicBool, mpsc},
    time::Duration,
};

/// A run over three trials whose second one `second` scores; the others give no stone.
fn run_three(second: impl Fn() -> Result<ScoreOutcome, Cancelled>) -> Vec<rescore::Scored> {
    let items: Vec<rescore::Item> = (1..=3)
        .map(|number| rescore::Item {
            number,
            design: brilliant(),
            filed_under: format!("k{number}"),
            solved: None,
        })
        .collect();
    let results = Mutex::new(Vec::new());
    rescore::run_with(&items, &AtomicBool::new(false), &results, |item| {
        if item.number == 2 {
            second()
        } else {
            Ok(ScoreOutcome::NoStone(NoStoneReason::DoesNotClose))
        }
    });
    results.into_inner().expect("no thread panicked")
}

/// A scored entry of trial `number` that ended as `outcome`.
fn scored(number: u32, outcome: rescore::Outcome) -> rescore::Scored {
    rescore::Scored {
        number,
        outcome,
        filed_under: format!("k{number}"),
    }
}

/// A hub with `count` trials and an ended re-score of `results` asked under "now".
fn rescored(count: u32, results: Vec<rescore::Scored>) -> Hub {
    let mut hub = Hub::default();
    let state = EditorState::fresh();
    for _ in 0..count {
        keep(&mut hub, &state);
    }
    let mut run = rescore::Run::over(results);
    "now".clone_into(&mut run.asked_under);
    hub.rescoring = Some(run);
    hub
}

/// A job that runs until it is dropped, and then sends on `ended`.
fn endless_job(ended: mpsc::Sender<()>) -> PolledJob<()> {
    PolledJob::start("trials-rescore", 1, move |control| {
        while !control.cancelled() {
            std::thread::yield_now();
        }
        let _ = ended.send(());
    })
    .expect("the thread starts")
}

#[test]
fn a_trial_that_breaks_the_scoring_is_named_and_the_others_are_scored() {
    let results = run_three(|| panic!("degenerate"));
    let no_stone = rescore::Outcome::NoStone;
    assert_eq!(
        results,
        [
            scored(1, no_stone.clone()),
            scored(2, rescore::Outcome::Failed),
            scored(3, no_stone),
        ]
    );

    let mut hub = rescored(3, results);
    assert_eq!(
        hub.poll_rescore().as_deref(),
        Some("Trial 2 could not be scored: the work stopped because of an internal error.")
    );
    assert!(hub.rescoring.is_none());
    assert_eq!(
        hub.book.no_stone.iter().copied().collect::<Vec<_>>(),
        [1, 3]
    );
    let second = hub.book.list.get(2).expect("kept");
    assert!(!hub.book.wants_rescore(second, "now"));
    assert!(hub.book.wants_rescore(second, "other"));
    assert_eq!(hub.poll_rescore(), None);
}

#[test]
fn a_cancelled_rescore_stops_without_a_word() {
    let results = run_three(|| Err(Cancelled));
    let first = [scored(1, rescore::Outcome::NoStone)];
    assert_eq!(results, first);

    let mut over = rescored(3, results);
    assert_eq!(over.poll_rescore(), None);
    assert!(over.rescoring.is_none());
    assert!(over.book.no_stone.contains(&1));

    let mut running = rescored(3, Vec::new());
    let (ended, _receiver) = mpsc::channel();
    running.rescoring = Some(rescore::Run {
        job: endless_job(ended),
        results: Arc::new(Mutex::new(first.to_vec())),
        asked_under: "now".to_owned(),
        ticket: None,
    });
    assert_eq!(running.poll_rescore(), None);
    assert!(running.rescoring.is_some());
    assert!(running.book.no_stone.contains(&1));
}

#[test]
fn a_failed_trial_that_was_deleted_is_not_named() {
    let failed = |number| scored(number, rescore::Outcome::Failed);
    let mut hub = rescored(3, vec![failed(1), failed(2), failed(3)]);
    assert!(hub.book.remove(2));
    assert_eq!(
        hub.poll_rescore().as_deref(),
        Some("Trials 1 and 3 could not be scored: the work stopped because of an internal error.")
    );

    let mut without = rescored(3, vec![failed(2)]);
    assert!(without.book.remove(2));
    assert_eq!(without.poll_rescore(), None);
}

#[test]
fn a_dead_thread_says_so() {
    let mut hub = two_trials();
    let mut job = PolledJob::start(
        "trials-pattern",
        1,
        |_| -> Result<MeasuredPattern, NoPattern> { panic!("x") },
    )
    .expect("the thread starts");
    job.wait();
    hub.pattern_stamp = hub.current_stamp();
    let mut run = pattern_measure::Run::finished(1, &Err(NoPattern::Cancelled));
    run.job = job;
    hub.pattern_run = Some(run);
    assert_eq!(
        hub.poll_pattern(),
        Some((
            MessageKind::Error,
            "The pattern could not be measured: the work stopped because of an internal error."
                .to_owned()
        ))
    );
    assert!(hub.pattern_run.is_none());

    let mut run = rescore::Run::over(Vec::new());
    run.job = PolledJob::start("trials-rescore", 1, |_| panic!("x")).expect("the thread starts");
    run.job.wait();
    hub.rescoring = Some(run);
    assert_eq!(
        hub.poll_rescore().as_deref(),
        Some("The trials could not be scored: the work stopped because of an internal error.")
    );
    assert!(hub.rescoring.is_none());
}

#[test]
fn every_end_of_a_measurement_is_told_as_it_should_be() {
    let with = |result| {
        let mut hub = two_trials();
        hub.pattern_stamp = hub.current_stamp();
        hub.pattern_filed = hub.book.list.get(1).expect("kept").material_key.clone();
        hub.pattern_run = Some(pattern_measure::Run::finished(1, &result));
        hub
    };
    let measured = MeasuredPattern {
        trial: PatternFigures::default(),
        baseline: None,
    };

    let mut ok = with(Ok(measured));
    assert_eq!(ok.poll_pattern(), None);
    assert!(shows_pattern(&ok, 1));

    let mut no_stone = with(Err(NoPattern::NoStone));
    assert_eq!(
        no_stone.poll_pattern(),
        Some((
            MessageKind::Info,
            "This design does not close into a stone, so it has no pattern to measure.".to_owned()
        ))
    );
    assert!(no_stone.pattern_run.is_none());

    let mut cancelled = with(Err(NoPattern::Cancelled));
    assert_eq!(cancelled.poll_pattern(), None);

    let mut running = two_trials();
    running.pattern_stamp = running.current_stamp();
    let mut run = pattern_measure::Run::finished(1, &Err(NoPattern::Cancelled));
    run.job = PolledJob::start(
        "trials-pattern",
        1,
        |control| -> Result<MeasuredPattern, NoPattern> {
            while !control.cancelled() {
                std::thread::yield_now();
            }
            Err(NoPattern::Cancelled)
        },
    )
    .expect("the thread starts");
    running.pattern_run = Some(run);
    assert_eq!(running.poll_pattern(), None);
    assert!(running.pattern_run.is_some());

    let mut stale = with(Ok(measured));
    stale.book.current_key = "another material".to_owned();
    assert_eq!(stale.poll_pattern(), None);
    assert!(stale.pattern_run.is_none());

    assert_eq!(two_trials().poll_pattern(), None);
}

#[test]
fn the_baseline_is_traced_once_per_stamp() {
    use pattern_measure::BaselineJob;
    let subject = || {
        Some(pattern_measure::Subject {
            design: brilliant(),
            solved: None,
        })
    };
    let deliver = |hub: &mut Hub, baseline: Option<PatternFigures>| {
        measurement_started(hub, 1);
        let measured = MeasuredPattern {
            trial: PatternFigures::default(),
            baseline,
        };
        hub.pattern_run = Some(pattern_measure::Run::finished(1, &Ok(measured)));
        assert_eq!(hub.poll_pattern(), None);
    };
    let is_trace = |job: BaselineJob| matches!(job, BaselineJob::Trace(_));

    assert!(matches!(
        two_trials().baseline_job(None),
        BaselineJob::Known(None)
    ));
    let mut hub = two_trials();
    assert!(is_trace(hub.baseline_job(subject())));

    deliver(&mut hub, Some(PatternFigures::default()));
    assert!(matches!(
        hub.baseline_job(subject()),
        BaselineJob::Known(Some(figures)) if *figures == PatternFigures::default()
    ));

    let key = hub.book.current_key.clone();
    hub.book.current_key = "another material".to_owned();
    assert!(is_trace(hub.baseline_job(subject())));

    hub.book.current_key = key;
    hub.baseline_pattern.as_mut().expect("kept").0.1 += 1;
    assert!(is_trace(hub.baseline_job(subject())));
    hub.baseline_pattern.as_mut().expect("kept").0.1 -= 1;

    deliver(&mut hub, None);
    assert!(matches!(
        hub.baseline_job(subject()),
        BaselineJob::Known(None)
    ));

    hub.clear_for_new_design();
    assert!(is_trace(hub.baseline_job(subject())));
}

#[test]
fn a_refused_trial_or_tune_thread_is_an_error_and_the_next_start_works() {
    let design = brilliant();
    let material = design_stone_material(&design, &[]).expect("the material resolves");
    let refused_with = |what: &str, error: &std::io::Error| {
        let wanted = format!("{what}: the worker thread could not be created (");
        assert!(refusal_sentence(what, error).starts_with(&wanted));
    };

    let job = || rescore::Job {
        items: Vec::new(),
        material: material.clone(),
    };
    let fault = refuse_next_thread("trials-rescore");
    let Err(error) = rescore::start(job()) else {
        panic!("the refused thread started");
    };
    assert!(fault.reached());
    refused_with("The trials could not be scored", &error);
    assert!(rescore::start(job()).is_ok());

    let job = || pattern_measure::Job {
        number: 1,
        trial: pattern_measure::Subject {
            design: design.clone(),
            solved: None,
        },
        baseline: pattern_measure::BaselineJob::Known(None),
        material: material.clone(),
    };
    let fault = refuse_next_thread("trials-pattern");
    let Err(error) = pattern_measure::start(job()) else {
        panic!("the refused thread started");
    };
    assert!(fault.reached());
    refused_with("The pattern could not be measured", &error);
    assert!(pattern_measure::start(job()).is_ok());
}

#[test]
fn a_run_reports_its_total_and_stops_when_it_is_dropped() {
    let design = brilliant();
    let material = design_stone_material(&design, &[]).expect("the material resolves");
    let items = |count: u32| rescore::Job {
        items: (1..=count)
            .map(|number| rescore::Item {
                number,
                design: design.clone(),
                filed_under: "now".to_owned(),
                solved: None,
            })
            .collect(),
        material: material.clone(),
    };
    let mut run = rescore::start(items(3)).expect("the thread starts");
    assert_eq!(run.job.total(), 3);
    run.job.wait();
    let numbers: Vec<u32> = run.drain().iter().map(|scored| scored.number).collect();
    assert_eq!(numbers, [1, 2, 3]);
    assert_eq!(run.drain(), [] as [crate::gui::editor::trials::rescore::Scored; 0]);

    let mut empty = rescore::start(items(0)).expect("the thread starts");
    empty.job.wait();
    assert_eq!(empty.drain(), [] as [crate::gui::editor::trials::rescore::Scored; 0]);

    let (ended, receiver) = mpsc::channel();
    let run = rescore::Run {
        job: endless_job(ended),
        results: Arc::new(Mutex::new(Vec::new())),
        asked_under: String::new(),
        ticket: None,
    };
    drop(run);
    assert_eq!(receiver.recv_timeout(Duration::from_secs(60)), Ok(()));
}
