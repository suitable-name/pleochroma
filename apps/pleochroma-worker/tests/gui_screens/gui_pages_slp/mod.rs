//! Window checks of the Slint pages: the Rename and Remove access of an
//! allowed render computer, the Log search that survives a page switch, the
//! stepper grid and the text field commits of Settings, the pinned messages
//! the Remove access question of Settings, the dialogs that close with the
//! coordinator, the backup passwords, the loading notes and the empty Log text,
//! the rows a table builds, the shared words and the masked pairing
//! link of Help another coordinator.
//!
//! They wire the real page to a `FakeBackend` (or drive the page's own state) and assert
//! properties, texts and the calls the backend received, never pixels. They run in the
//! `gui_screens` harness (`cargo test -p pleochroma-worker --test gui_screens -- slp_`).
//!
//! The checks live in sibling files by topic; `support` holds what they share.

mod fields;
mod layout;
mod link;
mod lists;
mod modals;
mod narrow;
mod off_thread;
mod real;
mod render;
mod stepper;
mod strips;
mod support;
mod tables;
mod wait_deadline;

use crate::gui_parts::Check;

/// Every check, in the order it runs.
pub const CHECKS: &[Check] = &[
    (
        "slp_harness_the_event_loop_runs_what_a_helper_thread_queues",
        off_thread::the_event_loop_runs_what_a_helper_thread_queues,
    ),
    (
        "slp_harness_until_waits_in_real_time_for_a_slow_answer",
        wait_deadline::a_late_answer_before_the_deadline_is_seen,
    ),
    (
        "slp_harness_an_unanswered_wait_ends_at_the_deadline",
        wait_deadline::an_unanswered_wait_ends_at_the_deadline,
    ),
    (
        "slp_harness_a_queued_answer_needs_no_time",
        wait_deadline::a_queued_answer_needs_no_time,
    ),
    (
        "slp_harness_a_queued_answer_survives_last_window_closes",
        wait_deadline::a_queued_answer_survives_last_window_closes,
    ),
    (
        "slp_wk129_an_allowed_render_computer_can_be_renamed_and_removed",
        render::allowed_computer_rename_and_remove,
    ),
    (
        "slp_monitor_session_cannot_change_render_computers",
        render::monitor_cannot_change_render_computers,
    ),
    (
        "slp_wk129_the_dialogs_close_when_their_computer_leaves_the_list",
        render::dialogs_close_with_their_computer,
    ),
    (
        "slp_wk130_the_log_search_text_survives_a_page_switch",
        render::log_search_survives,
    ),
    (
        "slp_wk413_the_stepper_returns_to_its_grid_from_a_bound",
        stepper::stepper_grid,
    ),
    (
        "slp_wk413_a_typed_number_is_taken_and_clamped",
        stepper::stepper_typed_number,
    ),
    (
        "slp_stepper_switched_off_sends_nothing",
        stepper::disabled_stepper_sends_nothing,
    ),
    (
        "slp_stepper_switched_off_lets_a_held_button_go",
        stepper::switching_off_releases_a_held_button,
    ),
    (
        "slp_stepper_takes_a_typed_number_on_the_help_page",
        stepper::typing_on_the_help_page,
    ),
    (
        "slp_wk413_a_held_button_repeats_until_it_is_let_go",
        stepper::stepper_hold_repeats,
    ),
    (
        "slp_wk413_a_held_button_stops_at_the_bounds",
        stepper::stepper_hold_stops_at_the_bounds,
    ),
    (
        "slp_wk412_unchanged_text_commits_nothing",
        fields::unchanged_text_commits_nothing,
    ),
    (
        "slp_wk412_typed_text_is_committed_before_the_section_changes",
        fields::pending_text_is_committed,
    ),
    (
        "slp_wk412_a_refused_text_goes_back_to_the_stored_value",
        fields::refused_text_goes_back,
    ),
    (
        "slp_wk417_a_refused_backup_check_keeps_the_passwords",
        fields::backup_passwords_are_kept,
    ),
    (
        "slp_wk415_remove_access_asks_first_in_settings",
        fields::settings_remove_access_asks_first,
    ),
    (
        "slp_wk414_a_failed_action_shows_above_the_scrolling_content",
        tables::error_strip_is_pinned,
    ),
    (
        "slp_wk414_a_failed_copy_is_told_inside_the_code_dialog",
        tables::copy_failure_in_the_dialog,
    ),
    (
        "slp_wk423_a_long_table_builds_only_the_rows_in_view",
        tables::long_table_builds_few_rows,
    ),
    (
        "slp_wk418_a_page_says_it_is_loading_until_it_is_filled",
        tables::loading_notes,
    ),
    (
        "slp_wk418_an_empty_log_blames_the_filter_only_when_there_are_lines",
        tables::log_empty_text,
    ),
    (
        "slp_wk425_one_set_of_words_for_the_same_choice",
        tables::shared_words,
    ),
    (
        "slp_wk422_the_section_tabs_fit_the_minimum_window",
        layout::tabs_fit_the_minimum_window,
    ),
    (
        "slp_wk422_the_address_column_does_not_clip",
        layout::address_column_does_not_clip,
    ),
    (
        "slp_wk416_a_page_dialog_closes_when_the_coordinator_changes",
        layout::devices_dialog_closes,
    ),
    (
        "slp_lslp1_the_pasted_pairing_link_is_masked_until_it_is_shown",
        layout::pairing_link_is_masked,
    ),
    (
        "slp_wk369_the_wizard_write_runs_off_the_ui_thread",
        off_thread::wizard_write_runs_off_the_ui_thread,
    ),
    (
        "slp_wk416_the_render_add_dialog_closes_when_the_coordinator_changes",
        render::add_dialog_closes_when_the_coordinator_changes,
    ),
    (
        "slp_wk378_the_finished_wizard_runs_the_written_hook",
        off_thread::wizard_finish_runs_the_written_hook,
    ),
    (
        "slp_wk369_the_add_coordinator_paste_runs_off_the_ui_thread",
        off_thread::add_coordinator_paste_runs_off_the_ui_thread,
    ),
    (
        "slp_wk369_a_current_paste_reply_is_taken_in",
        off_thread::a_current_reply_is_taken_in,
    ),
    (
        "slp_wk369_a_paste_reply_to_an_outdated_dialog_is_dropped",
        off_thread::a_reply_to_an_outdated_dialog_is_dropped,
    ),
    (
        "slp_wk369_a_paste_reply_outdated_by_a_tab_or_a_connection_is_dropped",
        off_thread::a_reply_outdated_by_a_tab_or_a_connection_is_dropped,
    ),
    (
        "slp_wk369_the_newer_of_two_pastes_wins",
        off_thread::the_newer_of_two_pastes_wins,
    ),
    (
        "slp_wk369_the_library_write_runs_off_the_ui_thread",
        off_thread::library_write_runs_off_the_ui_thread,
    ),
    (
        "slp_wk369_the_log_disk_read_runs_off_the_ui_thread",
        off_thread::log_disk_read_runs_off_the_ui_thread,
    ),
    (
        "slp_wk422_the_overview_hero_wraps_at_the_minimum_window",
        narrow::overview_hero_wraps,
    ),
    (
        "slp_wk422_the_library_path_wraps_at_the_minimum_window",
        narrow::library_path_wraps,
    ),
    (
        "slp_wk422_the_certificate_folder_wraps_at_the_minimum_window",
        narrow::certificate_folder_wraps,
    ),
    (
        "slp_wk422_a_log_line_opens_in_full_at_the_minimum_window",
        narrow::log_line_opens_in_full,
    ),
    (
        "slp_wk412_the_real_page_puts_a_refused_port_back_to_the_stored_value",
        real::refused_text_is_restored_by_the_page,
    ),
    (
        "slp_wk413_the_stepper_is_as_wide_as_its_longest_text",
        real::stepper_fits_its_longest_text,
    ),
    (
        "slp_wk421_port_chips_and_tool_rows_are_the_shared_parts",
        real::chips_and_rows_are_shared_parts,
    ),
    (
        "slp_wk422_the_data_folder_buttons_stay_inside_the_minimum_window",
        real::data_folder_buttons_stay_inside,
    ),
    (
        "slp_wk422_a_section_tab_is_as_wide_as_its_text",
        real::tabs_are_as_wide_as_their_text,
    ),
    (
        "slp_wk422_the_connection_column_is_drawn_at_the_minimum_window",
        real::connection_column_is_always_drawn,
    ),
    (
        "slp_wk414_the_failure_text_of_four_more_pages_is_pinned",
        strips::error_strips_of_the_other_pages_are_pinned,
    ),
    (
        "slp_wk414_the_failure_text_stays_in_place_while_the_pages_scroll",
        strips::error_strips_stay_while_the_pages_scroll,
    ),
    (
        "slp_wk418_five_more_pages_say_they_are_loading",
        strips::the_other_pages_say_they_are_loading,
    ),
    (
        "slp_wk416_every_settings_dialog_closes_when_the_coordinator_changes",
        modals::settings_dialogs_close_with_the_coordinator,
    ),
    (
        "slp_wk416_the_jobs_and_render_dialogs_close_when_the_coordinator_changes",
        modals::jobs_and_render_modals_close_with_the_coordinator,
    ),
    (
        "slp_wk416_a_page_dialog_keeps_the_keyboard_focus_inside",
        modals::page_dialogs_trap_the_focus,
    ),
    (
        "slp_wk423_long_device_and_render_tables_build_few_rows",
        lists::long_device_and_render_tables_build_few_rows,
    ),
    (
        "slp_wk425_the_render_mode_has_the_same_words_on_every_page",
        lists::the_render_mode_has_the_same_words_on_every_page,
    ),
    (
        "slp_wk425_the_cache_setting_has_one_name",
        lists::the_cache_setting_has_one_name,
    ),
    (
        "slp_wk425_a_running_row_does_not_claim_a_phone",
        lists::a_running_row_does_not_claim_a_phone,
    ),
    (
        "slp_lslp1_the_masked_link_is_not_in_the_accessibility_tree",
        link::the_masked_link_is_not_in_the_accessibility_tree,
    ),
    (
        "slp_lslp1_a_spent_link_is_forgotten_by_the_page",
        link::a_spent_link_is_forgotten,
    ),
];
