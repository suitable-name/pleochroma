//! The Design Paths states of the click-through passes: the Paths view in the Optimize tab (Advanced
//! and Simple, before and after a look, with a result and with a run line), the gallery (the grid,
//! the detail page, the preview bar, the run line) and the Simple interface's way in.
//!
//! Proves: in each state every enabled control of the scope is pressed once (the engine of
//! `overlays.rs`) after the state's `open` function reached the page the way a user does. No state
//! starts a run: the controls that would (`Explore Paths`, `Look at This Design`, `Explore Again`
//! and the link after the held-back sentence, `Explore Further`) are denied, and the data of a
//! result is written to `PathsModel` the way the desktop glue writes it, since a run is a long job.
//! The cards then have no result behind them on the Rust side, so the callbacks of a card end at
//! once.
//!
//! Also here: the states that show the controls a plain result hides (the Advanced run card open, a
//! result that came from "Explore Further" with its breadcrumb and pictures to refresh, the card's
//! "..." menu, the detail page of a later path, the Optimize tab's offer, the Optical panel's two
//! rock layers and the two Design Paths commands of the Add Tier menu with their window open).

use super::{
    super::{Piece, existing_install},
    overlay_states::{Base, NONE, State, deny, edit_tab, inspector, press},
    state_pieces,
};
use crate::support::{
    HarnessApp,
    app::{pump, wait_until},
    smoke::{DenyMatch, DenyRule},
};
use pleochroma_cut::{
    EditorModel, OpticalModel, OptimizeModel, PathsBadge, PathsBaseTile, PathsCard, PathsChip,
    PathsFigureGroup, PathsFigureRow, PathsModel, PathsPictures, PathsRegionBar, PathsRegionSplit,
    PathsSheetRow, PathsStepRow, PathsTriedRow, PathsWeaknessRow, PreferencesModel,
    SolidPreviewModel,
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::time::Duration;

/// What the passes leave alone in every Paths state.
const DENY_PATHS: &[DenyRule] = &[
    deny(
        DenyMatch::Exact,
        "explore paths",
        "long job: starts a Paths run on a worker thread (the scenario paths_view_and_gallery drives the view through the model)",
    ),
    deny(
        DenyMatch::Contains,
        "look at this design",
        "long job: reads the stone on a worker thread",
    ),
    deny(
        DenyMatch::Contains,
        "explore again",
        "long job: starts a Paths run (this also matches the link after the held-back sentence)",
    ),
    deny(
        DenyMatch::Contains,
        "explore further",
        "long job: starts a Paths run from a path",
    ),
];

/// The pieces of this file: one `overlay:paths:<state>` piece per state.
pub fn pieces() -> Vec<Piece> {
    state_pieces("paths", existing_install, states)
}

/// A model of `items`.
fn rows<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items))
}

/// A delta chip.
fn chip(text: &str, tone: i32) -> PathsChip {
    PathsChip {
        text: text.into(),
        tone,
        ..Default::default()
    }
}

/// A fired weakness row, with the link "Show in Live Render" on request.
fn weakness(code: &str, sentence: &str, link: &str) -> PathsWeaknessRow {
    PathsWeaknessRow {
        code: code.into(),
        sentence: sentence.into(),
        tooltip: "Center observer share 26.5 %".into(),
        severity: 0.6,
        link: link.into(),
        layer: i32::from(!link.is_empty()),
        ..Default::default()
    }
}

/// One path card.
fn card(id: i32, title: &str, warning: bool) -> PathsCard {
    PathsCard {
        id,
        title: title.into(),
        addresses: "Addresses: viewer's reflection in the center".into(),
        sentence: "Adds 5 culet facets at 38.0°: the viewer's reflection in the center shrinks from 27 % to 6 %.".into(),
        status_line: "Cuts to meet points; the girdle stays level.".into(),
        badges: rows(vec![PathsBadge {
            text: if warning {
                "2 tiers without a meet point".into()
            } else {
                "Meet-point".into()
            },
            tone: if warning { 2 } else { 1 },
            tooltip: "Every depth is a point the cutter can cut to.".into(),
        }]),
        chips: rows(vec![
            chip("Center reflection 6 % −21", 1),
            chip("Brilliance 84.1 −0.8", 0),
        ]),
        has_warning: warning,
        rocked_tilt_deg: 10,
        ..Default::default()
    }
}

/// The weakness rows.
fn fill_sensing(model: &PathsModel<'_>) {
    model.set_has_sensing(true);
    model.set_weaknesses(rows(vec![
        weakness(
            "S1",
            "About a quarter of the center mirrors the viewer.",
            "Show in Live Render",
        ),
        weakness(
            "S2",
            "The center returns light from one direction only.",
            "",
        ),
    ]));
}

/// A result of two paths, one with a warning badge, and the held-back sentence with its link.
fn fill_result(model: &PathsModel<'_>) {
    fill_sensing(model);
    model.set_has_base(true);
    model.set_has_result(true);
    model.set_base_tile(PathsBaseTile {
        title: "Your design now".into(),
        chips: rows(vec![chip("Center reflection 27 %", 0)]),
        rocked_axis: 0,
        rocked_tilt_deg: -10,
    });
    let stepped = PathsCard {
        steps: 3,
        ..card(1, "Pavilion split, 2 teeth", true)
    };
    model.set_cards(rows(vec![card(0, "Culet facets", false), stepped]));
    model.set_card_pictures(rows(vec![PathsPictures::default(); 2]));
    model.set_summary("2 paths · Standard run · figures under the grading tray".into());
    model.set_tried_line("11 move types, 214 designs tried.".into());
    model.set_tried_rows(rows(vec![PathsTriedRow {
        family: "Culet facets".into(),
        tried: true,
        text: "20 designs tried: 4 could not be cut to meet points, 1 shown".into(),
    }]));
    model.set_held_back("Girdle facets found no meet point.".into());
    model.set_dismissed_count(1);
    model.set_selected(0);
}

/// The result of an "Explore Further": the breadcrumb shows (so "Back to Start" does), and the
/// pictures were made under another light than the view has now (so "Refresh Pictures" does).
fn fill_explored(model: &PathsModel<'_>) {
    fill_result(model);
    model.set_breadcrumb("Pavilion split".into());
    model.set_can_refresh_pictures(true);
}

/// The result with its gallery open.
fn fill_gallery(model: &PathsModel<'_>) {
    fill_result(model);
    model.set_gallery_open(true);
}

/// The gallery of an explored result: "Back to Start" in its header and "Refresh Pictures" under it.
fn fill_gallery_explored(model: &PathsModel<'_>) {
    fill_explored(model);
    model.set_gallery_open(true);
}

/// The gallery with the detail page of the first path open.
fn fill_detail(model: &PathsModel<'_>) {
    fill_gallery(model);
    model.set_detail_open(true);
    model.set_detail_counter("1 of 2".into());
    model.set_detail_has_next(true);
    model.set_detail_groups(rows(vec![PathsFigureGroup {
        title: "Table up".into(),
        note: "".into(),
        measuring: false,
        rows: rows(vec![PathsFigureRow {
            label: "Brilliance".into(),
            base: "84.9".into(),
            path: "84.1".into(),
            change: "−0.8".into(),
            tone: 0,
            tooltip: "".into(),
        }]),
    }]));
    model.set_detail_regions(rows(vec![PathsRegionBar {
        region: "Center".into(),
        base: PathsRegionSplit {
            bright: 73.5,
            reflection: 26.5,
            dark: 0.0,
        },
        path: PathsRegionSplit {
            bright: 94.0,
            reflection: 6.0,
            dark: 0.0,
        },
    }]));
    model.set_detail_sheet(rows(vec![PathsSheetRow {
        tag: "New".into(),
        order: 1,
        code: "P4".into(),
        name: "Culet".into(),
        from: "".into(),
        to: "38.00° 0 16 32 48 64".into(),
        meets: "Meet P1, P2".into(),
    }]));
    model.set_detail_steps(rows(vec![
        step_row(1, "Culet facets", "Center reflection 6 % −21", false),
        step_row(2, "Smaller table", "Brilliance 84.1 −0.8", false),
        step_row(3, "Pavilion angles", "Rated tilt 71.0 +2.1", true),
    ]));
}

/// One step of the detail page's Steps section, with one chip.
fn step_row(number: i32, phrase: &str, chip_text: &str, last: bool) -> PathsStepRow {
    PathsStepRow {
        number,
        phrase: phrase.into(),
        chips: rows(vec![chip(chip_text, 0)]),
        last,
    }
}

/// The detail page of the last path: "Previous Path" works and "Next Path" does not.
fn fill_detail_last(model: &PathsModel<'_>) {
    fill_detail(model);
    model.set_selected(1);
    model.set_detail_counter("2 of 2".into());
    model.set_detail_has_previous(true);
    model.set_detail_has_next(false);
}

/// The gallery with the first path previewed and the viewport alone under the bar.
fn fill_preview(model: &PathsModel<'_>) {
    fill_gallery(model);
    model.set_previewed(0);
    model.set_previewed_title("Culet facets".into());
    model.set_preview_alone(true);
}

/// The result with a run active: the run line shows in the gallery's header and, with the gallery
/// closed, in the inspector.
fn fill_running(model: &PathsModel<'_>) {
    fill_gallery(model);
    model.set_running(true);
    model.set_can_stop(true);
    model.set_stage(2);
    model.set_stage_text("Trying moves: 86 of 240".into());
    model.set_done(86);
    model.set_total(240);
}

/// The Optimize tab with the Paths view showing; the glue answers the mode, so the data is written
/// after it.
fn paths_view(a: &HarnessApp) {
    inspector(a, 2);
    let model = a.ui().global::<PathsModel>();
    model.set_active(true);
    model.invoke_mode_changed();
    pump(400);
}

/// The Paths view with `fill` written to it.
fn paths_filled(a: &HarnessApp, fill: fn(&PathsModel<'_>)) {
    paths_view(a);
    fill(&a.ui().global::<PathsModel>());
    pump(400);
}

/// The Design place with the gallery's data written; the gallery needs no Paths view.
fn gallery_filled(a: &HarnessApp, fill: fn(&PathsModel<'_>)) {
    edit_tab(a);
    let model = a.ui().global::<PathsModel>();
    fill(&model);
    pump(500);
}

/// The Paths view of the Advanced interface with the folded run card open (Paths to Show, Seeds per
/// Move, Refine Steps and Seed), written after the view's own push like the other states.
fn paths_run_card(a: &HarnessApp) {
    paths_view(a);
    a.ui().global::<PathsModel>().set_run_card_open(true);
    pump(400);
}

/// The Design place with the gallery showing and the "..." menu of the first card open.
fn gallery_card_menu(a: &HarnessApp) {
    gallery_filled(a, fill_gallery);
    if !press(a, "More actions for Culet facets", None) {
        println!(
            "ui-harness:   overlay Gallery, card menu: the first card shows no \"...\" button"
        );
    }
    pump(250);
}

/// The Optimize tab (Search view) after a run that found little: the offer sentence with its link
/// "Explore Paths", which only opens the Paths view.
fn optimize_offer(a: &HarnessApp) {
    inspector(a, 2);
    let optimize = a.ui().global::<OptimizeModel>();
    optimize.set_has_results(true);
    optimize.set_paths_offer(
        "The search changed little. Paths tries structural changes it cannot make.".into(),
    );
    pump(300);
}

/// The Optical Diagnostics panel once a look at the design is done: the two rock layers' check boxes
/// take the place of the button "Look at This Design".
fn optical_rock_layers(a: &HarnessApp) {
    edit_tab(a);
    let editor = a.ui().global::<EditorModel>();
    let _ = wait_until(Duration::from_secs(10), || {
        editor.get_busy_action().is_empty() && !editor.get_solve_running()
    });
    // The panel and the toolbar button that opens it exist only in Path-Traced mode.
    a.ui().global::<SolidPreviewModel>().set_view_mode(1);
    pump(400);
    let optical = a.ui().global::<OpticalModel>();
    optical.set_pattern_sensed(true);
    optical.set_panel_open(true);
    pump(300);
}

/// Opens the window of a Design Paths command the way a user does: the chevron of the Add Tier
/// split button, then its menu item `item`. The window shows its choices once the stone is read
/// (status 2 or 3); the lists a template cannot fill are written when the glue left them empty.
fn builder_window(a: &HarnessApp, item: &str) {
    edit_tab(a);
    let editor = a.ui().global::<EditorModel>();
    let _ = wait_until(Duration::from_secs(10), || {
        editor.get_busy_action().is_empty() && !editor.get_solve_running()
    });
    pump(250);
    if !(press(a, "More Ways to Add a Tier", None) && press(a, item, None)) {
        println!("ui-harness:   overlay {item}: the Add Tier menu did not open the window");
        return;
    }
    let settled = wait_until(Duration::from_secs(15), || {
        matches!(editor.get_builder_status(), 2 | 3)
    });
    if !settled {
        println!("ui-harness:   overlay {item}: the stone was not read in time");
    }
    pump(300);
    if editor.get_builder_index_sets().row_count() == 0 {
        editor.set_builder_index_sets(rows(vec![SharedString::from("Index set 1")]));
    }
    if !editor.get_builder_meets_enabled() {
        editor.set_builder_meets_enabled(true);
        editor.set_builder_meets(rows(vec![SharedString::from("Corner 1")]));
    }
    pump(300);
}

/// The Optimize tab in the Simple interface.
fn simple_optimize(a: &HarnessApp) {
    inspector(a, 2);
    let preferences = a.ui().global::<PreferencesModel>();
    preferences.set_simple_mode(true);
    preferences.invoke_simple_mode_changed(true);
    pump(500);
}

/// The states of this file, one entry each.
#[expect(
    clippy::too_many_lines,
    reason = "one table of states: each entry is a name, a scope and the steps that open it"
)]
fn states() -> Vec<State> {
    vec![
        State {
            name: "Inspector: Optimize, Paths, idle",
            base: Base::Design,
            scope: Some("EditorInspector"),
            deny: DENY_PATHS,
            open: paths_view,
        },
        State {
            name: "Inspector: Optimize, Paths, after the look",
            base: Base::Design,
            scope: Some("EditorInspector"),
            deny: DENY_PATHS,
            open: |a| paths_filled(a, fill_sensing),
        },
        State {
            name: "Inspector: Optimize, Paths, result",
            base: Base::Design,
            scope: Some("EditorInspector"),
            deny: DENY_PATHS,
            open: |a| paths_filled(a, fill_explored),
        },
        State {
            name: "Inspector: Optimize, Paths, run card open",
            base: Base::Design,
            scope: Some("EditorInspector"),
            deny: DENY_PATHS,
            open: paths_run_card,
        },
        State {
            name: "Inspector: Optimize, offer to explore paths",
            base: Base::Design,
            scope: Some("EditorInspector"),
            deny: NONE,
            open: optimize_offer,
        },
        State {
            name: "Inspector: Optimize, Paths, run in the inspector",
            base: Base::Design,
            scope: Some("EditorInspector"),
            deny: DENY_PATHS,
            open: |a| {
                paths_filled(a, |model| {
                    fill_result(model);
                    model.set_running(true);
                    model.set_can_stop(true);
                    model.set_stage_text("Trying moves: 86 of 240".into());
                    model.set_done(86);
                    model.set_total(240);
                });
            },
        },
        State {
            name: "Inspector: Optimize, Simple, Explore Paths button",
            base: Base::Design,
            scope: Some("EditorInspector"),
            deny: DENY_PATHS,
            open: simple_optimize,
        },
        State {
            name: "Inspector: Optimize, Simple, Paths view",
            base: Base::Design,
            scope: Some("EditorInspector"),
            deny: DENY_PATHS,
            open: |a| {
                simple_optimize(a);
                let model = a.ui().global::<PathsModel>();
                model.set_active(true);
                model.invoke_mode_changed();
                pump(400);
            },
        },
        State {
            name: "Gallery, grid",
            base: Base::Design,
            scope: Some("PathsGallery"),
            deny: DENY_PATHS,
            open: |a| gallery_filled(a, fill_gallery_explored),
        },
        State {
            name: "Gallery, detail page",
            base: Base::Design,
            scope: Some("PathsGallery"),
            deny: DENY_PATHS,
            open: |a| gallery_filled(a, fill_detail),
        },
        State {
            name: "Gallery, detail page, last path",
            base: Base::Design,
            scope: Some("PathsGallery"),
            deny: DENY_PATHS,
            open: |a| gallery_filled(a, fill_detail_last),
        },
        State {
            name: "Gallery, card menu",
            base: Base::Design,
            scope: Some("PathsGallery"),
            deny: DENY_PATHS,
            open: gallery_card_menu,
        },
        State {
            name: "Gallery, preview bar",
            base: Base::Design,
            scope: Some("PathsGallery"),
            deny: DENY_PATHS,
            open: |a| gallery_filled(a, fill_preview),
        },
        State {
            name: "Gallery, run line",
            base: Base::Design,
            scope: Some("PathsGallery"),
            deny: DENY_PATHS,
            open: |a| gallery_filled(a, fill_running),
        },
        State {
            name: "Gallery, empty result",
            base: Base::Design,
            scope: Some("PathsGallery"),
            deny: NONE,
            open: |a| {
                gallery_filled(a, |model| {
                    model.set_has_result(true);
                    model.set_gallery_open(true);
                    model.set_notice(
                        "No path found. Nothing tried could be cut to meet points.".into(),
                    );
                });
            },
        },
        State {
            name: "Design place, Optical Diagnostics panel, rock layers",
            base: Base::Design,
            scope: Some("OpticalPanel"),
            deny: NONE,
            open: optical_rock_layers,
        },
        State {
            name: "Tier table, Add Culet Facets window",
            base: Base::Design,
            scope: Some("TierTableToolbar"),
            deny: NONE,
            open: |a| builder_window(a, "Add Culet Facets"),
        },
        State {
            name: "Tier table, Add Break Facets window",
            base: Base::Design,
            scope: Some("TierTableToolbar"),
            deny: NONE,
            open: |a| builder_window(a, "Add Break Facets"),
        },
    ]
}
