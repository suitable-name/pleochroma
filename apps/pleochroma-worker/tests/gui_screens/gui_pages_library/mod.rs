//! Window checks: the library pick that is checked
//! before it is saved, the summary of the wizard's last step, and the relative times of the
//! Devices, Jobs and Overview pages on the coordinator's own clock.
//!
//! They wire the real page to a `FakeBackend` and assert texts and the calls the backend or the
//! saver received, never pixels. They run in the `gui_screens` harness
//! (`cargo test -p pleochroma-worker --test gui_screens -- library_`).

mod clock;
mod library_pick;
mod wizard_summary;

use crate::gui_parts::Check;

/// Every check, in the order it runs.
pub const CHECKS: [Check; 6] = [
    (
        "library_a_picked_file_that_is_no_library_is_not_saved",
        library_pick::a_file_that_is_no_library_is_not_saved,
    ),
    (
        "library_a_picked_library_is_saved_after_the_check",
        library_pick::a_library_is_saved_after_the_check,
    ),
    (
        "library_the_wizard_summary_lists_what_is_taken_over",
        wizard_summary::taken_over_row_follows_the_library_choice,
    ),
    (
        "library_the_devices_page_counts_from_the_coordinators_clock",
        clock::devices_use_the_coordinators_clock,
    ),
    (
        "library_the_jobs_page_counts_from_the_coordinators_clock",
        clock::jobs_use_the_coordinators_clock,
    ),
    (
        "library_the_overview_counts_from_the_coordinators_clock",
        clock::overview_uses_the_coordinators_clock,
    ),
];
