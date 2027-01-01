//! The book keys its figures by the material the scoring traces, and drops what belongs to an
//! older one. The figures here are written by hand and told apart by
//! their brilliance; no stone is scored.

use super::{
    book::{BaselineBook, ScoreJob, ScoredPart, Side},
    present::{Origin, SCORING_BASELINE},
    tests::{brilliant, metrics},
};
use crate::material_lookup::{MaterialProblem, StoneMaterial, design_stone_material};
use pleochroma::{
    geometry::meet_solver::SolvedTier,
    optics::{dispersion::DispersionModel, materials::GemMaterial},
};
use pleochroma_cut_core::Design;
use std::sync::Arc;

const NAME: &str = "My Quartz";

/// The custom material `NAME` with the constant index `index`.
fn gem(index: f32) -> GemMaterial {
    GemMaterial::new_custom_with_dispersion(
        NAME,
        DispersionModel::Cauchy {
            a: index,
            b: 0.0,
            c: 0.0,
        },
        0.0,
        [0.0; 3],
    )
}

/// What `design` resolves to while the custom material has the index `index`.
fn resolved(design: &Design, index: f32) -> Result<StoneMaterial, MaterialProblem> {
    design_stone_material(design, &[gem(index)])
}

/// What it resolves to once the custom material is gone.
fn unresolved(design: &Design) -> Result<StoneMaterial, MaterialProblem> {
    design_stone_material(design, &[])
}

/// A scored side that reads `brilliance`, filed under the key `key`.
fn part(key: &str, brilliance: f32) -> ScoredPart {
    ScoredPart {
        key: key.to_owned(),
        metrics: Some(metrics(brilliance, 0)),
        tilt_profiles: None,
    }
}

fn named() -> (Design, Vec<SolvedTier>) {
    let (mut design, solved) = brilliant();
    design.material.name = Some(NAME.to_owned());
    (design, solved)
}

/// A book with an opened Baseline and the design fed, at index 1.54.
fn opened() -> (BaselineBook, Design) {
    let (design, solved) = named();
    let mut book = BaselineBook::new();
    book.tick(1000, 1, false);
    assert!(!book.baseline_installed(1, Origin::Opened, Some(1), &design, 1000));
    let _ = book.feed(&Arc::new(design.clone()), &solved, 1, 1000);
    assert!(!book.set_material(resolved(&design, 1.54)), "no job yet");
    (book, design)
}

/// Runs the Baseline and the design job, filing `brilliance` for both.
fn score_both(book: &mut BaselineBook, key: &str, brilliance: f32) {
    for side in [Side::Baseline, Side::Design] {
        let job = book.next_job(1300).expect("a job is due");
        assert_eq!(job.side, side);
        book.file_parts(job, Some(part(key, brilliance)));
    }
}

/// The key and the brilliance each side hands out.
#[derive(Debug, Default, PartialEq)]
struct Shown {
    baseline: Option<(String, f32)>,
    design: Option<(String, f32)>,
}

fn read(book: &BaselineBook) -> Shown {
    let plain = |figures: Option<(String, Option<crate::sweep::RowMetrics>)>| {
        figures.map(|(key, metrics)| (key, metrics.expect("a stone").brilliance_pct))
    };
    Shown {
        baseline: plain(book.baseline_figures()),
        design: plain(book.design_figures(1)),
    }
}

fn both(key: &str, brilliance: f32) -> Shown {
    let side = Some((key.to_owned(), brilliance));
    Shown {
        baseline: side.clone(),
        design: side,
    }
}

/// A is in flight, the index changes under the same name, B completes and then A arrives.
/// It fails when the book tells materials apart by the selection (B is never asked for) or
/// files a job by side and generation alone (A replaces B).
#[test]
fn a_late_result_of_the_material_before_is_not_filed() {
    let (mut book, design) = opened();
    let old = book.next_job(1300).expect("the Baseline first");
    assert!(
        book.set_material(resolved(&design, 1.76)),
        "the job in flight is taken back"
    );
    let new = book.next_job(1300).expect("the new material");
    assert_eq!(new.side, Side::Baseline);
    assert_ne!(new, old);
    // A late answer of A while B is in flight leaves B in flight.
    book.file_parts(old, Some(part("A", 20.0)));
    assert_eq!(read(&book), Shown::default());
    book.file_parts(new, Some(part("B", 30.0)));
    let next = book.next_job(1300).expect("the design follows");
    book.file_parts(next, Some(part("B", 30.0)));
    book.file_parts(old, Some(part("A", 20.0)));
    assert_eq!(read(&book), both("B", 30.0));
    assert_eq!(book.next_job(1300), None, "nothing is left over");
}

/// Figures of another material are not handed out before the new ones are there, and the same
/// material told again keeps them. It fails when a read does not compare the material.
#[test]
fn reading_compares_the_material_and_an_unchanged_one_keeps_the_figures() {
    let (mut book, design) = opened();
    score_both(&mut book, "A", 20.0);
    assert_eq!(read(&book), both("A", 20.0), "control");

    assert!(!book.set_material(resolved(&design, 1.54)));
    assert_eq!(read(&book), both("A", 20.0), "unchanged: the figures stand");
    assert_eq!(book.next_job(1300), None, "and nothing is scored again");

    assert!(
        !book.set_material(resolved(&design, 1.76)),
        "no job in flight"
    );
    assert_eq!(read(&book), Shown::default());
    let job = book.next_job(1300).expect("scored again");
    assert_eq!(job.side, Side::Baseline);
}

/// An answer under optics that changed without a new material (the library's part) is dropped on
/// arrival, a success as well as a failure, and the job is offered again. It fails when landing
/// does not compare the optics.
#[test]
fn an_answer_of_other_library_optics_is_dropped_when_it_lands() {
    let (mut book, _) = opened();
    for answer in [Some(part("A", 20.0)), None] {
        let job = book.next_job(1300).expect("a job is due");
        book.set_library_optics(format!("row {}", answer.is_some()));
        book.file_parts(job, answer);
        assert_eq!(read(&book), Shown::default());
        assert_eq!(book.next_job(1300), Some(job), "offered again");
        book.abandon_job(job);
    }
}

/// A material that does not resolve leaves no figure and no cell, a job is still offered so the
/// front end says why, and the recovery scores both sides again. It fails when the old figures
/// survive or the request is lost.
#[test]
fn a_failed_resolution_clears_the_figures_and_recovery_scores_again() {
    let (mut book, design) = opened();
    score_both(&mut book, "A", 20.0);
    assert_ne!(book.view(1300, true, "set", 90).cells.len(), 0, "control");

    assert!(!book.set_material(unresolved(&design)));
    assert_eq!(
        book.material(),
        Some(&Err(MaterialProblem::NotInCatalog(NAME.to_owned())))
    );
    assert_eq!(read(&book), Shown::default());
    let cleared = book.view(1300, true, "set", 90);
    assert_eq!(cleared.cells.len(), 0);
    assert_ne!(cleared.note, SCORING_BASELINE, "nothing is being scored");
    let refused = book.next_job(1300).expect("the request stays");
    book.abandon_job(refused);

    let _ = book.set_material(resolved(&design, 1.54));
    score_both(&mut book, "C", 40.0);
    assert_eq!(read(&book), both("C", 40.0));
}

/// A tilt measurement that the change of material takes back is asked for again. It fails when
/// the dropped run ends the request.
#[test]
fn a_tilt_request_survives_a_change_of_material() {
    let (mut book, design) = opened();
    score_both(&mut book, "A", 20.0);
    assert!(!book.toggle_tilt(false));
    let old: ScoreJob = book.next_job(1300).expect("the tilt of the Baseline");
    assert!(old.tilt);
    assert!(book.set_material(resolved(&design, 1.76)));
    let new = book.next_job(1300).expect("measured again");
    assert!(new.tilt);
    assert_eq!(new.side, Side::Baseline);
}
