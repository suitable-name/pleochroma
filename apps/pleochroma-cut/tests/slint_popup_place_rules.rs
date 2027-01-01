//! Popup menus inside the window, and readouts that fit a narrow pane: facts of the Slint code
//! that a UI run cannot reach.

use pleochroma_cut_test_support::app_source::{flat_code, folded_tree, source};
use pleochroma_rules::flat;

const METRICS_STRIP: &str = "ui/components/compare_metrics_strip.slint";
const COMPARE_VIEW: &str = "ui/components/compare_view.slint";
const TIER_ROW_ACTIONS: &str = "ui/components/editor_tier_table/tier_row_actions.slint";
const JOB_ROW_MENU: &str = "ui/components/render_jobs/job_row_menu.slint";

/// The one placement rule of every popup menu: below its anchor when it
/// fits above the window's bottom edge, above it when it does not, and a menu taller than either
/// side gets a fitted height. The window's height reaches it from `MainWindow`.
#[test]
fn popup_menus_flip_above_their_button_at_the_window_edge() {
    let place = flat_code("../../crates/pleochroma-ui-kit/ui/components/kit/popup_place.slint");
    assert!(place.contains("pure public function offset_y("));
    assert!(
        place.contains("return -menu_height - gap;"),
        "no flip above the anchor"
    );
    assert!(place.contains("pure public function fit_height("));
    let app = flat_code("ui/app.slint");
    assert!(app.contains("PopupPlace.window_height = root.win_height;"));
    assert!(app.contains("init => { PopupPlace.window_height = root.height; }"));
}

/// A job row's menu has no copy of its own of the placement rule (a `window_h` handed down from
/// the panel).
#[test]
fn the_job_menu_takes_its_height_from_the_shared_rule() {
    let job_menu = flat_code(JOB_ROW_MENU);
    assert!(
        !job_menu.contains("window_h"),
        "the job menu has its own window height again"
    );
    assert!(job_menu.contains("PopupPlace.fit_height("));
}

/// The compare table keeps a 300 px floor and scrolls sideways below it.
#[test]
fn the_compare_table_scrolls_sideways_in_a_very_narrow_pane() {
    let strip = flat_code(METRICS_STRIP);
    assert!(strip.contains("width: max(300px, root.width - 16px - 12px);"));
    assert!(
        strip.contains("x: narrow_scroll.content-x;"),
        "the pinned header does not follow the table's sideways scroll"
    );
    assert!(strip.contains("width: max(300px, root.width - 16px - 12px); } }"));
}

/// A tier row's menu takes a fitted height and scrolls its pages.
#[test]
fn the_tier_row_menu_scrolls_when_it_is_taller_than_the_room() {
    let actions = flat_code(TIER_ROW_ACTIONS);
    assert!(actions.contains("height: PopupPlace.fit_height("));
    // The kit's menu scrolls its own entries.
    assert!(actions.contains("list := KitMenu {"));
    assert!(actions.contains("finish_list := KitMenu {"));
    assert!(actions.contains("finish_list.wanted_height"));
}

/// The planner's tooltip card adds its distance from the pointer once, in the Slint file, in both
/// apps: the Rust side sends the place of the pointer.
#[test]
fn the_planner_tooltip_adds_its_distance_once() {
    for path in [
        "ui/components/rough_planner/fit_view.slint",
        "../pleochroma-web/ui/planner/fit_view.slint",
    ] {
        let tree = folded_tree(&source(path));
        let title = (0..tree.blocks().len())
            .find(|&id| {
                tree.bindings(id).iter().any(|binding| {
                    binding.name == "text" && binding.value.contains("hover-tip-title")
                })
            })
            .unwrap_or_else(|| panic!("{path}: no tooltip title"));
        let card = tree
            .ancestors(title)
            .into_iter()
            .find(|&id| tree.bindings(id).iter().any(|binding| binding.name == "x"))
            .unwrap_or_else(|| panic!("{path}: no tooltip card"));
        for (name, place) in [("x", "hover-tip-x + 14px"), ("y", "hover-tip-y + 18px")] {
            let value = tree
                .bindings(card)
                .into_iter()
                .find(|binding| binding.name == name)
                .map_or_default(|binding| flat(&binding.value));
            assert!(value.contains(place), "{path}: {name}: {value}");
        }
    }
    for path in [
        "src/gui/rough_plan/view/tip.rs",
        "../pleochroma-web/src/planner/view.rs",
        "../pleochroma-web/src/planner/view/hover.rs",
    ] {
        assert!(!source(path).code().contains("TIP_OFFSET"), "{path}");
    }
}

// The Color popup's fitted height, the diagnostics panel's missing floor, the More Actions
// button's state and the guide panel's scroll reset are driven in the window by
// `tests/ui_harness/scenarios/panels.rs`.

/// The pair of rock maps and the "not rated" frame fit the room their host gives them. (The
/// Paths detail pair is driven by `path_page_gates_actions_and_shows_angles_only`; the
/// compare strip's frame is pinned here.)
#[test]
fn the_not_rated_frame_fits_a_narrow_pane() {
    let strip = flat_code(METRICS_STRIP);
    assert!(strip.contains("room: root.room;"));
    assert!(strip.contains("width: min(root.pair_narrow ? 392px : 520px, root.room);"));
}

/// The compare view's size timer runs only while a resize waits.
#[test]
fn an_idle_compare_view_runs_no_resize_timer() {
    let view = flat_code(COMPARE_VIEW);
    assert!(view.contains(
        "running: CompareModel.is_open && root.resize_pulse != root.resize_pulse_seen;"
    ));
    // A view mounted over an open comparison reports its size once.
    let init = view
        .split_once("init => {")
        .and_then(|(_, rest)| rest.split_once('}'))
        .map_or("", |(block, _)| block);
    assert!(init.contains("root.resize_pulse = 1;"), "{init}");
}
