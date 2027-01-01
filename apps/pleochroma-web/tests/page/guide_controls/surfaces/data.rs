//! The filled surfaces, one module per area of the app, and the helpers they share. Each group
//! fills its own page with the helpers of the page tests of that area.

use pleochroma_web::harness::Page;

use super::{Group, inspector, material, planner, queue, screens, stone};

/// Every filled group, by area.
pub(super) const GROUPS: &[&[Group]] = &[
    planner::GROUPS,
    material::GROUPS,
    inspector::GROUPS,
    stone::GROUPS,
    screens::GROUPS,
    queue::GROUPS,
];

/// Scrolls the control labelled `label` into view and clicks it.
pub(super) fn press(page: &Page, label: &str) {
    page.scroll_into_view(label);
    page.click_control(label);
    page.wait_ms(300);
}

/// Clicks `label` when the page still shows it: a step may have moved away from the surface.
pub(super) fn dismiss(page: &Page, label: &str) {
    if page.has(label) {
        press(page, label);
    }
}

/// Clicks the first control whose label begins with `start`.
pub(super) fn press_starting(page: &Page, start: &str) {
    let label = page
        .labels()
        .into_iter()
        .find(|label| label.starts_with(start))
        .unwrap_or_else(|| panic!("no label begins with {start:?}"));
    press(page, &label);
}

/// Fails a surface that was not filled: no label of the page begins with `start`.
pub(super) fn shows(page: &Page, start: &str) {
    let labels = page.labels();
    assert!(
        labels.iter().any(|label| label.starts_with(start)),
        "the surface was not filled: nothing on it is labelled {start:?}; it holds {labels:?}"
    );
}

/// Lets timers pass and every job of the Workers finish.
pub(super) fn run_jobs(page: &Page) {
    page.wait_ms(100);
    page.workers().finish_solves();
    page.wait_ms(300);
}
