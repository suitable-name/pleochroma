//! The strip keys its figures by the material the worker traces: an
//! index edited under one name, an answer that arrives late, a material that stops resolving.
//!
//! The expected figures are measured apart from the strip (`optics_tests::measured`), through
//! the scoring alone, for the material the test names; the strip's keys play no part in them.

use super::{
    optics_tests::{NAME, Strip, brilliant, gem},
    *,
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_editor::baseline_view::book::DEBOUNCE_MS;

/// A design that names the custom material.
fn named() -> Design {
    let mut design = brilliant(1.54);
    design.material.name = Some(NAME.to_owned());
    design
}

/// Changes what the window traces with, and nothing else: the name and the library row stay.
fn trace_with(strip: &Strip, custom: Vec<GemMaterial>) {
    RenderContext::lock(&strip.render).custom_materials = Arc::new(custom);
}

/// Asks for the job that is due and leaves it in flight.
fn start_due(strip: &mut Strip) {
    let at = Instant::now() + Duration::from_millis(DEBOUNCE_MS);
    strip.hub.advance(at, strip.generation, false);
    strip.hub.start_next(at);
}

/// The index of a custom material edited under its name scores both sides again, and the same
/// material scores nothing. It fails when the strip tells materials apart by the selection and
/// the library row: neither changes here, so the old figures stay.
#[test]
fn editing_a_custom_materials_index_rescores_the_strip() {
    let mut strip = Strip::new();
    let design = named();
    strip.feed(&design);
    assert!(strip.settle());
    strip.assert_reads(&design, &[gem(1.54)], "before the edit");
    let before = strip.design_figures();

    trace_with(&strip, vec![gem(1.76)]);
    assert!(strip.settle(), "the edit starts a job");
    strip.assert_reads(&design, &[gem(1.76)], "after the edit");
    assert_ne!(strip.design_figures(), before, "control: the index counts");

    trace_with(&strip, vec![gem(1.76)]);
    assert!(!strip.settle(), "an equal material is the same material");
}

/// With Auto-solve off every index edit feeds the same masts again: each one is scored, and the
/// strip is current afterwards, long past the time after which it would call itself out of
/// date. It fails when an edit of the index alone is not scored or the figures stay dimmed.
#[test]
fn two_index_edits_without_a_solve_both_rescore() {
    let mut strip = Strip::new();
    let mut design = brilliant(1.54);
    let masts = design.solve().expect("every tier is pinned");
    strip.feed(&design);
    assert!(strip.settle());
    // Sapphire, then diamond: both indices name a material.
    for index in [1.76, 2.417] {
        design.meta.refractive_index = index;
        strip.generation += 1;
        strip
            .hub
            .feed(&Arc::new(design.clone()), &masts, strip.generation, Instant::now());
        assert!(strip.settle(), "index {index} is scored");
        let later = Instant::now() + Duration::from_secs(5);
        strip.hub.advance(later, strip.generation, false);
        assert!(!strip.hub.view(later, true).status.stale, "index {index}");
        strip.assert_reads(&design, &[], "after the edit");
    }
}

/// A is submitted, the index changes under the same name, B completes first and then A: both
/// the figures and the card stay B's. It fails when B is not asked for while A runs, or when
/// the late answer of A is filed.
#[test]
fn same_name_changes_reject_late_results() {
    let mut strip = Strip::new();
    let design = named();
    strip.feed(&design);
    assert!(strip.settle());

    trace_with(&strip, vec![gem(1.76)]);
    start_due(&mut strip);
    let mut late = strip.hub.run.take().expect("A is in flight");
    trace_with(&strip, vec![gem(1.90)]);
    start_due(&mut strip);
    assert!(strip.hub.run.is_some(), "B is submitted");
    assert!(strip.settle());
    strip.assert_reads(&design, &[gem(1.90)], "B");
    let cells = strip.hub.view(Instant::now(), true).cells;

    late.handle.wait();
    strip.hub.run = Some(late);
    strip.hub.poll_run(Instant::now());
    strip.assert_reads(&design, &[gem(1.90)], "after A arrived");
    assert_eq!(strip.hub.view(Instant::now(), true).cells, cells);
}

/// A material that no longer resolves leaves no old reading, the strip says why, and its return
/// is scored again. It fails when the figures of the material before are still handed out or
/// the request is lost.
#[test]
fn a_failed_resolution_clears_the_strip_and_recovery_scores_again() {
    let mut strip = Strip::new();
    let design = named();
    strip.feed(&design);
    assert!(strip.settle());
    assert!(strip.hub.book.baseline_figures().is_some(), "control");

    trace_with(&strip, Vec::new());
    assert!(!strip.settle(), "nothing can be scored");
    assert!(strip.hub.book.baseline_figures().is_none());
    assert!(strip.hub.book.design_figures(strip.generation).is_none());
    let view = strip.hub.view(Instant::now(), true);
    assert_eq!(view.cells.len(), 0);
    assert!(
        view.note.starts_with("Material My Quartz is not"),
        "{}",
        view.note
    );

    trace_with(&strip, vec![gem(1.76)]);
    assert!(strip.settle(), "the request is not lost");
    strip.assert_reads(&design, &[gem(1.76)], "recovered");
}
