//! Menus, keyboard and disabled controls: facts of the Slint code that no UI run reaches. The
//! behaviour is driven in the window by `tests/ui_harness/scenarios/raw_text_dialog.rs`.

use pleochroma_cut_test_support::app_source::{
    block, flat_code, holds_tokens, parts_text, source,
};
use pleochroma_rules::{SlintTree, SourceText};

/// Files of the desktop and the browser, each with the code that takes the keyboard back when the
/// control that held it goes away.
const KEYBOARD_GIVEN_BACK: [(&str, &str); 19] = [
    (
        "ui/components/editor_inspector/paths_view.slint",
        "changed far_shown => { if self.far_shown && self.cancel_held && explore_button.enabled { explore_button.focus(); } self.cancel_held = false; }",
    ),
    (
        "../pleochroma-web/ui/editor/paths_view.slint",
        "changed far_shown => { if self.far_shown && self.cancel-held && explore-button.enabled {",
    ),
    (
        "ui/components/editor_inspector/optimize_tab.slint",
        "changed searching => { if !self.searching && self.cancel_held && optimize_button.enabled { optimize_button.focus(); } self.cancel_held = false; }",
    ),
    (
        "../pleochroma-web/ui/editor/optimize_tab.slint",
        "changed search-running => { if !self.search-running && self.cancel-held && optimize-button.enabled {",
    ),
    (
        "ui/components/rough_planner/plan_block.slint",
        "init => { if root.plan_held {",
    ),
    (
        "../pleochroma-web/ui/planner/plan_block.slint",
        "init => { if root.plan_held {",
    ),
    (
        "ui/components/editor_inspector/variants_section.slint",
        "changed wanted => { if self.wanted { self.take_focus(); root.held_key = item.key; root.focus_key = \"\"; } }",
    ),
    (
        "../pleochroma-web/ui/editor/variants_section.slint",
        "changed wanted => { if self.wanted { self.take_focus(); } }",
    ),
    (
        "ui/components/editor_inspector/trials_view.slint",
        "if root.card_held && root.usable { root.focus_number = root.card_number; }",
    ),
    (
        "../pleochroma-web/ui/editor/trials_view.slint",
        "if self.delete_held && !self.has_selection && self.rows-shown > 0 && self.picked_row >= 0 { self.delete_held = false; self.held_row = -1; self.focus_row =",
    ),
    (
        "../pleochroma-web/ui/components/still_jobs.slint",
        "changed menu-shown => { if self.menu-shown == 0 { self.focus(); } }",
    ),
    (
        "../pleochroma-web/ui/editor/paths_view.slint",
        "changed list-shown => { if !self.list-shown",
    ),
    (
        "ui/components/render_jobs/job_row.slint",
        "changed primary_shown => { if self.primary_held",
    ),
    (
        "../pleochroma-web/ui/components/still_jobs.slint",
        "changed primary-shown => { if self.primary-held",
    ),
    (
        "../pleochroma-web/ui/editor/paths_view.slint",
        "} else if !AppModel.text-focus && !explore-button.held {",
    ),
    (
        "../pleochroma-web/ui/editor/trials_view.slint",
        "self.shrank = self.rows-shown < self.last_count;",
    ),
    (
        "ui/components/editor_inspector/variants_section.slint",
        "if self.form_now == 0 && root.form_held { root.form_held = false; root.focus_key = root.opener_key; }",
    ),
    (
        "../pleochroma-web/ui/editor/variants_section.slint",
        "self.cards-shown == self.return_count - 1",
    ),
    (
        "../pleochroma-web/ui/editor/variants_section.slint",
        "changed cancels-shown => { self.return_row = -1;",
    ),
];

/// A control that a run, a list change or a closed dialog removes may hold the keyboard, and no
/// item holds it afterwards: each of these files, desktop and browser, gives it back.
#[test]
fn a_removed_control_gives_the_keyboard_back() {
    for (path, fact) in KEYBOARD_GIVEN_BACK {
        assert!(parts_text(path).contains(fact), "{path}: missing: {fact}");
    }
    // The Rough Planner asks for the keyboard with no pulse and keeps no note of a run.
    let plan_block = "ui/components/rough_planner/plan_block.slint";
    for path in ["ui/models/rough_plan.slint", "ui/rough_planner_window.slint", plan_block] {
        assert!(!flat_code(path).contains("keys_pulse"), "{path}");
    }
    assert!(!flat_code(plan_block).contains("root.ran"));
}

/// Each of the two tabs moves the keyboard for a run in one place, without a focus pulse, and
/// the Paths view watches no list for it.
#[test]
fn the_two_tabs_focus_for_a_run_in_one_place_each() {
    let optimize = parts_text("ui/components/editor_inspector/optimize_tab.slint");
    let paths = flat_code("ui/components/editor_inspector/paths_view.slint");
    assert_eq!(optimize.matches("optimize_button.focus();").count(), 1);
    assert_eq!(paths.matches("explore_button.focus();").count(), 1);
    for text in [&optimize, &paths] {
        for gone in [
            "restore_focus_pulse",
            "list_shown",
            "restore_shown",
            "crumb_shown",
        ] {
            assert!(!text.contains(gone), "{gone}");
        }
    }
}

const RAW_TEXT_DIALOG: &str = "ui/components/raw_text_dialog.slint";
const RAW_TEXT_MODEL: &str = "ui/models/raw_text.slint";
const TARGET_SECTION: &str = "ui/components/retarget_dialog/target_section.slint";
const SPLIT_HANDLE: &str = "ui/components/split_handle.slint";
const VALUE_SLIDER: &str = "ui/components/value_slider.slint";
const KIT_VALUE_SLIDER: &str =
    "../../crates/pleochroma-ui-kit/ui/components/kit/value_slider.slint";
const RETARGET_PARTS: &str = "ui/components/retarget_dialog/parts.slint";
const PREFERENCES_DIALOG: &str = "ui/components/preferences_dialog.slint";
const JOB_ROW: &str = "ui/components/render_jobs/job_row.slint";
const DIAGRAM_LIST: &str = "ui/components/diagram_list.slint";
const SOLID_VIEWPORT: &str = "ui/components/solid_viewport.slint";
const HELP_READER: &str = "ui/components/help_reader.slint";

/// Opening a Rough Planner step places the keyboard on the window's shortcut scope.
#[test]
fn opening_a_rough_planner_step_focuses_its_shortcut_scope() {
    let window = flat_code("ui/rough_planner_window.slint");
    assert_eq!(
        window.matches("activated => { shortcuts.focus(); }").count(),
        4,
        "one per step card"
    );
    let step = flat_code("ui/components/rough_planner/step_card.slint");
    assert!(step.contains("clicked => { root.activated(); root.toggled(); }"));
}

/// A `TouchArea`'s `moved` fires only while a button is held. Fails when the Rough Planner's
/// view waits for it to read what is under a plain pointer.
#[test]
fn the_rough_planner_view_reads_a_plain_hover() {
    let view = flat_code("ui/components/rough_planner/fit_view.slint");
    assert!(view.contains("event.kind == PointerEventKind.move && !self.pressed {"));
    assert!(view.contains("self.moved();"));
}

/// The design name of a result card is a link: a `FocusScope` over its `TouchArea`. Fails
/// when the scope takes the first click for the keyboard focus, so that the link needs two.
#[test]
fn the_design_name_link_of_a_result_leaves_the_click_to_its_touch_area() {
    let card = flat_code("ui/components/rough_planner/result_card.slint");
    let scope = card
        .split_once("name_focus := FocusScope {")
        .expect("the link's focus scope")
        .1;
    let head = scope.split_once("accessible-role").expect("its role").0;
    assert!(head.contains("focus-on-click: false;"), "{head}");
    // A design that is not in the library has a dead link, and a screen reader hears so.
    assert!(scope.contains("accessible-enabled: root.link_ok;"));
}

/// Revert asks before it throws edits away, and Escape leaves the question first.
#[test]
fn revert_asks_and_escape_leaves_the_question_first() {
    let dialog = flat_code(RAW_TEXT_DIALOG);
    assert!(
        dialog.contains("clicked => { RawTextModel.confirm_revert = true; }"),
        "Revert must ask, not revert at once"
    );
    let ladder = block(RAW_TEXT_MODEL, "public function step_back()");
    assert_eq!(
        ladder,
        "if (root.confirm_discard) { root.confirm_discard = false; } else if (root.compare_open) { \
         root.leave_compare(); } else if (root.confirm_revert) { root.confirm_revert = false; } \
         else if (root.choosing_source) { root.choosing_source = false; } else { root.request_close(); }",
        "Escape leaves the innermost step before asking to close the editor"
    );
    let dismissed = block(RAW_TEXT_DIALOG, "dismissed =>");
    assert_eq!(
        dismissed,
        "let was_choosing_source = RawTextModel.choosing_source; RawTextModel.step_back(); \
         if was_choosing_source && !RawTextModel.choosing_source { root.focus_text_after_source(); }",
        "the dialog delegates Escape to the model and restores focus only after the chooser closes"
    );
    let restore = block(RAW_TEXT_DIALOG, "function focus_text_after_source()");
    assert_eq!(
        restore,
        "if !RawTextModel.compare_open && !RawTextModel.confirm_discard && !RawTextModel.confirm_revert { \
         editor.focus(); }",
        "focus returns only to the active editor"
    );
    assert!(
        !dialog.contains("property <bool> choosing_source"),
        "the dialog keeps state that Escape must know"
    );
}

/// The critical-angle tooltip calls it the smallest angle of incidence (a text fact). The crown
/// percent field is driven by `crown_percent_*`.
#[test]
fn the_critical_angle_text_is_not_reversed() {
    assert!(flat_code(TARGET_SECTION).contains("smallest angle of incidence"));
}

/// The split handle reports window coordinates: its own move with the handle it resizes.
#[test]
fn the_split_handle_measures_the_pointer_in_window_coordinates() {
    let handle = flat_code(SPLIT_HANDLE);
    assert!(handle.contains("touch.absolute-position.x + touch.mouse-x"));
    assert!(handle.contains("touch.absolute-position.y + touch.mouse-y"));
    assert_eq!(local_pointer_reads(&source(SPLIT_HANDLE)), 0);
    assert_the_clamp_stands_in_the_handle();
}

/// The clamp stands once, in the handle: each host gives the size and its limits and stores the
/// finished size.
fn assert_the_clamp_stands_in_the_handle() {
    for path in [
        "ui/components/app/tab_3d_content.slint",
        "ui/components/editor_view.slint",
    ] {
        let tree = SlintTree::new(&source(path));
        let handles: Vec<usize> = (0..tree.blocks().len())
            .filter(|&id| tree.blocks()[id].kind == "SplitHandle")
            .collect();
        assert_eq!(handles.len(), 1, "{path}");
        for id in handles {
            let names: Vec<String> = tree.bindings(id).into_iter().map(|b| b.name).collect();
            for name in ["size", "smallest", "largest"] {
                assert!(names.iter().any(|found| found == name), "{path}: no {name}");
            }
            let resized = tree.blocks().iter().any(|block| {
                block.parent == Some(id) && block.handler && block.name == "resized"
            });
            assert!(resized, "{path}: no resized");
            assert!(!tree.text(id).contains("clamp("), "{path}");
        }
    }

    let handle = source("ui/components/split_handle.slint");
    let code = handle.code();
    assert!(!code.contains("dragged") && !code.contains("last_pos"), "{code}");
    let tree = SlintTree::new(&handle);
    let moved: Vec<usize> = (0..tree.blocks().len())
        .filter(|&id| tree.blocks()[id].handler && tree.blocks()[id].name == "moved")
        .collect();
    assert_eq!(moved.len(), 1);
    assert_eq!(tree.text(moved[0]).matches("root.pointer_pos").count(), 1);
}

/// A buttonless pointer Cancel ends the slider drag before the button
/// filter, and the shared nudge and `go_to` guard serves keys and accessibility actions alike.
#[test]
fn a_slider_cancel_ends_the_drag_and_disabled_sliders_take_no_input() {
    let slider = flat_code(KIT_VALUE_SLIDER);
    let cancel = slider
        .find("e.kind == PointerEventKind.cancel")
        .expect("cancel branch");
    let filter = slider
        .find("e.button != PointerEventButton.left")
        .expect("button filter");
    assert!(
        cancel < filter,
        "the Cancel branch must come before the button filter"
    );
    assert!(slider.contains("if (!root.live) { return; } let next = root.on_grid"));
    assert!(slider.contains("function go_to(target: float) { if (!root.live) { return; }"));
}

/// A disabled control refuses every input method,
/// not only the pointer: a disabled candidate takes no accessibility action, a disabled
/// preference switch leaves the Tab order (no switch is ever disabled in the dialog, so the
/// harness cannot press one), the "Typical" preset menu's button and each of its entries
/// carry the same `live` guard (and an open menu closes when it turns not live), and a job row is
/// picked by keyboard in pick mode (only a finished job can load its view). The Mast
/// Position slider is driven by `mast_position_stays_mounted_and_follows_a_reset`.
#[test]
fn disabled_controls_refuse_every_input() {
    let parts = flat_code(RETARGET_PARTS);
    assert!(parts.contains("accessible-action-default => { if root.active { root.clicked(); } }"));
    let preferences = flat_code(PREFERENCES_DIALOG);
    assert!(preferences.contains("press := KitPress { enabled: root.enabled;"));
    let job = flat_code(JOB_ROW);
    assert!(job.contains("pick_keys := FocusScope"));
    assert!(job.contains("event.text == Key.Return || event.text == \" \""));
    let preset_menu = block(VALUE_SLIDER, "export component PresetMenu inherits Rectangle");
    assert_eq!(
        unguarded_actions(&source(VALUE_SLIDER), "PresetMenu"),
        [] as [String; 0]
    );
    assert!(
        preset_menu.contains("accessible-action-default => { if root.live { menu.show(); } }"),
        "the disabled Typical button opens its menu through its accessibility action"
    );
    let entry = preset_menu
        .split_once("KitMenuItem {")
        .map(|(_, entry)| entry)
        .expect("the preset entries");
    assert!(
        entry.contains("enabled: root.live;"),
        "a preset entry is not guarded by live"
    );
    assert!(
        !preset_menu.contains("TouchArea"),
        "the PresetMenu has a touch area of its own"
    );
    assert!(
        preset_menu
            .contains("changed live => { if (!root.live && menu.is-open) { menu.close(); } }"),
        "an open preset menu stays open when the slider turns disabled"
    );
}

/// The library list places its menu with `PopupPlace`, which flips it where there is no room
/// below and fits it to a low window. The cursor reveal is driven by
/// `library_cursor_scrolls_into_view`.
#[test]
fn menus_stay_inside_the_view_and_the_library_list_flips_its_menu() {
    let list = flat_code(DIAGRAM_LIST);
    assert!(
        list.contains("PopupPlace.offset_y(root.menu_top, root.menu_gap, self.height, 4px)"),
        "the last rows open their menu upward"
    );
    assert!(
        list.contains(
            "PopupPlace.fit_height(root.menu_top, root.menu_gap, entries.wanted_height, 4px)"
        ),
        "a menu taller than either side scrolls"
    );
}

/// The viewport's resize timer runs only while a change waits.
#[test]
fn an_idle_viewport_runs_no_resize_timer() {
    let viewport = flat_code(SOLID_VIEWPORT);
    assert!(
        viewport.contains("interval: 50ms; running: root.resize_pulse != root.resize_pulse_seen;")
    );
    assert_eq!(endless_timers(&source(SOLID_VIEWPORT)), 0);
}

const EDIT_FIGURES: &str = "ui/components/solid_viewport/edit_figures.slint";
const CRYSTAL_AXIS_OVERLAY: &str = "ui/components/solid_viewport/crystal_axis_overlay.slint";
const BASELINE_MODEL: &str = "ui/models/baseline.slint";

/// The figures card draws the typed rows Rust builds; no fixed slots
/// (`fig(0)` .. `fig(10)`), no identification of a figure by its display name.
#[test]
fn the_figures_card_draws_typed_rows_and_not_fixed_slots() {
    let card = flat_code(EDIT_FIGURES);
    assert!(card.contains("property <[KitFigure]> open_list: BaselineModel.card_open;"));
    assert!(!card.contains("fig(10)"), "no fixed figure slots");
    assert!(
        !card.contains(".name =="),
        "no figure is found by its display name"
    );
    assert!(!card.contains("\"Contrast\"") && !card.contains("\"Tilt Extinction\""));
    let model = flat_code(BASELINE_MODEL);
    assert!(model.contains("in property <[PleoFigure]> card_open"));
    assert!(!model.contains("BaselineCell") && !model.contains("BaselineFigure"));
}

const TIER_TABLE: &str = "ui/components/editor_tier_table.slint";
const TIER_TABLE_ROW: &str = "ui/components/editor_tier_table/tier_table_row.slint";
const JOBS_PANEL: &str = "ui/components/render_jobs/jobs_panel.slint";

/// The tier table and the render queue are virtualized lists of rows
/// of one height; the table's cursor scrolls to a row by its number (the row may not exist).
#[test]
fn the_tier_table_and_the_job_queue_are_virtualized_lists_of_equal_rows() {
    let table = flat_code(TIER_TABLE);
    assert!(table.contains("tier_scroll := ListView {"));
    assert!(table.contains("for entry in EditorModel.table_rows:"));
    assert!(table.contains("out property <length> row_h: 52px;"));
    let changed = block(TIER_TABLE, "changed keyboard_focus_index =>");
    assert!(changed.starts_with("root.reveal_cursor();"), "{changed}");
    assert_eq!(
        block(TIER_TABLE, "function reveal_cursor()"),
        "root.reveal_row(root.keyboard_focus_index);"
    );
    let reveal = block(TIER_TABLE, "public function reveal_row(index: int) -> length");
    assert!(reveal.starts_with(
        "if index < 0 || index >= EditorModel.tiers.length { return tier_scroll.absolute-position.y; } \
         let ry = EditorModel.tiers[index].table_row * root.row_h;"
    ), "{reveal}");
    assert!(reveal.contains(
        "if -tier_scroll.content-y > ry { tier_scroll.content-y = -ry; } \
         else if (-tier_scroll.content-y + tier_scroll.visible-height) < (ry + root.row_h) { \
         tier_scroll.content-y = -max(0px, ry + root.row_h - tier_scroll.visible-height); }"
    ), "{reveal}");
    assert!(!table.contains("for row in EditorModel.tiers"));
    let row = flat_code(TIER_TABLE_ROW);
    assert!(row.contains("height: 52px;"));
    assert!(!row.contains("group_start") && !row.contains("callback reveal"));
    assert!(row.contains("EditorModel.tier_matches_filter(candidate.search_key,"));
    let jobs = flat_code(JOBS_PANEL);
    // The queue's rows are a `ListView`; the script section below it has its own `ScrollView`.
    assert!(jobs.contains("if RenderJobsModel.rows.length > 0: ListView {"));
    assert!(jobs.contains("for entry in RenderJobsModel.rows: Rectangle {"));
    assert!(!jobs.contains("for entry in RenderJobsModel.rows: ScrollView"));
    assert!(flat_code(JOB_ROW).contains("height: 132px;"));
}

// The Paths gallery as a virtualized list over equal cards, the card's elided title and sentence
// are driven by `paths_gallery_builds_only_the_cards_in_view` (scenarios/readouts.rs).

/// A block's heading row of the tier table carries a label that names the
/// block and the tiers under it.
#[test]
fn a_tier_block_heading_row_is_announced_with_its_tiers() {
    let table = flat_code(TIER_TABLE);
    assert!(table.contains("accessible-label: self.announcement;"));
    assert!(table.contains("announcement: entry.announcement;"));
}

/// A heading's timer runs only while a jump to its own section is
/// pending (Slint cannot make a Timer conditional, so `running` is the gate).
#[test]
fn only_the_pending_heading_runs_a_timer() {
    let help = flat_code(HELP_READER);
    assert!(help.contains(
        "interval: 40ms; running: HelpModel.scroll_pending && HelpModel.scroll_section == root.block.section;"
    ));
}

/// The live axis marker follows the traced picture's size, not every
/// progressive frame (it reads the size only).
#[test]
fn the_axis_watcher_follows_the_picture_size_and_not_each_frame() {
    let watcher = flat_code(CRYSTAL_AXIS_OVERLAY);
    assert!(watcher.contains("changed rendered_w => {"));
    assert!(watcher.contains("changed rendered_h => {"));
    assert!(!watcher.contains("changed rendered_image"));
}

/// The reads of the pointer's place in the coordinates of its own area.
fn local_pointer_reads(source: &SourceText) -> usize {
    let code = source.code();
    code.matches("self.mouse-x").count() + code.matches("self.mouse-y").count()
}

/// The press and action handlers inside `component` that do not ask `root.live`.
fn unguarded_actions(source: &SourceText, component: &str) -> Vec<String> {
    let tree = SlintTree::new(source);
    let blocks = tree.blocks();
    let Some(root) = blocks
        .iter()
        .position(|block| block.component.as_deref() == Some(component))
    else {
        return Vec::new();
    };
    tree.descendants(root)
        .into_iter()
        .filter_map(|id| {
            let handler = &blocks[id];
            let element = handler.parent.filter(|_| handler.handler)?;
            let guarded = holds_tokens(tree.text(id), "root.live");
            let switched_off = || {
                tree.bindings(element)
                    .iter()
                    .any(|binding| binding.name == "enabled" && binding.value == "root.live")
            };
            let passes = match handler.name.as_str() {
                "accessible-action-default" => guarded,
                "clicked" | "activated" | "pressed" => guarded || switched_off(),
                _ => true,
            };
            (!passes).then(|| format!("{} line {}", blocks[element].kind, handler.line))
        })
        .collect()
}

/// The timers that run all the time.
fn endless_timers(source: &SourceText) -> usize {
    let tree = SlintTree::new(source);
    (0..tree.blocks().len())
        .filter(|&id| tree.blocks()[id].kind == "Timer")
        .filter(|&id| {
            tree.bindings(id)
                .iter()
                .find(|binding| binding.name == "running")
                .is_none_or(|binding| binding.value == "true")
        })
        .count()
}

fn slint_sample(text: &str) -> SourceText {
    SourceText::new("a.slint", text).expect("a Slint sample")
}

/// The same mistake written in another way is found, and the real files hold none.
#[test]
fn the_bans_name_a_shape_and_not_one_old_line() {
    for (text, reads) in [
        ("moved => { root.dragged(self.mouse-x - root.last_pos); }", 1),
        ("x: self.mouse-y + self.mouse-x;", 2),
        ("// self.mouse-x", 0),
        ("x: touch.mouse-x;", 0),
    ] {
        assert_eq!(local_pointer_reads(&slint_sample(text)), reads, "{text}");
    }

    for (body, findings) in [
        ("accessible-action-default => { menu.show(); }", 1),
        ("accessible-action-default => { if root.live { menu.show(); } }", 0),
        ("TouchArea { clicked => { menu.show(); } }", 1),
        ("TouchArea { enabled: root.live; clicked => { menu.show(); } }", 0),
        ("KitMenuItem { enabled: root.live; activated => { x(); } }", 0),
        ("KitMenuItem { activated => { x(); } }", 1),
        ("KitPress { enabled: root.live; pressed => { menu.show(); } }", 0),
        ("KitPress { pressed => { menu.show(); } }", 1),
    ] {
        let sample = slint_sample(&format!("component M inherits Rectangle {{ {body} }}"));
        assert_eq!(unguarded_actions(&sample, "M").len(), findings, "{body}");
    }
    let other = slint_sample(
        "component N inherits Rectangle { accessible-action-default => { menu.show(); } }",
    );
    assert_eq!(unguarded_actions(&other, "M"), [] as [String; 0]);

    for (text, timers) in [
        ("Timer { interval: 1s; running: true; }", 1),
        ("Timer { interval: 1s; }", 1),
        ("Timer { interval: 1s; running: root.a != root.b; }", 0),
        ("Rectangle { running: true; }", 0),
    ] {
        assert_eq!(endless_timers(&slint_sample(text)), timers, "{text}");
    }

    assert_eq!(local_pointer_reads(&source(SPLIT_HANDLE)), 0);
    assert_eq!(
        unguarded_actions(&source(VALUE_SLIDER), "PresetMenu"),
        [] as [String; 0]
    );
    assert_eq!(endless_timers(&source(SOLID_VIEWPORT)), 0);
}
