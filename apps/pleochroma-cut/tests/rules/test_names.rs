//! A test that is renamed keeps running: its name is listed here, so it cannot be dropped with
//! the rename or lose its `#[test]`.

use pleochroma_cut_test_support::app_source::sources;
use pleochroma_rules::{SourceText, flat};

/// The names of tests of `src/` that stay.
const RENAMED: &[&str] = &[
    "an_export_cache_cut_short_by_its_memory_limit_shows_the_uncached_picture",
    "a_capped_export_loads_a_primed_cache_only_up_to_the_cap",
    "each_cached_live_render_reports_its_first_decline_once",
    "each_cached_batch_render_reports_its_first_decline_once",
    "the_export_cache_stops_building_at_the_memory_the_placement_found",
    "the_end_of_pass_report_says_so_when_the_limit_stopped_the_build",
    "the_limit_sentence_follows_the_built_tiles",
    "the_cut_notice_names_edge_rounding",
    "a_ground_word_reaches_the_ray_traced_frame_the_live_loop_builds",
    "a_ground_word_reaches_the_path_traced_frame_of_the_live_loop",
    "the_view_switch_shows_and_clears_the_ray_traced_notice",
    "the_shown_list_rebuilds_on_a_unit_change_and_is_reused_otherwise",
    "a_row_past_the_shown_list_keeps_the_color",
    "explicit_material_takes_the_untouched_look_of_the_left_material_away",
    "combo_picks_carry_each_materials_own_look_in_one_step",
    "the_same_pick_keeps_changed_settings_and_a_reseed_changes_the_seed_only",
    "a_confirmed_guess_switches_the_look_on",
    "a_refused_commit_leaves_nothing_saved",
    "update_reads_the_stored_variant_or_says_it_is_gone",
    "a_solve_is_bound_to_the_rows_it_was_made_for",
    "an_edit_drops_the_finished_solve_of_the_active_row",
    "rows_belong_to_the_material_they_were_opened_for",
    "a_mixed_clear_and_colored_stone_keeps_its_per_ray_rows",
    "the_captured_ticket_follows_the_width_and_the_design_epoch",
    "rows_without_a_ticket_are_never_refused",
    "a_choice_follows_the_listed_material_and_refuses_a_removed_one",
    "the_combo_keeps_the_chosen_material_by_name_when_the_catalogue_changes",
    "reading_the_catalogue_copies_no_material",
    "the_color_readout_takes_the_incoming_design_width",
    "every_shared_template_entry_is_a_template_start",
    "the_sections_structure_follows_the_cards_rules",
    "ordered_templates_save_and_reopen_identically",
    "refusals_write_nothing",
    "an_unusable_specific_gravity_is_refused_in_the_shared_words",
    "hidden_physics_survives_an_edit",
    "untouched_curves_keep_their_stored_bytes",
    "per_axis_curves_keep_their_rays",
    "the_save_reports_a_changed_curve",
    "the_seed_follows_the_optical_character",
    "published_glass_coefficients_give_the_reference_index_and_spread",
    "a_malformed_field_and_a_blank_model_show_no_stale_values",
    "the_clear_button_clears_through_the_library_and_spares_what_is_not_a_finished_cache",
    "the_snapshot_round_trip_renders_identically",
    "a_resumed_video_skips_the_frames_already_on_disk",
    "the_frame_folder_guards_protect_other_exports",
    "a_missing_or_changed_hdr_map_fails_the_job",
];

/// The names of rule tests of `tests/` that stay.
const RENAMED_RULES: [&str; 2] = [
    "the_card_tooltips_have_their_exact_wording",
    "the_definitions_outside_the_cards_have_their_exact_wording",
];

/// The names for which no source holds a test of that name.
fn lost_tests<'a>(sources: &[SourceText], names: &[&'a str]) -> Vec<&'a str> {
    let code: Vec<String> = sources.iter().map(|source| flat(&source.code())).collect();
    names
        .iter()
        .copied()
        .filter(|name| {
            let test = format!("#[test] fn {name}(");
            !code.iter().any(|text| text.contains(&test))
        })
        .collect()
}

#[test]
fn the_renamed_tests_still_run() {
    let samples: [(&str, &[&str]); 5] = [
        ("#[test]\nfn kept() {}", &[]),
        ("#[test]\n/// Doc.\nfn kept() {}", &[]),
        ("fn kept() {}", &["kept"]),
        ("// #[test] fn kept() {}", &["kept"]),
        ("#[test]\nfn kept_too() {}", &["kept"]),
    ];
    for (text, expected) in samples {
        let sample = SourceText::new("a.rs", text).expect("a Rust sample");
        assert_eq!(lost_tests(&[sample], &["kept"]), expected, "{text}");
    }
    assert_eq!(lost_tests(&[], &["kept"]), ["kept"]);

    let message = "these tests are gone; delete the name when that was the purpose:";
    let lost = lost_tests(&sources("src", "rs"), RENAMED);
    assert_eq!(lost, [] as [&str; 0], "{message} {lost:?}");
    let lost = lost_tests(&sources("tests", "rs"), &RENAMED_RULES);
    assert_eq!(lost, [] as [&str; 0], "{message} {lost:?}");
}
