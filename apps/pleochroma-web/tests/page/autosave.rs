//! The `IndexedDB` autosave: what a reload brings back.

use pleochroma_web::harness::{
    Browser, Page,
    database::{Fault, Hold, Key, Value},
};

use crate::designs::{center_points, design_text, open};

/// Past the autosave's quiet time (2 s).
const AUTOSAVED_MS: u64 = 2_500;

/// The design file of the autosave record, if there is one.
pub fn autosaved(page: &Page) -> Option<String> {
    let record = page
        .storage()
        .records("designs")
        .into_iter()
        .find(|(key, _)| *key == Key::Text("current".to_owned()))?
        .1;
    let Value::Record(fields) = record else {
        panic!("the autosave is not a record: {record:?}");
    };
    let bytes = fields.into_iter().find(|(name, _)| name == "bytes");
    let Some((_, Value::Bytes(bytes))) = bytes else {
        panic!("the autosave has no bytes");
    };
    Some(String::from_utf8(bytes).expect("a design file is text"))
}

#[test]
fn a_late_commit_of_a_replaced_design_does_not_win() {
    let mut browser = Browser::new();
    let newer = browser.page(|page| {
        page.storage().hold(Hold::Commits("designs".to_owned()));
        open(page, &center_points(41.0));
        page.wait_ms(AUTOSAVED_MS);
        open(page, &center_points(43.0));
        page.wait_ms(AUTOSAVED_MS);
        assert_eq!(autosaved(page), None, "both writes are held");

        page.storage().release_all();
        design_text(page)
    });
    // A new tab: only the database has the design.
    browser.close_tab();
    browser.page(|page| {
        page.wait_ms(300);
        assert_eq!(design_text(page), newer);
    });
}

#[test]
fn a_failed_commit_keeps_the_old_record_and_says_so() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        page.wait_ms(AUTOSAVED_MS);
        let old = autosaved(page).expect("the first design is saved");

        page.storage().fail_next(
            Fault::Commit("designs".to_owned()),
            "QuotaExceededError: the storage is full",
        );
        open(page, &center_points(43.0));
        page.wait_ms(AUTOSAVED_MS);

        assert_eq!(autosaved(page), Some(old));
        let warnings = page.warnings();
        assert!(
            warnings.iter().any(|line| {
                line.contains("could not autosave the design to IndexedDB")
                    && line.contains("QuotaExceededError")
            }),
            "{warnings:?}"
        );
    });
}
