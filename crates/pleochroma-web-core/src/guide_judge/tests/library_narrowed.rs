//! Tests of the library narrowing goals on the web.
//!
//! The library lesson's "Put everything back" step waits for the narrowed state
//! (`UiFact::LibraryNarrowed(false)`), not for an event, and the browser reports that state
//! from its current library query.

use super::{
    super::{UiFacts, goal_is_met, web_reports},
    design_with_girdle, step_with,
};
use pleochroma_editor::guide::{
    Goal, GuideCatalog, UiFact, WebLibrary, viewing_events::LIBRARY_FILTERED,
};

/// The web reports whether the library is narrowed, and the reset step is met exactly when
/// the reported state is `false`: a narrowed list leaves it open, a filter event does not
/// meet it, and no report never meets it.
#[test]
fn the_reset_step_waits_for_a_library_list_nothing_narrows() {
    assert!(web_reports(&UiFact::LibraryNarrowed(false)));
    assert!(web_reports(&UiFact::LibraryNarrowed(true)));
    let catalogue = GuideCatalog::new();
    let guide = catalogue
        .web_guide("library-filters", WebLibrary::Available)
        .expect("the library filters lesson is offered on the web");
    let reset = guide.steps.last().expect("a last step");
    assert_eq!(reset.title, "Put everything back");
    assert!(
        matches!(&reset.goal, Goal::Ui(UiFact::LibraryNarrowed(false))),
        "the reset step waits for the narrowed state: {:?}",
        reset.goal
    );
    let design = design_with_girdle();
    let narrow = UiFacts {
        library_narrowed: Some(true),
        ..UiFacts::default()
    };
    let filtered = [LIBRARY_FILTERED.to_owned()];
    assert!(
        !goal_is_met(reset, Some(&design), &narrow, &filtered),
        "a narrowed list is not reset by a filter event"
    );
    let clear = UiFacts {
        library_narrowed: Some(false),
        ..UiFacts::default()
    };
    assert!(goal_is_met(reset, Some(&design), &clear, &[]));
    assert!(
        !goal_is_met(reset, Some(&design), &UiFacts::default(), &[]),
        "an unreported narrowing state does not meet the reset step"
    );
}

/// A step waiting for `UiFact::LibraryNarrowed(true)` is met only while the reported state
/// says narrowed; `false` and no report leave it open.
#[test]
fn a_step_waiting_for_a_narrowed_list_reads_the_reported_fact() {
    let step = step_with(Goal::Ui(UiFact::LibraryNarrowed(true)));
    let design = design_with_girdle();
    let mut shown = UiFacts {
        library_narrowed: Some(true),
        ..UiFacts::default()
    };
    assert!(goal_is_met(&step, Some(&design), &shown, &[]));
    shown.library_narrowed = Some(false);
    assert!(!goal_is_met(&step, Some(&design), &shown, &[]));
    shown.library_narrowed = None;
    assert!(!goal_is_met(&step, Some(&design), &shown, &[]));
}
