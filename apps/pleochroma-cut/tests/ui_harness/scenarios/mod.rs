//! The scenario registry.
//!
//! A scenario is a named function that drives the app through one user journey and reports
//! what it finds. The runner relaunches with fresh settings and library state for every piece.
//! See `pleochroma_cut::harness_kit` for the scenario contract.
//!
//! To add a scenario file: create `scenarios/<name>.rs` with a `pub fn scenarios() ->
//! Vec<Scenario>`, add `mod <name>;` below and one `all.extend(...)` line in one of the two
//! functions [`all`] calls, at the place in the run order (the coverage pieces stay last).
//! Nothing else (in particular not `main.rs`) needs to change.

use crate::support::{Ctx, SettingsSeed};

mod aset_figures;
mod axis_curve_event;
mod axis_figures;
mod baseline_requests;
mod builtin;
mod color_intent;
mod command_bar;
mod command_model;
mod compare_windows;
mod controls;
mod copy_figures;
mod coverage;
mod crystal_axis_drag;
mod custom_material_apply;
mod cutting_delivery;
mod cutting_dial;
mod cutting_keys;
mod cutting_marks;
mod cutting_picture;
mod degree_fields;
mod design_helpers;
mod design_sheet;
mod details_window;
mod diagram_clicks;
mod dialogs;
mod disabled_raw;
mod drag_cancel;
mod drag_gestures;
mod editor;
mod editor_callbacks;
mod explore;
mod explore_faults;
mod explore_form;
mod explore_levels;
mod explore_window;
mod export_dialog;
mod exports;
mod figures_fold;
mod figures_help;
mod figures_note;
mod files;
mod filter_choices;
mod filter_notice;
mod followups;
mod guide_retries;
mod harness_infra;
mod hdr_design_order;
mod hdr_lighting;
mod help_window;
mod history_jump;
mod host_readings;
mod import_conflict;
mod index_chips;
mod inspector_forms;
mod job_editor;
mod job_view;
mod journeys;
mod keyboard_home;
mod kit_keyboard;
mod ladder_relations;
mod landing_actions;
mod large_lists;
mod library;
mod library_detail;
mod library_list;
mod library_mirror;
mod light_budget;
mod live_figures_caption;
mod long_jobs;
mod main_window;
mod material_editor_drafts;
mod material_editor_fields;
mod material_reference;
mod meet_pick;
mod menus_focus;
mod messages;
mod offset_commits;
mod open_supersede;
mod optical_overlay;
mod own_material;
mod panel_keyboard;
mod panels;
mod parameter_panel_effects;
mod pattern_controls;
mod pattern_gallery;
mod pattern_layers;
mod pattern_picker_drafts;
mod pattern_pointer;
mod pattern_presets;
mod pattern_settings;
mod pattern_two_windows;
mod physics_keys;
mod pick_slider;
mod picture_escape;
mod picture_gestures;
mod picture_overlays;
mod picture_seams;
mod picture_tools;
mod planner_exclusions;
mod planner_forward;
mod planner_hand_off;
mod planner_held_drag;
mod planner_menus;
mod planner_pending;
mod planner_pointer;
mod planner_results;
mod planner_runs;
mod planner_stone_notes;
mod planner_typed;
mod presses;
mod printed_proportions;
mod raw_text_design_changes;
mod raw_text_dialog;
mod readouts;
mod recording_checks;
mod remote_coordinator;
mod remote_tick_settings;
mod render_queue;
mod retarget_races;
mod retarget_refusals;
mod retarget_stale;
mod rough_color_fields;
mod rough_color_fit;
mod rough_color_follow;
mod rough_planner;
mod save_refusals;
mod saved_variants;
mod secondary_windows;
mod settle_typed;
mod shared_browser_rules;
mod shared_controls;
mod shared_drag_rules;
mod shared_rules;
mod shortcuts;
mod solver_adopt;
mod solver_compare;
mod solver_gated;
mod solver_robustness;
mod still_export;
mod stone_orientation;
mod stone_pattern_edits;
mod stone_preview;
mod text_focus;
mod thread_refusals;
mod tier_builder_panel;
mod tier_draft;
mod tier_reveal;
mod tier_table_keys;
mod tier_table_mouse;
mod tilt_dialog_data;
mod tilt_dialog_figures;
mod tooltips;
mod traced_notes;
mod trials_keyboard;
mod trials_tune;
mod tune_identity;
mod tutorials;
mod variant_apply;
mod variants_actions;
mod variants_keyboard;
mod variants_late;
mod vault_held_save;
mod video_options;
mod verdict_range;

/// One named user journey.
pub struct Scenario {
    /// Name shown in the report and usable as a command-line filter.
    pub name: &'static str,
    /// The `settings.toml` the app starts with.
    pub seed: fn() -> SettingsSeed,
    /// The journey itself.
    pub run: fn(&mut Ctx<'_>),
}

/// The boxed journey of a [`Piece`].
pub type RunFn = Box<dyn Fn(&mut Ctx<'_>)>;

/// One unit of scheduling: what the runner registers with the crate.
///
/// A [`Scenario`] converts into one; the split scenarios (one per overlay state, per coverage
/// chunk, per click-everything part) build their own with a closure, a computed name and the
/// optional flags below. A worker takes a whole piece, so the pieces run a minute or two at most.
pub struct Piece {
    /// Name shown in the report and usable as a command-line filter.
    pub name: String,
    /// The `settings.toml` the app starts with.
    pub seed: fn() -> SettingsSeed,
    /// The journey itself.
    pub run: RunFn,
    /// Runs after every ordinary piece and, in a parallel run, sees the coverage every worker
    /// recorded (`Harness::scenario_last`).
    pub last: bool,
    /// Click-everything passes of this piece press only the controls of part `index` of `of`.
    pub part: Option<(usize, usize)>,
    /// Asked before the app is relaunched; `false` skips the piece without starting the app.
    pub needed: Option<Box<dyn Fn() -> bool>>,
}

impl Piece {
    /// A piece with a computed name and a closure.
    pub fn new(
        name: impl Into<String>,
        seed: fn() -> SettingsSeed,
        run: impl Fn(&mut Ctx<'_>) + 'static,
    ) -> Self {
        Self {
            name: name.into(),
            seed,
            run: Box::new(run),
            last: false,
            part: None,
            needed: None,
        }
    }

    /// Skips the piece (no relaunch) when `needed` answers `false`.
    #[must_use]
    pub fn needed_if(mut self, needed: impl Fn() -> bool + 'static) -> Self {
        self.needed = Some(Box::new(needed));
        self
    }

    /// Marks the piece as one that runs after all ordinary ones.
    #[must_use]
    pub const fn last(mut self) -> Self {
        self.last = true;
        self
    }

    /// Limits the click-everything passes of the piece to part `index` of `of`.
    #[must_use]
    pub const fn part(mut self, index: usize, of: usize) -> Self {
        self.part = Some((index, of));
        self
    }
}

impl From<Scenario> for Piece {
    fn from(scenario: Scenario) -> Self {
        Self::new(scenario.name, scenario.seed, scenario.run)
    }
}

/// An existing install: Advanced UI, tour already done.
#[must_use]
pub const fn existing_install() -> SettingsSeed {
    SettingsSeed::ExistingInstall
}

/// A first run: no settings file, so Simple UI and the Welcome dialog.
#[must_use]
pub const fn first_run() -> SettingsSeed {
    SettingsSeed::FirstRun
}

/// Every registered piece, in run order.
#[must_use]
pub fn all() -> Vec<Piece> {
    let mut all: Vec<Piece> = Vec::new();
    add_first_pieces(&mut all);
    add_later_pieces(&mut all);
    all
}

/// The first half of the run order: the built-in checks up to the custom material scenarios.
fn add_first_pieces(all: &mut Vec<Piece>) {
    all.extend(builtin::scenarios().into_iter().map(Piece::from));
    all.extend(
        thread_refusals::first_scenarios()
            .into_iter()
            .map(Piece::from),
    );
    all.extend(main_window::pieces());
    all.extend(library::pieces());
    all.extend(library_detail::scenarios().into_iter().map(Piece::from));
    all.extend(landing_actions::scenarios().into_iter().map(Piece::from));
    all.extend(library_list::scenarios().into_iter().map(Piece::from));
    all.extend(library_mirror::scenarios().into_iter().map(Piece::from));
    all.extend(editor::scenarios().into_iter().map(Piece::from));
    all.extend(editor_callbacks::scenarios().into_iter().map(Piece::from));
    all.extend(tier_draft::scenarios().into_iter().map(Piece::from));
    all.extend(cutting_dial::scenarios().into_iter().map(Piece::from));
    all.extend(design_sheet::scenarios().into_iter().map(Piece::from));
    all.extend(tier_table_keys::scenarios().into_iter().map(Piece::from));
    all.extend(tier_table_mouse::scenarios().into_iter().map(Piece::from));
    all.extend(tier_reveal::scenarios().into_iter().map(Piece::from));
    all.extend(tier_builder_panel::scenarios().into_iter().map(Piece::from));
    all.extend(tilt_dialog_data::scenarios().into_iter().map(Piece::from));
    all.extend(
        tilt_dialog_figures::scenarios()
            .into_iter()
            .map(Piece::from),
    );
    all.extend(large_lists::scenarios().into_iter().map(Piece::from));
    all.extend(trials_tune::scenarios().into_iter().map(Piece::from));
    all.extend(trials_keyboard::scenarios().into_iter().map(Piece::from));
    all.extend(inspector_forms::scenarios().into_iter().map(Piece::from));
    all.extend(stone_preview::scenarios().into_iter().map(Piece::from));
    all.extend(tune_identity::scenarios().into_iter().map(Piece::from));
    all.extend(controls::scenarios().into_iter().map(Piece::from));
    all.extend(journeys::scenarios().into_iter().map(Piece::from));
    all.extend(index_chips::scenarios().into_iter().map(Piece::from));
    all.extend(exports::scenarios().into_iter().map(Piece::from));
    all.extend(still_export::scenarios().into_iter().map(Piece::from));
    all.extend(export_dialog::scenarios().into_iter().map(Piece::from));
    all.extend(followups::scenarios().into_iter().map(Piece::from));
    all.extend(job_editor::scenarios().into_iter().map(Piece::from));
    all.extend(render_queue::scenarios().into_iter().map(Piece::from));
    all.extend(meet_pick::scenarios().into_iter().map(Piece::from));
    all.extend(pick_slider::scenarios().into_iter().map(Piece::from));
    all.extend(ladder_relations::scenarios().into_iter().map(Piece::from));
    all.extend(offset_commits::scenarios().into_iter().map(Piece::from));
    all.extend(raw_text_dialog::scenarios().into_iter().map(Piece::from));
    all.extend(figures_fold::scenarios().into_iter().map(Piece::from));
    all.extend(text_focus::scenarios().into_iter().map(Piece::from));
    all.extend(menus_focus::scenarios().into_iter().map(Piece::from));
    all.extend(command_bar::scenarios().into_iter().map(Piece::from));
    all.extend(panels::scenarios().into_iter().map(Piece::from));
    all.extend(disabled_raw::scenarios().into_iter().map(Piece::from));
    all.extend(
        raw_text_design_changes::scenarios()
            .into_iter()
            .map(Piece::from),
    );
    all.extend(readouts::scenarios().into_iter().map(Piece::from));
    all.extend(aset_figures::scenarios().into_iter().map(Piece::from));
    all.extend(
        live_figures_caption::scenarios()
            .into_iter()
            .map(Piece::from),
    );
    all.extend(copy_figures::scenarios().into_iter().map(Piece::from));
    all.extend(axis_figures::scenarios().into_iter().map(Piece::from));
    all.extend(host_readings::scenarios().into_iter().map(Piece::from));
    all.extend(figures_help::scenarios().into_iter().map(Piece::from));
    all.extend(figures_note::scenarios().into_iter().map(Piece::from));
    all.extend(traced_notes::scenarios().into_iter().map(Piece::from));
    all.extend(picture_escape::scenarios().into_iter().map(Piece::from));
    all.extend(picture_gestures::scenarios().into_iter().map(Piece::from));
    all.extend(picture_overlays::scenarios().into_iter().map(Piece::from));
    all.extend(picture_seams::scenarios().into_iter().map(Piece::from));
    all.extend(picture_tools::scenarios().into_iter().map(Piece::from));
    all.extend(light_budget::scenarios().into_iter().map(Piece::from));
    all.extend(long_jobs::scenarios().into_iter().map(Piece::from));
    all.extend(command_model::scenarios().into_iter().map(Piece::from));
    all.extend(tooltips::scenarios().into_iter().map(Piece::from));
    all.extend(kit_keyboard::scenarios().into_iter().map(Piece::from));
    all.extend(keyboard_home::scenarios().into_iter().map(Piece::from));
    all.extend(color_intent::scenarios().into_iter().map(Piece::from));
    all.extend(
        custom_material_apply::scenarios()
            .into_iter()
            .map(Piece::from),
    );
}

/// The second half of the run order, ending with the coverage pieces.
fn add_later_pieces(all: &mut Vec<Piece>) {
    all.extend(axis_curve_event::scenarios().into_iter().map(Piece::from));
    all.extend(material_editor_drafts::scenarios().into_iter().map(Piece::from));
    all.extend(material_editor_fields::scenarios().into_iter().map(Piece::from));
    all.extend(cutting_keys::scenarios().into_iter().map(Piece::from));
    all.extend(cutting_marks::scenarios().into_iter().map(Piece::from));
    all.extend(cutting_delivery::scenarios().into_iter().map(Piece::from));
    all.extend(cutting_picture::scenarios().into_iter().map(Piece::from));
    all.extend(degree_fields::scenarios().into_iter().map(Piece::from));
    all.extend(planner_forward::scenarios().into_iter().map(Piece::from));
    all.extend(planner_hand_off::scenarios().into_iter().map(Piece::from));
    all.extend(planner_held_drag::scenarios().into_iter().map(Piece::from));
    all.extend(planner_menus::scenarios().into_iter().map(Piece::from));
    all.extend(planner_pending::scenarios().into_iter().map(Piece::from));
    all.extend(planner_pointer::scenarios().into_iter().map(Piece::from));
    all.extend(planner_results::scenarios().into_iter().map(Piece::from));
    all.extend(planner_typed::scenarios().into_iter().map(Piece::from));
    all.extend(planner_stone_notes::scenarios().into_iter().map(Piece::from));
    all.extend(printed_proportions::scenarios().into_iter().map(Piece::from));
    all.extend(planner_exclusions::scenarios().into_iter().map(Piece::from));
    all.extend(retarget_races::scenarios().into_iter().map(Piece::from));
    all.extend(retarget_refusals::scenarios().into_iter().map(Piece::from));
    all.extend(retarget_stale::scenarios().into_iter().map(Piece::from));
    all.extend(guide_retries::scenarios().into_iter().map(Piece::from));
    all.extend(physics_keys::scenarios().into_iter().map(Piece::from));
    all.extend(explore::scenarios().into_iter().map(Piece::from));
    all.extend(explore_window::scenarios().into_iter().map(Piece::from));
    all.extend(explore_faults::scenarios().into_iter().map(Piece::from));
    all.extend(explore_form::scenarios().into_iter().map(Piece::from));
    all.extend(explore_levels::scenarios().into_iter().map(Piece::from));
    all.extend(panel_keyboard::scenarios().into_iter().map(Piece::from));
    all.extend(material_reference::scenarios().into_iter().map(Piece::from));
    all.extend(variant_apply::scenarios().into_iter().map(Piece::from));
    all.extend(files::scenarios().into_iter().map(Piece::from));
    all.extend(filter_notice::scenarios().into_iter().map(Piece::from));
    all.extend(filter_choices::scenarios().into_iter().map(Piece::from));
    all.extend(open_supersede::scenarios().into_iter().map(Piece::from));
    all.extend(optical_overlay::scenarios().into_iter().map(Piece::from));
    all.extend(own_material::scenarios().into_iter().map(Piece::from));
    all.extend(vault_held_save::scenarios().into_iter().map(Piece::from));
    all.extend(verdict_range::scenarios().into_iter().map(Piece::from));
    all.extend(save_refusals::scenarios().into_iter().map(Piece::from));
    all.extend(saved_variants::scenarios().into_iter().map(Piece::from));
    all.extend(thread_refusals::pieces());
    all.extend(solver_robustness::scenarios().into_iter().map(Piece::from));
    all.extend(solver_gated::scenarios().into_iter().map(Piece::from));
    all.extend(solver_compare::scenarios().into_iter().map(Piece::from));
    all.extend(baseline_requests::scenarios().into_iter().map(Piece::from));
    all.extend(solver_adopt::scenarios().into_iter().map(Piece::from));
    all.extend(settle_typed::scenarios().into_iter().map(Piece::from));
    all.extend(job_view::scenarios().into_iter().map(Piece::from));
    add_closing_pieces(all);
}

/// The end of the run order, after [`add_later_pieces`].
fn add_closing_pieces(all: &mut Vec<Piece>) {
    all.extend(dialogs::scenarios().into_iter().map(Piece::from));
    all.extend(shortcuts::scenarios().into_iter().map(Piece::from));
    all.extend(shared_controls::scenarios().into_iter().map(Piece::from));
    all.extend(shared_rules::scenarios().into_iter().map(Piece::from));
    all.extend(
        shared_browser_rules::scenarios()
            .into_iter()
            .map(Piece::from),
    );
    all.extend(shared_drag_rules::scenarios().into_iter().map(Piece::from));
    all.extend(help_window::scenarios().into_iter().map(Piece::from));
    all.extend(harness_infra::scenarios().into_iter().map(Piece::from));
    all.extend(compare_windows::scenarios().into_iter().map(Piece::from));
    all.extend(secondary_windows::scenarios().into_iter().map(Piece::from));
    all.extend(rough_color_fit::scenarios().into_iter().map(Piece::from));
    all.extend(rough_color_fields::scenarios().into_iter().map(Piece::from));
    all.extend(rough_color_follow::scenarios().into_iter().map(Piece::from));
    all.extend(stone_orientation::scenarios().into_iter().map(Piece::from));
    all.extend(
        parameter_panel_effects::scenarios()
            .into_iter()
            .map(Piece::from),
    );
    all.extend(drag_gestures::scenarios().into_iter().map(Piece::from));
    all.extend(
        pattern_picker_drafts::scenarios()
            .into_iter()
            .map(Piece::from),
    );
    all.extend(pattern_controls::scenarios().into_iter().map(Piece::from));
    all.extend(pattern_gallery::scenarios().into_iter().map(Piece::from));
    all.extend(pattern_layers::scenarios().into_iter().map(Piece::from));
    all.extend(pattern_pointer::scenarios().into_iter().map(Piece::from));
    all.extend(pattern_settings::scenarios().into_iter().map(Piece::from));
    all.extend(pattern_presets::scenarios().into_iter().map(Piece::from));
    all.extend(
        pattern_two_windows::scenarios()
            .into_iter()
            .map(Piece::from),
    );
    all.extend(
        stone_pattern_edits::scenarios()
            .into_iter()
            .map(Piece::from),
    );
    all.extend(rough_planner::pieces());
    all.extend(messages::scenarios().into_iter().map(Piece::from));
    all.extend(details_window::scenarios().into_iter().map(Piece::from));
    all.extend(tutorials::pieces());
    all.extend(recording_checks::scenarios().into_iter().map(Piece::from));
    all.extend(remote_coordinator::scenarios().into_iter().map(Piece::from));
    all.extend(
        remote_tick_settings::scenarios()
            .into_iter()
            .map(Piece::from),
    );
    all.extend(variants_keyboard::scenarios().into_iter().map(Piece::from));
    all.extend(variants_actions::scenarios().into_iter().map(Piece::from));
    all.extend(history_jump::scenarios().into_iter().map(Piece::from));
    all.extend(hdr_lighting::scenarios().into_iter().map(Piece::from));
    all.extend(hdr_design_order::scenarios().into_iter().map(Piece::from));
    all.extend(import_conflict::scenarios().into_iter().map(Piece::from));
    all.extend(variants_late::scenarios().into_iter().map(Piece::from));
    all.extend(drag_cancel::scenarios().into_iter().map(Piece::from));
    all.extend(crystal_axis_drag::scenarios().into_iter().map(Piece::from));
    all.extend(diagram_clicks::scenarios().into_iter().map(Piece::from));
    // The click-through passes of the overlays and secondary states, one piece each, then the
    // direct-invoke chunks, which are marked `last`: they invoke only the callbacks no other
    // piece (in any worker) reached.
    all.extend(coverage::pieces());
}
