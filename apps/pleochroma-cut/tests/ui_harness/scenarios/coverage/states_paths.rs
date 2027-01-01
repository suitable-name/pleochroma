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
    overlay_states::{
        Base, NONE, Scope, State, state, deny, edit_tab, field, inspector, list_of, open_with,
        press_until, shows, simple_interface, text_mark, to_mark,
    },
    state_pieces,
};
use crate::support::{
    HarnessApp,
    app::pump,
    reach,
    smoke::{DenyMatch, DenyRule},
};
use pleochroma_cut::{
    EditorModel, OpticalModel, OptimizeModel, PathBuilderModel, PathsAlone, PathsBadge,
    PathsBaseTile, PathsCard,
    PathsChip, PathsFigureGroup, PathsFigureRow, PathsModel, PathsPictures, PathsRegionBar,
    PathsRegionSplit, PathsSheetRow, PathsStepRow, PathsTriedRow, PathsWeaknessRow,
    SolidPreviewModel, harness_routes::control::Control,
};
use slint::{ComponentHandle, Model, SharedString};
use std::time::Duration;

/// The text of the link of a fired weakness row.
const LINK: &str = "Show in Path-Traced";
/// The notice of a result with no path.
const NO_PATH: &str = "No path found. Nothing tried could be cut to meet points.";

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

/// A delta chip.
fn chip(text: &str, tone: i32) -> PathsChip {
    PathsChip {
        text: text.into(),
        tone,
        ..Default::default()
    }
}

/// A fired weakness row, with the link "Show in Path-Traced" on request.
fn weakness(sentence: &str, link: &str) -> PathsWeaknessRow {
    PathsWeaknessRow {
        sentence: sentence.into(),
        tooltip: "Center observer share 37 %".into(),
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
        sentence: "Adds 5 culet facets at 38.0°: the viewer's reflection in the center shrinks from 37 % to 6 %.".into(),
        status_line: "Cuts to meet points; the girdle stays level.".into(),
        badges: list_of(vec![PathsBadge {
            text: if warning {
                "2 tiers without a meet point".into()
            } else {
                "Meet-point".into()
            },
            tone: if warning { 2 } else { 1 },
            tooltip: "Every depth is a point the cutter can cut to.".into(),
        }]),
        chips: list_of(vec![
            chip("Center reflection 6 % −31", 1),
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
    model.set_weaknesses(list_of(vec![
        weakness(
            "About 37 % of the center mirrors the viewer, so it goes dark when you look straight down.",
            LINK,
        ),
        weakness(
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
        chips: list_of(vec![chip("Center reflection 37 %", 0)]),
        rocked_tilt_deg: -10,
    });
    let stepped = PathsCard {
        steps: 3,
        ..card(1, "Pavilion split, 2 teeth", true)
    };
    model.set_cards(list_of(vec![card(0, "Culet facets", false), stepped]));
    model.set_card_pictures(list_of(vec![PathsPictures::default(); 2]));
    model.set_summary("2 paths · Standard run · figures under the grading tray".into());
    model.set_tried_line("11 move types, 214 designs tried.".into());
    model.set_tried_rows(list_of(vec![PathsTriedRow {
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
    model.set_detail_groups(list_of(vec![PathsFigureGroup {
        title: "Table up".into(),
        note: "".into(),
        measuring: false,
        rows: list_of(vec![PathsFigureRow {
            label: "Brilliance".into(),
            base: "84.9".into(),
            path: "84.1".into(),
            change: "−0.8".into(),
            tone: 0,
            tooltip: "".into(),
        }]),
    }]));
    model.set_detail_regions(list_of(vec![PathsRegionBar {
        region: "Center".into(),
        base: PathsRegionSplit {
            bright: 63.0,
            reflection: 37.0,
            dark: 0.0,
        },
        path: PathsRegionSplit {
            bright: 94.0,
            reflection: 6.0,
            dark: 0.0,
        },
    }]));
    model.set_detail_sheet(list_of(vec![PathsSheetRow {
        tag: "New".into(),
        order: 1,
        code: "P4".into(),
        name: "Culet".into(),
        from: "".into(),
        to: "38.00° 0 16 32 48 64".into(),
        meets: "Meet P1, P2".into(),
    }]));
    model.set_detail_steps(list_of(vec![
        step_row(1, "Culet facets", chip("Center reflection 6 % −31", 1), false),
        step_row(2, "Smaller table", chip("Brilliance 84.1 −0.8", 0), false),
        step_row(3, "Pavilion angles", chip("Rated tilt 71.0 +2.1", 0), true),
    ]));
}

/// One step of the detail page's Steps section, with one chip.
fn step_row(number: i32, phrase: &str, chip: PathsChip, last: bool) -> PathsStepRow {
    PathsStepRow {
        number,
        phrase: phrase.into(),
        chips: list_of(vec![chip]),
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
    model.set_alone(PathsAlone::Preview);
    model.set_alone_text("Previewing: Culet facets".into());
}

/// The result with a run active: the run line shows in the gallery's header and, with the gallery
/// closed, in the inspector.
fn fill_running(model: &PathsModel<'_>) {
    fill_gallery(model);
    model.set_running(true);
    model.set_can_stop(true);
    model.set_stage_text("Trying moves: 86 of 240".into());
    model.set_done(86);
    model.set_total(240);
}

/// The Optimize tab with the Paths view showing; the glue answers the mode, so the data is written
/// after it.
fn paths_view(a: &HarnessApp) -> Result<(), String> {
    inspector(a, 2)?;
    pleochroma_cut::gui::harness_show_paths_view(a.ui());
    pump(400);
    Ok(())
}

/// The Paths view with `fill` written to it.
fn paths_filled(a: &HarnessApp, fill: fn(&PathsModel<'_>)) -> Result<(), String> {
    paths_view(a)?;
    fill(&a.ui().global::<PathsModel>());
    pump(400);
    Ok(())
}

/// The Design place with the gallery's data written; the gallery needs no Paths view.
fn gallery_filled(a: &HarnessApp, fill: fn(&PathsModel<'_>)) {
    edit_tab(a);
    let model = a.ui().global::<PathsModel>();
    fill(&model);
    pump(500);
}

/// The gallery written with `fill`; `mark` is on screen afterwards.
fn gallery_at(
    a: &HarnessApp,
    mark: Control<'_>,
    fill: fn(&PathsModel<'_>),
) -> Result<(), String> {
    to_mark(a, mark, |a| {
        gallery_filled(a, fill);
        Ok(())
    })
}

/// The Paths view written with `fill`; `mark` is on screen afterwards.
fn view_at(a: &HarnessApp, mark: Control<'_>, fill: fn(&PathsModel<'_>)) -> Result<(), String> {
    to_mark(a, mark, |a| paths_filled(a, fill))
}

/// The Paths view of the Advanced interface with the folded run card open (Paths to Show, Seeds per
/// Move, Refine Steps and Seed), written after the view's own push like the other states.
fn paths_run_card(a: &HarnessApp) -> Result<(), String> {
    paths_view(a)?;
    a.ui().global::<PathsModel>().set_run_card_open(true);
    pump(400);
    Ok(())
}

/// The Design place with the gallery showing and the "..." menu of the first card open.
fn gallery_card_menu(a: &HarnessApp) -> Result<(), String> {
    let further = Control::starting("Explore Further from ");
    to_mark(a, further, |a| {
        gallery_filled(a, fill_gallery);
        press_until(
            a,
            Control::named("More actions for Culet facets"),
            "the card menu is open",
            || shows(a, further),
        )?;
        pump(250);
        Ok(())
    })
}

/// The Optimize tab (Search view) after a run that found little: the offer sentence with its link
/// "Explore Paths", which only opens the Paths view.
fn optimize_offer(a: &HarnessApp) -> Result<(), String> {
    inspector(a, 2)?;
    let optimize = a.ui().global::<OptimizeModel>();
    optimize.set_has_results(true);
    optimize.set_paths_offer(
        "The search changed little. Paths tries structural changes it cannot make.".into(),
    );
    pump(300);
    Ok(())
}

/// The Optical Diagnostics panel once a look at the design is done: the two rock layers' check boxes
/// take the place of the button "Look at This Design".
fn optical_rock_layers(a: &HarnessApp) -> Result<(), String> {
    let rocked = Control::named("Static when rocked layer");
    to_mark(a, rocked, |a| {
        edit_tab(a);
        wait_idle(a)?;
        // The panel and the toolbar button that opens it exist only in Path-Traced mode.
        a.ui().global::<SolidPreviewModel>().set_view_mode(1);
        pump(400);
        let optical = a.ui().global::<OpticalModel>();
        optical.set_pattern_sensed(true);
        optical.set_panel_open(true);
        pump(300);
        Ok(())
    })
}

/// No action is running and no solve.
fn wait_idle(a: &HarnessApp) -> Result<(), String> {
    let editor = a.ui().global::<EditorModel>();
    reach("no action is running", Duration::from_secs(10), || {
        editor.get_busy_action().is_empty() && !editor.get_solve_running()
    })
}

/// Opens the window of a Design Paths command the way a user does: the chevron of the Add Tier
/// split button, then its menu item `item`. The window shows its choices once the stone is read
/// (status 2 or 3). A template has no corner for "Meet At", so one is written when the window
/// offers none.
fn builder_window(a: &HarnessApp, item: &str) -> Result<(), String> {
    let cancel = Control::named("Cancel the Command");
    to_mark(a, cancel, |a| {
        edit_tab(a);
        wait_idle(a)?;
        pump(250);
        let builder = a.ui().global::<PathBuilderModel>();
        open_with(a, Control::named("More Ways to Add a Tier"), item)?;
        press_until(a, Control::named(item), "the stone is read", || {
            matches!(builder.get_builder_status(), 2 | 3)
        })?;
        pump(300);
        if builder.get_builder_index_sets().row_count() == 0 {
            return Err("the builder window offers no index set".to_owned());
        }
        if !builder.get_builder_meets_enabled() {
            crate::support::effects::synthetic("builder: Meet At without a corner");
            builder.set_builder_meets_enabled(true);
            builder.set_builder_meets(list_of(vec![SharedString::from("Corner 1")]));
        }
        pump(300);
        Ok(())
    })
}

/// The Optimize tab in the Simple interface.
fn simple_optimize(a: &HarnessApp) -> Result<(), String> {
    inspector(a, 2)?;
    simple_interface(a)
}

/// The states of this file, one entry each.
fn states() -> Vec<State> {
    let mut all = inspector_states();
    all.extend(gallery_states());
    all.extend(window_states());
    all
}

/// The Optimize tab of the inspector: Paths idle, filled, running and in the Simple interface.
fn inspector_states() -> Vec<State> {
    vec![
        state(
            "Inspector: Optimize, Paths, idle",
            Base::Design,
            Scope::Component("EditorInspector"),
            DENY_PATHS,
            |a| {
                let add = Control::named("Add Facets").inside_component("PathsView");
                to_mark(a, add, paths_view)
            },
        ),
        state(
            "Inspector: Optimize, Paths, after the look",
            Base::Design,
            Scope::Component("EditorInspector"),
            DENY_PATHS,
            |a| view_at(a, Control::starting(LINK), fill_sensing),
        ),
        state(
            "Inspector: Optimize, Paths, result",
            Base::Design,
            Scope::Component("EditorInspector"),
            DENY_PATHS,
            |a| view_at(a, Control::named("Back to Start"), fill_explored),
        ),
        state(
            "Inspector: Optimize, Paths, run card open",
            Base::Design,
            Scope::Component("EditorInspector"),
            DENY_PATHS,
            |a| to_mark(a, field("Seeds per Move"), paths_run_card),
        ),
        state(
            "Inspector: Optimize, offer to explore paths",
            Base::Design,
            Scope::Component("EditorInspector"),
            NONE,
            |a| {
                let explore = Control::named("Explore Paths").inside_component("OptimizeTab");
                to_mark(a, explore, optimize_offer)
            },
        ),
        state(
            "Inspector: Optimize, Paths, run in the inspector",
            Base::Design,
            Scope::Component("EditorInspector"),
            DENY_PATHS,
            |a| {
                let cancel = Control::named("Cancel").inside_component("PathsView");
                view_at(a, cancel, |model| {
                    fill_result(model);
                    model.set_running(true);
                    model.set_can_stop(true);
                    model.set_stage_text("Trying moves: 86 of 240".into());
                    model.set_done(86);
                    model.set_total(240);
                })
            },
        ),
        state(
            "Inspector: Optimize, Simple, Explore Paths button",
            Base::Design,
            Scope::Component("EditorInspector"),
            DENY_PATHS,
            |a| {
                to_mark(a, Control::named("Explore Paths..."), simple_optimize)
            },
        ),
        state(
            "Inspector: Optimize, Simple, Paths view",
            Base::Design,
            Scope::Component("EditorInspector"),
            DENY_PATHS,
            |a| {
                to_mark(a, Control::named("Back to Optimize"), |a| {
                    simple_optimize(a)?;
                    pleochroma_cut::gui::harness_show_paths_view(a.ui());
                    pump(400);
                    Ok(())
                })
            },
        ),
    ]
}

/// The Paths gallery: grid, detail page, card menu, preview bar, run line and the empty result.
fn gallery_states() -> Vec<State> {
    vec![
        state(
            "Gallery, grid",
            Base::Design,
            Scope::Component("PathsGallery"),
            DENY_PATHS,
            |a| {
                gallery_at(a, Control::named("Refresh Pictures"), fill_gallery_explored)
            },
        ),
        state(
            "Gallery, detail page",
            Base::Design,
            Scope::Component("PathsGallery"),
            DENY_PATHS,
            |a| gallery_at(a, Control::named("Next Path"), fill_detail),
        ),
        state(
            "Gallery, detail page, last path",
            Base::Design,
            Scope::Component("PathsGallery"),
            DENY_PATHS,
            |a| {
                gallery_at(a, Control::named("Previous Path"), fill_detail_last)
            },
        ),
        state(
            "Gallery, card menu",
            Base::Design,
            Scope::Component("PathsGallery"),
            DENY_PATHS,
            gallery_card_menu,
        ),
        state(
            "Gallery, preview bar",
            Base::Design,
            Scope::Component("PathsGallery"),
            DENY_PATHS,
            |a| gallery_at(a, Control::named("Back to Paths"), fill_preview),
        ),
        state(
            "Gallery, run line",
            Base::Design,
            Scope::Component("PathsGallery"),
            DENY_PATHS,
            |a| {
                let cancel = Control::named("Cancel").inside_component("PathsGallery");
                gallery_at(a, cancel, fill_running)
            },
        ),
        state(
            "Gallery, empty result",
            Base::Design,
            Scope::Component("PathsGallery"),
            NONE,
            |a| {
                let notice = text_mark(NO_PATH).inside_component("PathsGallery");
                gallery_at(a, notice, |model| {
                    model.set_has_result(true);
                    model.set_gallery_open(true);
                    model.set_notice(NO_PATH.into());
                })
            },
        ),
    ]
}

/// The Optical Diagnostics rock layers and the two builder windows of the tier table.
fn window_states() -> Vec<State> {
    vec![
        state(
            "Design place, Optical Diagnostics panel, rock layers",
            Base::Design,
            Scope::Component("OpticalPanel"),
            NONE,
            optical_rock_layers,
        ),
        state(
            "Tier table, Add Culet Facets window",
            Base::Design,
            Scope::Component("TierBuilderPanel"),
            NONE,
            |a| builder_window(a, "Add Culet Facets"),
        ),
        state(
            "Tier table, Add Break Facets window",
            Base::Design,
            Scope::Component("TierBuilderPanel"),
            NONE,
            |a| builder_window(a, "Add Break Facets"),
        ),
    ]
}
