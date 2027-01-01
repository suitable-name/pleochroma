//! When time alone changes something, and when the book writes a design as text.

use super::{
    super::{
        book::{BaselineBook, FeedOutcome, ScoredPart, Side, TEXTS_WRITTEN},
        present::{Origin, SOLVE_FIRST_FOR_TILT},
    },
    brilliant, metrics,
};
use std::sync::Arc;

#[test]
fn a_set_baseline_on_the_scored_design_shows_its_figures_at_once() {
    let (design, solved) = brilliant();
    let mut book = BaselineBook::new();
    book.tick(1000, 1, false);
    assert_eq!(book.feed(&Arc::new(design.clone()), &solved, 1, 1000), FeedOutcome::default());
    let job = book.next_job(1300).expect("past the debounce a job is due");
    assert_eq!(job.side, Side::Design);
    let figures = metrics(20.0, 0);
    book.file_parts(
        job,
        Some(ScoredPart {
            key: "design-key".to_owned(),
            metrics: Some(figures),
            tilt_profiles: None,
        }),
    );
    assert_eq!(book.baseline_figures(), None);

    let mut other = book.clone();
    let written = TEXTS_WRITTEN.get();
    assert!(!book.baseline_installed(1, Origin::Set, None, &design, 1400));
    assert_eq!(TEXTS_WRITTEN.get(), written + 2, "the held and the fed one");
    assert_eq!(
        book.baseline_figures(),
        Some(("design-key".to_owned(), Some(figures))),
        "Set as Baseline copies the scored design's figures at once"
    );
    let view = book.view(1400, true, Origin::Set.label(), 90);
    assert!(
        !view.cells.is_empty(),
        "the strip shows the figures at once"
    );
    assert!(
        view.cells
            .iter()
            .all(|cell| cell.tone == 0 && !cell.delta.is_empty()),
        "compared, and nothing changed"
    );
    assert_eq!(view.label, "Baseline: set just now");

    let mut unscored = BaselineBook::new();
    unscored.tick(1000, 1, false);
    let _ = unscored.feed(&Arc::new(design.clone()), &solved, 1, 1000);
    let written = TEXTS_WRITTEN.get();
    assert!(!unscored.baseline_installed(1, Origin::Set, None, &design, 1400));
    assert_eq!(TEXTS_WRITTEN.get(), written + 1, "the held one only");
    assert_eq!(unscored.baseline_figures(), None);

    let mut changed = design;
    changed.tiers[0].angle_deg += 1.0;
    let written = TEXTS_WRITTEN.get();
    let _ = other.baseline_installed(2, Origin::Set, None, &changed, 1400);
    assert_eq!(TEXTS_WRITTEN.get(), written + 2);
    assert_eq!(other.baseline_figures(), None);
}

/// Fails when a feed writes the design's text although nothing is compared with it.
#[test]
fn an_ordinary_solve_writes_no_design_text() {
    let (design, solved) = brilliant();
    let mut book = BaselineBook::new();
    assert!(!book.baseline_installed(1, Origin::Opened, Some(1), &design, 1000));
    assert_eq!(TEXTS_WRITTEN.get(), 1);
    assert!(book.feed(&Arc::new(design.clone()), &solved, 1, 1000).fill_baseline_masts);
    assert_eq!(TEXTS_WRITTEN.get(), 1);
    for generation in 2..=5 {
        let outcome = book.feed(&Arc::new(design.clone()), &solved, generation, 1000);
        assert!(!outcome.fill_baseline_masts);
        assert_eq!(TEXTS_WRITTEN.get(), 1, "generation {generation}");
    }

    TEXTS_WRITTEN.set(0);
    let mut book = BaselineBook::new();
    for generation in 1..=3 {
        let _ = book.feed(&Arc::new(design.clone()), &solved, generation, 1000);
    }
    assert_eq!(TEXTS_WRITTEN.get(), 0);
}

/// The comparison itself: equal fills, not equal does not, and a store without a Baseline
/// compares nothing.
#[test]
fn masts_of_the_same_design_at_a_later_generation_fill_the_baseline() {
    let (design, solved) = brilliant();
    let mut changed = design.clone();
    changed.tiers[5].angle_deg += 0.5;
    for (fed, present, fills, texts) in [
        (&design, true, true, 1),
        (&changed, true, false, 1),
        (&design, false, false, 0),
    ] {
        let mut book = BaselineBook::new();
        assert!(!book.baseline_installed(1, Origin::Opened, Some(1), &design, 1000));
        if !present {
            assert!(!book.sync_baseline(1, false, 1100));
        }
        let written = TEXTS_WRITTEN.get();
        assert_eq!(book.feed(&Arc::new(fed.clone()), &solved, 2, 1200).fill_baseline_masts, fills);
        assert_eq!(TEXTS_WRITTEN.get(), written + texts);
        if present {
            let _ = book.feed(&Arc::new(fed.clone()), &solved, 3, 1300);
            assert_eq!(TEXTS_WRITTEN.get(), written + texts);
        }
    }
}

/// Fails when the design is written as text in a second place.
#[test]
fn the_design_text_is_written_in_one_place() {
    let source = include_str!("../book.rs");
    assert_eq!(source.matches(concat!("{design", ":?}")).count(), 1);
    assert_eq!(source.matches(concat!("{", ":?}")).count(), 0);
}

/// Fails when `next_due_ms` misses a moment at which time alone changes something, or names
/// one at which nothing does.
#[test]
fn the_next_due_moment_is_where_the_view_changes() {
    let (design, solved) = brilliant();
    let due = |book: &BaselineBook, asked: u64, wanted: Option<u64>| {
        assert_eq!(book.next_due_ms(asked), wanted, "asked at {asked}");
        if let Some(at) = wanted {
            assert_eq!(book.next_due_ms(at - 1), wanted, "just before {at}");
        }
    };
    let empty = BaselineBook::new();
    due(&empty, 0, None);
    assert_eq!(empty.fed_serial(), 0);

    let mut a = BaselineBook::new();
    assert!(!a.baseline_installed(1, Origin::Opened, Some(1), &design, 1000));
    let _ = a.feed(&Arc::new(design.clone()), &solved, 1, 1000);
    a.tick(1000, 1, false);
    due(&a, 1000, Some(1300));
    due(&a, 1300, Some(61_000));
    due(&a, 61_000, Some(121_000));
    assert_eq!(a.next_job(1299), None);
    assert!(a.clone().next_job(1300).is_some());
    let opened = Origin::Opened.label();
    assert_eq!(
        a.view(60_999, true, opened, 90).label,
        "Baseline: opened just now"
    );
    assert_eq!(
        a.view(61_000, true, opened, 90).label,
        "Baseline: opened 1 min ago"
    );
    assert_eq!(a.fed_serial(), 1);

    let mut b = a.clone();
    b.tick(1000, 2, false);
    assert!(!b.toggle_tilt(false));
    due(&b, 1000, Some(1300));
    due(&b, 1300, Some(2000));
    assert_eq!(b.clone().tick(1999, 2, false), None);
    assert!(b.tick(2000, 2, false).is_some());
    due(&b, 2000, Some(8000));
    due(&b, 8000, Some(61_000));
    assert_eq!(b.view(7999, true, opened, 90).note, SOLVE_FIRST_FOR_TILT);
    assert_ne!(b.view(8000, true, opened, 90).note, SOLVE_FIRST_FOR_TILT);

    let mut c = BaselineBook::new();
    let _ = c.feed(&Arc::new(design.clone()), &solved, 1, 1000);
    due(&c, 1000, Some(1300));
    due(&c, 1300, None);
}
