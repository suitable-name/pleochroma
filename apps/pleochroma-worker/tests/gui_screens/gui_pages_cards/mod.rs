//! Window checks: the log folder the Settings page
//! shows after its refresh, and the cards and rows of the minimum window.
//!
//! They wire the real page to a `FakeBackend` or fill the page's state and assert texts and
//! geometry, never pixels. They run in the `gui_screens` harness
//! (`cargo test -p pleochroma-worker --test gui_screens -- cards_`).

mod cards;
mod settings_log;

use crate::gui_parts::Check;

/// Every check, in the order it runs.
pub const CHECKS: [Check; 4] = [
    (
        "cards_the_settings_refresh_shows_the_folder_the_log_writer_writes_to",
        settings_log::the_refresh_shows_the_folder_the_writer_writes_to,
    ),
    (
        "cards_the_library_cards_hold_their_content_at_the_smallest_window",
        cards::library_cards_hold_their_content,
    ),
    (
        "cards_the_this_computer_card_holds_its_content_at_the_smallest_window",
        cards::this_computer_card_holds_its_content,
    ),
    (
        "cards_the_device_row_shows_its_since_column_at_the_smallest_window",
        cards::device_row_shows_its_since_column_at_the_smallest_window,
    ),
];
