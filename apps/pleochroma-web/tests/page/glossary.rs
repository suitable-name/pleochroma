//! The glossary dialog: an answer without terms is a failed load, and a lesson's search step
//! counts only a search the terms answered.

use pleochroma_web::{
    GlossaryModel, GuideModel,
    harness::{Browser, Page},
};
use slint::{ComponentHandle, Model};

use crate::designs::{center_points, open};

/// The address the dialog asks for.
const FILE: &str = "appendix-a-glossary.md";

/// Two entries in the appendix's form.
const TERMS: &str = "**Mast** \u{2014} The depth a facet is cut to.\n\n\
                     **Index** \u{2014} A notch of the gear.\n";

/// `GlossaryModel.status`.
const LOADING: i32 = 0;
const READY: i32 = 1;
const FAILED: i32 = 2;

fn open_glossary(page: &Page) {
    page.click("Help");
    page.click("Glossary");
    assert!(page.ui().global::<GlossaryModel>().get_open());
}

fn close_glossary(page: &Page) {
    page.press("Escape");
    assert!(!page.ui().global::<GlossaryModel>().get_open());
}

fn status(page: &Page) -> i32 {
    page.ui().global::<GlossaryModel>().get_status()
}

fn terms(page: &Page) -> Vec<String> {
    page.ui()
        .global::<GlossaryModel>()
        .get_rows()
        .iter()
        .map(|row| row.term.to_string())
        .collect()
}

fn requests(page: &Page) -> usize {
    page.requested().iter().filter(|url| *url == FILE).count()
}

fn searched() -> Vec<String> {
    vec!["glossary_searched".to_owned()]
}

/// The glossary lesson's search step, open, with every request held.
fn at_search_step(page: &Page) {
    open(page, &center_points(41.0));
    let guide = page.ui().global::<GuideModel>();
    guide.invoke_start_guide("app-glossary".into());
    page.settle();
    guide.invoke_next();
    page.settle();
    assert_eq!(guide.get_step_index(), 1);
    page.hold_fetches();
}

/// Fails when a status-200 answer without a term (an HTML fallback, a blank file) is
/// kept as a loaded glossary, or when a good answer is asked for again.
#[test]
fn an_answer_without_terms_fails_and_is_asked_again() {
    Browser::new().page(|page| {
        let fallback = "<!DOCTYPE html>\n<html><body><p>Not found</p></body></html>\n";
        for (at, unusable) in [fallback, "  \n\n"].into_iter().enumerate() {
            page.serve(FILE, unusable);
            open_glossary(page);
            assert_eq!(status(page), FAILED, "{unusable:?}");
            assert_eq!(terms(page), [] as [String; 0]);
            assert_eq!(page.ui().global::<GlossaryModel>().get_total(), 0);
            assert_eq!(requests(page), at + 1);
            close_glossary(page);
        }
        assert!(
            page.warnings().iter().any(|line| line.contains("no terms")),
            "{:?}",
            page.warnings()
        );

        page.serve(FILE, TERMS);
        open_glossary(page);
        assert_eq!(status(page), READY);
        assert_eq!(terms(page), ["Mast", "Index"]);
        assert_eq!(requests(page), 3);
        page.type_text("mast");
        assert_eq!(terms(page), ["Mast"]);
        close_glossary(page);

        open_glossary(page);
        assert_eq!(terms(page), ["Mast"]);
        assert_eq!(requests(page), 3, "the loaded terms are kept");
        // A search without a match is not a failed load.
        page.click("Clear the Search");
        assert_eq!(terms(page), ["Mast", "Index"]);
        page.type_text("zzz");
        assert_eq!(terms(page), [] as [String; 0]);
        assert_eq!(status(page), READY);
    });
}

/// Fails when typing while the glossary loads, or after it failed, completes the
/// search step, or when the waiting search is lost.
#[test]
fn a_search_counts_when_the_terms_answer_it() {
    Browser::new().page(|page| {
        at_search_step(page);
        open_glossary(page);
        assert_eq!(status(page), LOADING);
        page.type_text("mast");
        assert_eq!(page.lesson_events(), [] as [String; 0]);

        assert!(page.release_fetch(Err("HTTP 500")));
        assert_eq!(status(page), FAILED);
        page.type_text("s");
        page.press("Backspace");
        assert_eq!(page.lesson_events(), [] as [String; 0]);
        close_glossary(page);

        open_glossary(page);
        assert_eq!(status(page), LOADING);
        assert_eq!(page.lesson_events(), [] as [String; 0]);
        assert!(page.release_fetch(Ok(TERMS)));
        assert_eq!(terms(page), ["Mast"]);
        assert_eq!(page.lesson_events(), searched());
        assert!(page.ui().global::<GuideModel>().get_step_done());
        page.wait_ms(3000);
        assert_eq!(page.ui().global::<GuideModel>().get_step_index(), 2);
    });
}

/// Fails when a blank or a cleared query completes the step once the terms arrive.
#[test]
fn a_blank_or_cleared_query_does_not_count() {
    Browser::new().page(|page| {
        at_search_step(page);
        open_glossary(page);
        page.type_text("  ");
        assert!(page.release_fetch(Ok(TERMS)));
        assert_eq!(page.lesson_events(), [] as [String; 0]);
    });
    Browser::new().page(|page| {
        at_search_step(page);
        open_glossary(page);
        page.type_text("m");
        page.click("Clear the Search");
        assert!(page.release_fetch(Ok(TERMS)));
        assert_eq!(page.lesson_events(), [] as [String; 0]);
        // A search with no match is a search.
        page.type_text("zzz");
        assert_eq!(page.lesson_events(), searched());
    });
}

/// Fails when a load that ends behind a closed dialog counts its old query before
/// the dialog shows it again.
#[test]
fn a_search_closed_before_the_load_counts_when_shown_again() {
    Browser::new().page(|page| {
        at_search_step(page);
        open_glossary(page);
        page.type_text("mast");
        close_glossary(page);
        assert!(page.release_fetch(Ok(TERMS)));
        assert_eq!(page.lesson_events(), [] as [String; 0]);

        open_glossary(page);
        assert_eq!(terms(page), ["Mast"]);
        assert_eq!(page.lesson_events(), searched());
    });
}
