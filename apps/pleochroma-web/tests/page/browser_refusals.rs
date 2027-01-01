//! What the page does when the browser refuses it something: a listener on the window or a new
//! tab.

use pleochroma_web::harness::{Browser, refuse_listener};

/// Fails when a refused drop target or leave guard stops the page from loading, or is not
/// said on the console.
#[test]
fn a_refused_listener_is_logged_and_the_page_still_loads() {
    let mut browser = Browser::new();
    browser.before_next_load(|| {
        refuse_listener("drop", "the drop target was refused");
        refuse_listener("beforeunload", "refused");
    });
    browser.page(|page| {
        let warnings = page.warnings();
        for said in [
            "the drop target was refused",
            "could not install the unsaved-changes guard",
        ] {
            assert!(
                warnings.iter().any(|line| line.contains(said)),
                "{said}: {warnings:?}"
            );
        }
    });
}

/// Fails when a refused new tab for the licenses is not said to the user.
#[test]
fn a_refused_licenses_tab_is_said() {
    Browser::new().page(|page| {
        page.refuse_next_tab("blocked");
        page.click("Help");
        page.click("Licenses");
        let said = page.toasts().pop().expect("a message");
        assert_eq!(said.message, "Cannot open the licenses: blocked");
        assert_eq!(page.opened_tabs().len(), 0);
    });
}
