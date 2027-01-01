//! What the figures say: the design's own rows with or without changes, and the one sentence
//! under them. Figures are written by hand; no stone is scored.

use super::{
    book::{BaselineBook, ScoreJob, ScoredPart, Side},
    present::{
        BASELINE_NOT_SCORED, DESIGN_NOT_SCORED, Origin, TILT_NOT_MEASURED, View, card_of,
        material_label,
    },
    tests::{brilliant, metrics},
};
use crate::{material_lookup::design_stone_material, sweep::RowMetrics};
use pleochroma::color::metrics::FaceAppearance;
use std::sync::Arc;

/// The rows of `metrics(20.0, 0)`, in the card's order.
const ROWS: [(&str, &str); 7] = [
    ("Brilliance", "20.0 %"),
    ("Fire", "4.0 %"),
    ("Scintillation", "30.0 %"),
    ("Windowing", "20.0 %"),
    ("Extinction", "15.0 %"),
    ("Yield", "38.0 %"),
    ("Problem Facets", "0"),
];

/// The figures of the design now: `metrics(20.0, 0)` with 7 % of the face dark for the head.
fn rated() -> RowMetrics {
    RowMetrics {
        appearance: Some(FaceAppearance {
            lit_pct: 60.0,
            window_pct: 10.0,
            extinct_pct: 30.0,
            extinct_by_head_pct: 7.0,
        }),
        ..metrics(20.0, 0)
    }
}

/// The view shows the design's rows, their readout and their copied text, with no change.
fn assert_alone(view: &View, step: &str) {
    let rows: Vec<(&str, &str)> = view
        .cells
        .iter()
        .map(|cell| (cell.name.as_str(), cell.value.as_str()))
        .collect();
    assert_eq!(rows, ROWS, "{step}");
    assert!(
        view.cells
            .iter()
            .all(|cell| cell.delta.is_empty() && cell.tone == 0 && cell.text == cell.value),
        "{step}: {:?}",
        view.cells
    );
    assert_eq!(
        view.readout.extinction_note, "7 % of the face shows your own shadow.",
        "{step}"
    );
    let card = card_of(&view.cells, "");
    assert!(!card.compared, "{step}");
    assert_eq!(
        card.copy_text,
        "Scored under the grading tray, head shadow 16\u{b0}\nBrilliance 20.0 %\nFire 4.0 %\n\
         Scintillation 30.0 %\nWindowing 20.0 %\nExtinction 15.0 %",
        "{step}"
    );
}

/// The same rows with a change beside each.
fn assert_compared(view: &View, step: &str) {
    let values: Vec<&str> = view.cells.iter().map(|cell| cell.value.as_str()).collect();
    assert_eq!(values, ROWS.map(|(_, value)| value), "{step}");
    assert!(
        view.cells.iter().all(|cell| !cell.delta.is_empty()),
        "{step}: {:?}",
        view.cells
    );
    assert!(card_of(&view.cells, "").compared, "{step}");
}

/// Runs the next job, which is `side`'s, and files `figures`.
fn run(book: &mut BaselineBook, side: Side, figures: Option<RowMetrics>) {
    let job = book.next_job(1300).expect("a job is due");
    assert_eq!(job.side, side);
    book.file_parts(
        job,
        Some(ScoredPart {
            key: "key".to_owned(),
            metrics: figures,
            tilt_profiles: None,
        }),
    );
}

/// Fails when the design's figures wait for a Baseline: with none held, and while a new one
/// is being scored. The changes join once it is scored.
#[test]
fn the_design_shows_its_figures_before_there_is_a_baseline_to_compare_with() {
    let (design, solved) = brilliant();
    let mut book = BaselineBook::new();
    book.tick(1000, 1, false);
    let _ = book.feed(&Arc::new(design.clone()), &solved, 1, 1000);
    run(&mut book, Side::Design, Some(rated()));
    let view = book.view(1300, false, Origin::Set.label(), 90);
    assert_alone(&view, "no Baseline");
    assert_eq!(view.note, "");

    assert!(!book.baseline_installed(1, Origin::Optimize, None, &design, 1300));
    let view = book.view(1300, true, Origin::Set.label(), 90);
    assert_alone(&view, "being scored");
    assert_eq!(view.note, "Scoring the Baseline...");

    run(&mut book, Side::Baseline, Some(metrics(28.0, 0)));
    let view = book.view(1300, true, Origin::Set.label(), 90);
    assert_compared(&view, "scored");
    assert_eq!(view.cells[0].delta, "\u{2212}8.0", "20.0 against 28.0");
}

/// Fails when the figures go while the Baseline's are of other optics than the design's and
/// no earlier set matches.
#[test]
fn a_baseline_of_other_optics_leaves_the_designs_figures() {
    let (design, solved) = brilliant();
    let mut book = BaselineBook::new();
    book.tick(1000, 1, false);
    assert!(!book.baseline_installed(1, Origin::Opened, Some(1), &design, 1000));
    let _ = book.feed(&Arc::new(design.clone()), &solved, 1, 1000);
    run(&mut book, Side::Baseline, Some(metrics(20.0, 0)));
    run(&mut book, Side::Design, Some(rated()));
    // Twice other optics before the design follows: neither set of the Baseline is its own.
    for optics in ["two", "three"] {
        book.set_library_optics(optics.to_owned());
        run(&mut book, Side::Baseline, Some(metrics(20.0, 0)));
    }
    let view = book.view(1300, true, Origin::Set.label(), 90);
    assert_alone(&view, "other optics");
    let material = material_label(&design.material);
    assert_eq!(view.note, format!("Scoring the Baseline for {material}..."));

    run(&mut book, Side::Design, Some(rated()));
    let view = book.view(1300, true, Origin::Set.label(), 90);
    assert_compared(&view, "the design follows");
}

/// Fails when a Baseline without a stone hides the figures of a design that has one.
#[test]
fn a_baseline_without_a_stone_leaves_the_designs_figures() {
    let mut book = opened();
    score(&mut book, None, Some(rated()));
    let view = book.view(1300, true, Origin::Set.label(), 90);
    assert_alone(&view, "no stone");
    assert!(view.note_names_baseline);
}

const SOLVE_FIRST: &str = "Solve the design first, then measure the tilt.";

/// A book with an opened Baseline and the solved design fed at 1000 ms.
fn opened() -> BaselineBook {
    let (design, solved) = brilliant();
    let mut book = BaselineBook::new();
    book.tick(1000, 1, false);
    assert!(!book.baseline_installed(1, Origin::Opened, Some(1), &design, 1000));
    let _ = book.feed(&Arc::new(design.clone()), &solved, 1, 1000);
    book
}

/// Runs the Baseline job and the design job with the figures `baseline` and `design`.
fn score(book: &mut BaselineBook, baseline: Option<RowMetrics>, design: Option<RowMetrics>) {
    run(book, Side::Baseline, baseline);
    run(book, Side::Design, design);
}

fn said(book: &mut BaselineBook, now_ms: u64) -> (String, bool) {
    let view = book.view(now_ms, true, Origin::Set.label(), 90);
    (view.note, view.note_names_baseline)
}

/// Fails when the re-scored sentence stays past six seconds, comes back afterwards, or is not
/// marked as talk about the Baseline.
#[test]
fn the_re_scored_sentence_stays_six_seconds_from_when_it_is_first_shown() {
    let mut book = opened();
    let figures = Some(metrics(20.0, 0));
    score(&mut book, figures, figures);
    book.set_library_optics("edited".to_owned());
    score(&mut book, figures, figures);
    let (note, about_baseline) = said(&mut book, 2000);
    assert!(note.starts_with("Baseline re-scored for "), "{note}");
    assert!(about_baseline);
    assert_eq!(said(&mut book, 7999).0, note);
    assert_eq!(said(&mut book, 8000), (String::new(), false));
    assert_eq!(said(&mut book, 9000).0, "", "said once");
}

/// Fails when the refusal is not handed to the front end exactly once, or stays after the
/// solve that answers it.
#[test]
fn a_refused_tilt_measurement_is_answered_once_and_a_solve_ends_the_sentence() {
    let (design, solved) = brilliant();
    let mut book = BaselineBook::new();
    book.tick(1000, 1, false);
    let _ = book.feed(&Arc::new(design.clone()), &solved, 1, 1000);
    assert_eq!(book.tick(1000, 2, false), None, "nothing was asked");
    assert!(!book.toggle_tilt(false));
    assert_eq!(book.tick(2000, 2, false).as_deref(), Some(SOLVE_FIRST));
    assert_eq!(book.tick(2100, 2, false), None, "once");
    assert_eq!(said(&mut book, 2100), (SOLVE_FIRST.to_owned(), false));
    let _ = book.feed(&Arc::new(design), &solved, 2, 2200);
    assert_eq!(said(&mut book, 2200).0, "", "the design is solved");
}

/// Fails when a material that does not resolve is said for a while only, stays after it
/// resolves, or a tilt request for it is left waiting.
#[test]
fn a_material_that_does_not_resolve_is_said_for_as_long_as_that_holds() {
    const GONE: &str = "Material My Quartz is not in the library. Pick a material in the \
                        Stone tab, or save the custom material again.";
    let mut book = opened();
    let mut design = brilliant().0;
    design.material.name = Some("My Quartz".to_owned());
    let _ = book.set_material(design_stone_material(&design, &[]));
    assert_eq!(said(&mut book, 1000), (GONE.to_owned(), false));
    assert_eq!(said(&mut book, 100_000).0, GONE);

    assert!(!book.toggle_tilt(false));
    assert_eq!(book.tick(100_000, 1, false).as_deref(), Some(GONE));
    let view = book.view(100_000, true, Origin::Set.label(), 90);
    assert!(!view.status.measuring_tilt, "nothing waits");

    let _ = book.set_material(design_stone_material(&brilliant().0, &[]));
    assert_eq!(said(&mut book, 200_000).0, "");
}

/// Takes the job that is due at `now_ms` and lets it die.
fn fail_due(book: &mut BaselineBook, now_ms: u64) -> ScoreJob {
    let job = book.next_job(now_ms).expect("a job is due");
    book.fail_job(job, now_ms);
    job
}

fn due_side(book: &mut BaselineBook, now_ms: u64) -> Option<Side> {
    book.next_job(now_ms).map(|job| job.side)
}

/// Fails when a job that died is offered again without another question, or another question
/// does not offer it.
#[test]
fn a_failed_score_is_not_asked_again_until_something_changes() {
    let (design, solved) = brilliant();
    let mut book = opened();
    assert_eq!(fail_due(&mut book, 1300).side, Side::Baseline);
    assert_eq!(fail_due(&mut book, 1300).side, Side::Design);
    assert_eq!(book.next_job(1300), None);
    assert_eq!(book.next_job(100_000), None);
    let view = book.view(1300, true, Origin::Set.label(), 90);
    assert!(!view.status.busy);
    assert_eq!(view.cells, Vec::new());
    assert_eq!(said(&mut book, 1300), (DESIGN_NOT_SCORED.to_owned(), false));

    let mut solved_again = book.clone();
    let _ = solved_again.feed(&Arc::new(design.clone()), &solved, 1, 2000);
    let job = solved_again.next_job(2300).expect("a new solve");
    assert_eq!(job.side, Side::Design);
    solved_again.file_parts(
        job,
        Some(ScoredPart {
            key: "key".to_owned(),
            metrics: Some(rated()),
            tilt_profiles: None,
        }),
    );
    assert_eq!(solved_again.next_job(2300), None, "the Baseline's is unchanged");

    let mut edited = book.clone();
    edited.set_library_optics("edited".to_owned());
    assert_eq!(due_side(&mut edited, 1300), Some(Side::Baseline));

    let mut material = book.clone();
    let mut quartz = design.clone();
    quartz.material.name = Some("Quartz".to_owned());
    let _ = material.set_material(design_stone_material(&quartz, &[]));
    assert_eq!(due_side(&mut material, 1300), Some(Side::Baseline));

    let mut set = book.clone();
    let _ = set.baseline_installed(2, Origin::Set, None, &design, 1400);
    assert_eq!(due_side(&mut set, 1400), Some(Side::Baseline));

    let mut reopened = book.clone();
    let _ = reopened.baseline_installed(2, Origin::Opened, Some(1), &design, 1400);
    let _ = reopened.feed(&Arc::new(design.clone()), &solved, 1, 1400);
    let job = reopened.next_job(1700).expect("the opened Baseline");
    assert_eq!(job.side, Side::Baseline);
    reopened.file_parts(
        job,
        Some(ScoredPart {
            key: "key".to_owned(),
            metrics: Some(rated()),
            tilt_profiles: None,
        }),
    );
    assert_eq!(due_side(&mut reopened, 1700), Some(Side::Design));
}

/// Fails when a stopped job is remembered as failed, or a late failure says something.
#[test]
fn a_stopped_job_is_asked_again_and_a_late_failure_says_nothing() {
    let mut book = opened();
    let job = book.next_job(1300).expect("a job is due");
    book.file_parts(job, None);
    assert_eq!(book.next_job(1300), Some(job), "a stop is no failure");

    book.fail_job(
        ScoreJob {
            generation: 9,
            ..job
        },
        1300,
    );
    assert_eq!(book.next_job(1300), None, "the job in flight stays");
    assert!(book.view(1300, true, Origin::Set.label(), 90).status.busy);

    book.set_library_optics("other".to_owned());
    book.fail_job(job, 1300);
    assert_eq!(due_side(&mut book, 1300), Some(Side::Baseline));

    let mut idle = opened();
    let before = said(&mut idle, 1300);
    idle.fail_job(job, 1300);
    assert_eq!(said(&mut idle, 1300), before);
    assert_eq!(idle.next_job(1300).map(|job| job.side), Some(Side::Baseline));
}

/// Fails when a tilt measurement that died leaves the request waiting or says nothing, or
/// cannot be asked again.
#[test]
fn a_failed_tilt_measurement_ends_and_can_be_asked_again() {
    let mut book = opened();
    score(&mut book, Some(rated()), Some(rated()));
    assert!(!book.toggle_tilt(false));
    assert!(fail_due(&mut book, 2000).tilt);
    let view = book.view(2000, true, Origin::Set.label(), 90);
    assert!(!view.status.measuring_tilt);
    assert_eq!(view.cells.len(), 7);
    assert_eq!(said(&mut book, 2000), (TILT_NOT_MEASURED.to_owned(), false));
    assert_eq!(said(&mut book, 7999), (TILT_NOT_MEASURED.to_owned(), false));
    assert_eq!(said(&mut book, 8000).0, "");
    assert!(!book.toggle_tilt(false));
    assert!(book.next_job(8000).is_some_and(|job| job.tilt));

    let mut plain = opened();
    assert_eq!(fail_due(&mut plain, 1300).side, Side::Baseline);
    assert!(!plain.toggle_tilt(false));
    let job = plain.next_job(1300).expect("the tilt is another question");
    assert_eq!((job.side, job.tilt), (Side::Baseline, true));
    plain.fail_job(job, 1300);
    assert_eq!(
        due_side(&mut plain, 1300),
        Some(Side::Design),
        "the plain failure of the Baseline is still remembered"
    );
}

/// Fails when a failed side is still called "being scored", or the sentences are in the wrong
/// order.
#[test]
fn the_card_names_the_side_that_failed() {
    let mut book = opened();
    fail_due(&mut book, 1300);
    run(&mut book, Side::Design, Some(rated()));
    let view = book.view(1300, true, Origin::Set.label(), 90);
    assert_alone(&view, "the Baseline failed");
    assert_eq!(said(&mut book, 1300), (BASELINE_NOT_SCORED.to_owned(), true));

    let (mut design, solved) = brilliant();
    let mut book = opened();
    score(&mut book, Some(rated()), Some(rated()));
    book.tick(1400, 2, false);
    let _ = book.feed(&Arc::new(design.clone()), &solved, 2, 1400);
    book.tick(1700, 2, false);
    assert_eq!(fail_due(&mut book, 1700).side, Side::Design);
    let view = book.view(1700, true, Origin::Set.label(), 90);
    assert_eq!(view.cells.len(), 7);
    assert!(view.status.stale);
    assert_eq!(said(&mut book, 1700), (DESIGN_NOT_SCORED.to_owned(), false));

    design.material.name = Some("My Quartz".to_owned());
    let _ = book.set_material(design_stone_material(&design, &[]));
    let view = book.view(1700, true, Origin::Set.label(), 90);
    assert_eq!(view.cells, Vec::new());
    assert!(view.note.starts_with("Material My Quartz is not"), "{}", view.note);
}

/// Fails when a design that is its own Baseline talks about the Baseline for want of a stone
/// (the Simple interface would say nothing), or a Baseline without a stone is not marked.
#[test]
fn a_missing_stone_names_the_design_first() {
    let mut book = opened();
    score(&mut book, None, None);
    assert_eq!(
        said(&mut book, 1300),
        (
            "This design gives no stone, so there are no figures.".to_owned(),
            false
        )
    );

    let mut book = opened();
    score(&mut book, None, Some(metrics(20.0, 0)));
    assert_eq!(
        said(&mut book, 1300),
        (
            "The Baseline gives no stone, so there is nothing to compare with.".to_owned(),
            true
        )
    );
}
