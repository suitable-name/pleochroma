//! States of the click-through passes for the popups, menus and folds of the Design place.
//!
//! The picture toolbar's View menu on a narrow picture, its eight camera buttons on a wide one and
//! its Export menu, the gestures card, the figures card (folded, with Contrast and the Zones
//! (ASET-style) block, in the Simple interface and with its "How the Face-Up Figures Are Measured"
//! popover open), the problem banner and the render's status pill held by a running action; the
//! Tiers tab of a library design held view-only, with the reason line and its buttons; the
//! viewport's Show Overlays menu below 900 px; the command bar's Solve chevron, Baseline menu and
//! the header's Design Actions Menu; the Design Checks chip; the Stone tab's Material Menu and RI
//! override; the Lighting tab's rig gallery and HDR map row; the Render tab's folding cards; the
//! Stone and Lighting tabs in the Simple interface.
//!
//! Proves: in each state every enabled button, chip, segment and field of the scope is pressed
//! once and every field touched (the engine of `overlays.rs`), after the state's `open` function
//! reached the page the way a user does: the opener (a chip, a menu button, a fold header) is
//! pressed first, because the content of a popup or a closed fold exists only after that.
//!
//! The width states set the window narrower or wider than the thresholds of the toolbars (the
//! toolbar folds its overlay toggles into "Show Overlays" below 900 px and its camera buttons into
//! "View" below 1040 px of picture). Nothing to open for the toolbar's wide overlay toggles:
//! `states_axis.rs` and `states_physics.rs` pass over them.

use super::{
    super::{Piece, dialogs, existing_install},
    overlay_states::{
        Base, NONE, State, deny, design_tab, edit_tab, fold_panel, parameters,
        parameters_stone_open, press,
    },
    state_pieces,
    states_reach::scroll_scope,
};
use crate::support::{
    Ctx, HarnessApp,
    app::{pump, wait_until},
    smoke::{DenyMatch, DenyRule},
};
use pleochroma_cut::{
    EditorModel, LibraryModel, ParametersModel, PreferencesModel, RenderJobsModel, SettingsModel,
    SolidPreviewModel, ViewportModel,
};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::time::Duration;

/// The pieces of this file: one `overlay:popups-*:<state>` piece per state.
pub fn pieces() -> Vec<Piece> {
    let groups: [super::StateGroup; 5] = [
        ("popups-design", picture_states),
        ("popups-view-only", view_only_states),
        ("popups-edit", edit_states),
        ("popups-stone", stone_states),
        ("popups-panels", panel_states),
    ];
    let mut all = Vec::new();
    for (group, states) in groups {
        all.extend(state_pieces(group, existing_install, states));
    }
    all.push(Piece::new(
        "coverage_simple_trims",
        existing_install,
        simple_trims,
    ));
    all
}

/// A window narrower than both toolbar thresholds (900 px for the Show overlays, 1040 px of picture
/// for the camera buttons), as tall as the passes' other states.
const NARROW: (u32, u32) = (860, 3200);

/// A window wide enough that the picture, with the side panel folded to its rail, passes 1040 px:
/// the camera buttons show one by one.
const WIDE: (u32, u32) = (2400, 3200);

/// Recompute is a Solve or a Deep Solve: a long job the passes leave alone.
const DENY_RECOMPUTE: &[DenyRule] = &[deny(
    DenyMatch::Contains,
    "recompute",
    "long job: Recompute starts a solve or an Optimize search",
)];

/// The Export menu's cutting sheet row asks for a file; `coverage_export_toolbar_menu` answers it.
const DENY_SHEET: &[DenyRule] = &[deny(
    DenyMatch::Contains,
    "cutting sheet",
    "opens a file dialog (driven by coverage_export_toolbar_menu)",
)];

/// Waits (real time, up to 8 s) until no solve runs, so a late refresh does not overwrite what a
/// state sets afterwards.
fn settle(a: &HarnessApp) {
    let editor = a.ui().global::<EditorModel>();
    let _ = wait_until(Duration::from_secs(8), || !editor.get_solve_running());
    pump(400);
}

/// Narrows the main window (the layout re-flows at once).
fn narrow(a: &HarnessApp) {
    a.set_size(NARROW.0, NARROW.1);
    pump(300);
}

/// Presses the picture toolbar's Export button, which opens the Export menu.
fn open_export_menu(a: &HarnessApp) {
    if !(press(a, "Export", Some("ExportButton")) || press(a, "Export", None)) {
        println!("states_popups: the Export button was not pressed");
    }
    pump(250);
}

/// The picture shows a library design: view-only, as the picture of a row that was not opened for
/// editing (`ViewportModel.view_owner` 2). Rust sets the owner when a row's planes land, which the
/// passes never wait for, so it is set here; the editor's design stays open behind it.
fn library_view(a: &HarnessApp) {
    let viewport = a.ui().global::<ViewportModel>();
    viewport.set_view_owner(2);
    viewport.set_shows_editor_design(false);
    pump(300);
}

/// The Design place with the picture in view mode `mode` (1 Path-Traced, 4 Ray-Traced), once the
/// design's own solve is over.
fn traced_view(a: &HarnessApp, mode: i32) {
    design_tab(a);
    settle(a);
    a.ui().global::<SolidPreviewModel>().set_view_mode(mode);
    pump(400);
}

/// The Design place in Path-Traced view over a library design (the face-up figures card is the
/// library design's) with the figures a finished render pushes: Contrast, the four zone shares and
/// the line that splits Dark.
fn measured_figures(a: &HarnessApp) {
    traced_view(a, 1);
    library_view(a);
    let viewport = a.ui().global::<ViewportModel>();
    viewport.set_brilliance_pct(62.0);
    viewport.set_fire_index(0.42);
    viewport.set_scintillation_pct(61.0);
    viewport.set_windowing_pct(9.0);
    viewport.set_extinction_pct(29.0);
    viewport.set_contrast(27.3);
    viewport.set_aset_shares(ModelRc::new(VecModel::from(vec![44.0, 19.0, 16.0, 21.0])));
    viewport.set_aset_split_text("Dark = Leak 9 % + Lost 12 %".into());
    pump(300);
}

/// The picture held still by a running action: the render's status pill reads `reason` in view
/// mode `mode`.
fn held_pill(a: &HarnessApp, mode: i32, reason: &str) {
    traced_view(a, mode);
    a.ui()
        .global::<ViewportModel>()
        .set_render_hold_reason(reason.into());
    pump(300);
}

// ---------------------------------------------------------------------------------------------
// The picture
// ---------------------------------------------------------------------------------------------

#[expect(
    clippy::too_many_lines,
    reason = "one table of states: each entry is a name, a scope and the steps that open it"
)]
fn picture_states() -> Vec<State> {
    vec![
        State {
            // Below 1040 px of picture the camera buttons fold into the View menu: the eight
            // poses (Reset Camera, Front, Top, Bottom, Left, Right, Fit, Turn 90 degrees);
            // Tilt Curve and Diagnostics lose their texts.
            name: "Design, narrow, View menu",
            base: Base::Design,
            scope: Some("ViewMenu"),
            deny: NONE,
            open: |a| {
                design_tab(a);
                settle(a);
                narrow(a);
                if !press(a, "View", None) {
                    println!("states_popups: the View button was not pressed");
                }
                pump(250);
            },
        },
        State {
            // The Export button opens the menu: Picture, Tilt Video, Cutting Sheet (PDF) and
            // Render Jobs. The sheet row asks for a file, which `coverage_export_toolbar_menu`
            // answers.
            name: "Design, Export menu",
            base: Base::Design,
            scope: Some("ExportMenu"),
            deny: DENY_SHEET,
            open: |a| {
                edit_tab(a);
                settle(a);
                open_export_menu(a);
            },
        },
        State {
            // With nothing of the editor's design on the picture the sheet row is disabled.
            name: "Design, Export menu, library design",
            base: Base::Design,
            scope: Some("ExportMenu"),
            deny: DENY_SHEET,
            open: |a| {
                design_tab(a);
                settle(a);
                library_view(a);
                open_export_menu(a);
            },
        },
        State {
            name: "Design, narrow toolbar",
            base: Base::Design,
            scope: Some("GemViewportToolbarActions"),
            deny: NONE,
            open: |a| {
                traced_view(a, 1);
                narrow(a);
            },
        },
        State {
            // The picture passes 1040 px with the side panel folded to its rail: the eight camera
            // buttons, Tilt Curve and Diagnostics with their texts.
            name: "Design, wide toolbar, eight camera buttons",
            base: Base::Design,
            scope: Some("GemViewportToolbarActions"),
            deny: NONE,
            open: |a| {
                traced_view(a, 1);
                fold_panel(a);
                a.set_size(WIDE.0, WIDE.1);
                pump(300);
            },
        },
        State {
            // The card opens by itself while the gestures were never seen; the state makes sure
            // it is open, whatever the saved flag says.
            name: "Design, gestures card",
            base: Base::Design,
            scope: Some("GesturesButton"),
            deny: NONE,
            open: |a| {
                design_tab(a);
                settle(a);
                if !a.main_view().has("Mouse gestures") && !press(a, "Gestures", None) {
                    println!("states_popups: the gestures button was not pressed");
                }
                pump(250);
            },
        },
        State {
            // A traced picture: the card gains "Right drag: Move the light".
            name: "Design, gestures card, traced picture",
            base: Base::Design,
            scope: Some("GesturesButton"),
            deny: NONE,
            open: |a| {
                traced_view(a, 1);
                if !a.main_view().has("Mouse gestures") && !press(a, "Gestures", None) {
                    println!("states_popups: the gestures button was not pressed");
                }
                pump(250);
            },
        },
        State {
            // "Fold Figures" folds the FACE-UP card to one line (ViewportModel.figures_folded_set);
            // the pass then presses its "Show Figures".
            name: "Design, figures card folded",
            base: Base::Design,
            scope: Some("LiveFigures"),
            deny: NONE,
            open: |a| {
                design_tab(a);
                settle(a);
                library_view(a);
                if !press(a, "Fold Figures", None) {
                    println!("states_popups: the Fold Figures button was not pressed");
                }
                pump(250);
            },
        },
        State {
            // The card with its Contrast row and Zones (ASET-style) block (Advanced interface): the
            // pass presses the card (Copy the Face-Up Figures), the ? button and Fold Figures.
            name: "Design, figures card with Contrast and zones",
            base: Base::Design,
            scope: Some("LiveFigures"),
            deny: NONE,
            open: measured_figures,
        },
        State {
            // The ? button opens the popover over the viewport; its link opens the manual.
            name: "Design, figures popover open",
            base: Base::Design,
            scope: None,
            deny: NONE,
            open: |a| {
                measured_figures(a);
                if !press(a, "How these figures are measured", None) {
                    println!("states_popups: the figures ? button was not pressed");
                    a.ui().global::<ViewportModel>().set_figures_help_open(true);
                }
                pump(300);
            },
        },
        State {
            // Contrast stays, the zones block goes.
            name: "Design, figures card, Simple interface",
            base: Base::Design,
            scope: Some("LiveFigures"),
            deny: NONE,
            open: |a| {
                measured_figures(a);
                let prefs = a.ui().global::<PreferencesModel>();
                prefs.set_simple_mode(true);
                prefs.invoke_simple_mode_changed(true);
                pump(300);
            },
        },
        State {
            // The picture is older than the edit: the banner says so and holds Recompute.
            name: "Design, problem banner, stale picture and graphics status",
            base: Base::Design,
            scope: Some("ProblemBanner"),
            deny: DENY_RECOMPUTE,
            open: |a| {
                traced_view(a, 1);
                let viewport = a.ui().global::<ViewportModel>();
                viewport.set_trace_stale(true);
                viewport.set_gpu_status_text("Reacquiring the graphics card".into());
                pump(300);
            },
        },
        State {
            // Optimize holds the render still: the pill is amber, reads the reason and its pause
            // button is disabled (`ViewportModel.render_hold_reason`).
            name: "Design, status pill held by Optimize",
            base: Base::Design,
            scope: Some("StatusPill"),
            deny: NONE,
            open: |a| held_pill(a, 1, "Paused while Optimize runs"),
        },
        State {
            // A Ray-Traced picture has no pause button; the hold still shows in the pill.
            name: "Design, Ray-Traced status pill held by Deep Solve",
            base: Base::Design,
            scope: Some("StatusPill"),
            deny: NONE,
            open: |a| held_pill(a, 4, "Paused while Deep Solve runs"),
        },
        State {
            name: "Design, status pill held by the Angle Sweep",
            base: Base::Design,
            scope: Some("StatusPill"),
            deny: NONE,
            open: |a| held_pill(a, 1, "Paused while the Angle Sweep runs"),
        },
    ]
}

// ---------------------------------------------------------------------------------------------
// A library design held view-only
// ---------------------------------------------------------------------------------------------

/// Another library row is clicked while the open design is `unsaved` (one edit made) or an action
/// runs (`running`): the click is held back (`ViewportModel.view_only_reason` 1 or 2) and the row's
/// design shows on the picture, view-only. The route is the app's own: the selection, the 250 ms
/// rest, `open_selection_if_safe`. A state the route did not reach is written to the properties.
fn held_row(a: &HarnessApp, reason: i32) {
    design_tab(a);
    settle(a);
    let ui = a.ui();
    let editor = ui.global::<EditorModel>();
    let viewport = ui.global::<ViewportModel>();
    let library = ui.global::<LibraryModel>();
    if reason == 1 {
        if !dialogs::nudge_first_tier(ui) {
            println!("states_popups: tier 0 could not be edited");
        }
    } else {
        editor.set_optimize_running(true);
    }
    match library.get_diagram_list().row_data(1) {
        Some(row) => library.invoke_select_diagram(row.id),
        None => println!("states_popups: the library lists no second design"),
    }
    let held = wait_until(Duration::from_secs(10), || {
        viewport.get_view_only_reason() == reason && viewport.get_view_owner() == 2
    });
    if !held {
        println!("states_popups: the click was not held back; the properties are written");
        viewport.set_view_only_reason(reason);
        viewport.set_view_owner(2);
        viewport.set_shows_editor_design(false);
    }
    pump(300);
}

/// The Tiers tab of a library design that is not the editor's: the steps as a read-only list, and
/// the line that says why the design was not opened, with its buttons.
fn view_only_states() -> Vec<State> {
    vec![
        State {
            // "Back to <name>" shows the open design again; "Edit This Design" is Load Selected,
            // which asks what to do with the unsaved changes.
            name: "Side panel: Tiers, library design held for unsaved changes",
            base: Base::Library,
            scope: Some("LibraryTiersView"),
            deny: NONE,
            open: |a| held_row(a, 1),
        },
        State {
            // Only "Back to <name>".
            name: "Side panel: Tiers, library design held while an action runs",
            base: Base::Library,
            scope: Some("LibraryTiersView"),
            deny: NONE,
            open: |a| held_row(a, 2),
        },
        State {
            // The loader's sentence for a design that cannot be opened, and "Back to <name>"
            // while a design is open.
            name: "Side panel: Tiers, library design that cannot be opened",
            base: Base::Library,
            scope: Some("LibraryTiersView"),
            deny: NONE,
            open: |a| {
                design_tab(a);
                settle(a);
                library_view(a);
                let viewport = a.ui().global::<ViewportModel>();
                viewport.set_view_only_text("This design file could not be read.".into());
                viewport.set_view_only_reason(3);
                pump(300);
            },
        },
        State {
            // A render job's view: its title and "Back to my view".
            name: "Side panel: Tiers, render job's view",
            base: Base::Library,
            scope: Some("LibraryTiersView"),
            deny: NONE,
            open: |a| {
                design_tab(a);
                settle(a);
                let jobs = a.ui().global::<RenderJobsModel>();
                jobs.set_job_view_title("Showing the view of job 1".into());
                jobs.set_job_view_id(1);
                let viewport = a.ui().global::<ViewportModel>();
                viewport.set_view_owner(3);
                viewport.set_shows_editor_design(false);
                viewport.set_view_only_reason(4);
                pump(300);
            },
        },
        State {
            // No reason: a row that was only looked at, the list alone.
            name: "Side panel: Tiers, library design without a reason line",
            base: Base::Library,
            scope: Some("LibraryTiersView"),
            deny: NONE,
            open: |a| {
                design_tab(a);
                settle(a);
                library_view(a);
            },
        },
    ]
}

// ---------------------------------------------------------------------------------------------
// The editor's toolbars and menus
// ---------------------------------------------------------------------------------------------

fn edit_states() -> Vec<State> {
    vec![
        State {
            // Below 900 px the overlay toggles fold into the "Show Overlays" menu; its items keep
            // the labels of the toggles.
            name: "Design place, narrow, Show Overlays menu",
            base: Base::Design,
            scope: Some("SolidViewportToolbar"),
            deny: NONE,
            open: |a| {
                edit_tab(a);
                settle(a);
                narrow(a);
                if !press(a, "Show Overlays", None) {
                    println!("states_popups: the Show Overlays button was not pressed");
                }
                pump(250);
            },
        },
        State {
            name: "Design place, narrow toolbar",
            base: Base::Design,
            scope: Some("SolidViewportToolbar"),
            deny: NONE,
            open: |a| {
                edit_tab(a);
                settle(a);
                narrow(a);
            },
        },
        State {
            // The chevron of the Solve split button: the Auto-Solve times and Abandon Solve.
            name: "Design place, Solve chevron menu",
            base: Base::Design,
            scope: None,
            deny: NONE,
            open: |a| {
                edit_tab(a);
                settle(a);
                if !press(a, "Auto-Solve", None) {
                    println!("states_popups: the Auto-Solve chevron was not pressed");
                }
                pump(250);
            },
        },
        State {
            // Set Baseline and Compare are items of the Baseline menu.
            name: "Design place, Baseline menu",
            base: Base::Design,
            scope: None,
            deny: NONE,
            open: |a| {
                edit_tab(a);
                settle(a);
                if !press(a, "Baseline", None) {
                    println!("states_popups: the Baseline button was not pressed");
                }
                pump(250);
            },
        },
        State {
            // The header's "..." menu: Build This Design, Edit Metadata, Export as Gem Cut Studio
            // File, Delete This Design. The header shows its actions only for a selected library
            // design (`detail.title`), so the base is the library, not a template design. The
            // menu is a popup: the scope names no component, so the pass takes the controls the
            // opener added (the question behind Delete and a design with a web page are states
            // of `reach_presses.rs`).
            name: "Header, Design Actions Menu",
            base: Base::Library,
            scope: Some("DesignActionsMenuPopup"),
            deny: NONE,
            open: super::reach_presses::open_design_actions,
        },
        State {
            // The "Design Checks" chip of the command bar opens the verdict popover.
            name: "Design place, Design Checks chip",
            base: Base::Design,
            scope: Some("VerdictPopover"),
            deny: NONE,
            open: |a| {
                edit_tab(a);
                settle(a);
                if !press(a, "Design Checks", None) {
                    println!("states_popups: the Design Checks chip was not pressed");
                }
                pump(300);
            },
        },
    ]
}

// ---------------------------------------------------------------------------------------------
// Stone tab
// ---------------------------------------------------------------------------------------------

fn stone_states() -> Vec<State> {
    vec![
        State {
            // The identity card's "..." menu: RI Override (Advanced), New/Edit Material...
            name: "Parameters: Stone, Material Menu",
            base: Base::Design,
            scope: Some("ParametersPanel"),
            deny: NONE,
            open: |a| {
                settle(a);
                parameters_stone_open(a);
                if !press(a, "Material Menu", None) {
                    println!("states_popups: the Material Menu button was not pressed");
                }
                pump(250);
            },
        },
        State {
            // The RI chip opens the override field (Advanced only).
            name: "Parameters: Stone, RI override",
            base: Base::Design,
            scope: Some("ParametersPanel"),
            deny: NONE,
            open: |a| {
                settle(a);
                parameters_stone_open(a);
                let label = format!(
                    "Effective Refractive Index {}",
                    a.ui().global::<EditorModel>().get_effective_ri_text()
                );
                if !press(a, &label, None) {
                    println!("states_popups: the RI chip {label:?} was not pressed");
                }
                pump(250);
            },
        },
        State {
            // "Preview As..." is Advanced only: the Simple Stone tab has the card without it.
            name: "Parameters: Stone, Simple interface",
            base: Base::Design,
            scope: Some("ParametersPanel"),
            deny: NONE,
            open: |a| {
                settle(a);
                simple_interface(a);
                parameters_stone_open(a);
            },
        },
    ]
}

/// Switches to the Simple interface the way the header's pill does.
fn simple_interface(a: &HarnessApp) {
    let prefs = a.ui().global::<PreferencesModel>();
    prefs.set_simple_mode(true);
    prefs.invoke_simple_mode_changed(true);
    pump(300);
}

// ---------------------------------------------------------------------------------------------
// Lighting and Render tabs
// ---------------------------------------------------------------------------------------------

fn panel_states() -> Vec<State> {
    vec![
        State {
            // "Change" on the rig card opens the gallery over the tab (its accessible name is
            // "Lighting Rig"): the rigs by group, the picture of each.
            name: "Parameters: Lighting, rig gallery",
            base: Base::Design,
            scope: Some("ParametersPanel"),
            deny: NONE,
            open: |a| {
                settle(a);
                parameters(a, 1);
                if !press(a, "Lighting Rig", None) {
                    println!("states_popups: the rig Change button was not pressed");
                }
                pump(250);
            },
        },
        State {
            // The Simple Lighting tab has neither the Viewer block (Surface Glare, Head Shadow)
            // nor the Tilt, Turn and Spin rows; Face the Camera and Product Shot stay.
            name: "Parameters: Lighting, Simple interface",
            base: Base::Design,
            scope: Some("ParametersPanel"),
            deny: NONE,
            open: |a| {
                settle(a);
                simple_interface(a);
                parameters(a, 1);
            },
        },
        State {
            // The Render tab's folding cards, opened: Compute, Ray-Traced View, Library Thumbnails
            // (Live View Details is open from the start).
            name: "Parameters: Render and Output, cards open",
            base: Base::Design,
            scope: Some("ParametersPanel"),
            deny: NONE,
            open: |a| {
                settle(a);
                parameters(a, 2);
                for card in ["Compute", "Ray-Traced View", "Library Thumbnails"] {
                    let _ = press(a, card, None);
                }
                pump(250);
            },
        },
        State {
            // The quality presets are tiles; Custom is what an edit of a detail marks.
            name: "Parameters: Render and Output, Custom preset",
            base: Base::Design,
            scope: Some("ParametersPanel"),
            deny: NONE,
            open: |a| {
                settle(a);
                parameters(a, 2);
                a.ui()
                    .global::<SettingsModel>()
                    .invoke_quality_preset_selected(3);
                pump(250);
            },
        },
        State {
            // The panel's folding cards are persisted; the state reads the bits the Stone tab
            // wrote last (a mounted tab shows its cards as saved).
            name: "Parameters: Stone, every card folded",
            base: Base::Design,
            scope: Some("ParametersPanel"),
            deny: NONE,
            open: |a| {
                settle(a);
                a.ui().global::<ParametersModel>().set_stone_folds(0);
                parameters(a, 2);
                parameters(a, 0);
                pump(250);
            },
        },
    ]
}

// ---------------------------------------------------------------------------------------------
// The Simple interface's trims
// ---------------------------------------------------------------------------------------------

/// Whether each of `labels` is enumerable somewhere on the Lighting tab showing now.
///
/// The tab is a long `ScrollView` and a control scrolled out of it is not enumerated, so the tab is
/// scrolled to its top and then down in steps, and the labels are looked up at every stop.
fn lighting_tab_shows(app: &HarnessApp, labels: &[&str]) -> Vec<bool> {
    let mut found = vec![false; labels.len()];
    scroll_scope(app, "ParametersPanel", 0.0, 100_000.0);
    for _ in 0..24 {
        for (hit, label) in found.iter_mut().zip(labels) {
            *hit = *hit || app.main_view().has(label);
        }
        if found.iter().all(|hit| *hit) {
            break;
        }
        scroll_scope(app, "ParametersPanel", 0.0, -250.0);
    }
    found
}

/// Unfolds the Lighting tab's Viewer card: the tab is scrolled until the card's header is on
/// screen, and the header is pressed. Returns whether a header was pressed (the Simple interface
/// has no such card).
///
/// The card starts folded while its two settings are at their defaults, and the sliders of a
/// folded card are not on screen.
fn unfold_viewer_card(app: &HarnessApp) -> bool {
    scroll_scope(app, "ParametersPanel", 0.0, 100_000.0);
    for _ in 0..24 {
        if press(app, "Viewer", None) {
            pump(250);
            return true;
        }
        scroll_scope(app, "ParametersPanel", 0.0, -250.0);
    }
    false
}

/// The controls Simple parks and the ones it keeps. The Viewer block of the Lighting tab (Surface
/// Glare, Head Shadow) and "Preview As..." on the Stone tab show in the Advanced interface and not
/// in the Simple one; the Lighting tab's "Face the Camera" and "Product Shot", the Diagnostics
/// toggle and the Ray view show in both. The interface is switched Advanced, Simple, Advanced, so
/// the controls are seen to leave and to come back.
///
/// Built from the labels of the controls; a renamed one is a finding that names it.
fn simple_trims(ctx: &mut Ctx<'_>) {
    if !dialogs::create_template_design(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let _ = wait_until(Duration::from_secs(10), || {
        !ui.global::<EditorModel>().get_solve_running()
    });
    // The picture in a traced mode, so the toolbar offers Diagnostics.
    design_tab(ctx.app);
    ui.global::<SolidPreviewModel>().set_view_mode(1);
    pump(400);
    let prefs = ui.global::<PreferencesModel>();
    for simple in [false, true, false] {
        prefs.set_simple_mode(simple);
        prefs.invoke_simple_mode_changed(simple);
        pump(300);
        let name = if simple { "Simple" } else { "Advanced" };
        // Parked in Simple: shown in Advanced only.
        parameters(ctx.app, 1);
        let viewer_labels = ["Surface Glare", "Head Shadow"];
        let mut viewer = lighting_tab_shows(ctx.app, &viewer_labels);
        // Not seen: the Viewer card may be folded (it is, at the default settings). Its header is
        // pressed only then, since a press on an open card would fold it.
        if viewer.contains(&false) && unfold_viewer_card(ctx.app) {
            viewer = lighting_tab_shows(ctx.app, &viewer_labels);
        }
        for (label, shown) in viewer_labels.into_iter().zip(viewer) {
            ctx.expect(
                shown != simple,
                "simple-trims",
                format!(
                    "the Lighting tab of the {name} interface {} {label:?}",
                    if shown { "shows" } else { "lacks" }
                ),
            );
        }
        parameters(ctx.app, 0);
        let preview = ctx.app.main_view().has("Preview as Another Material");
        ctx.expect(
            preview != simple,
            "simple-trims",
            format!(
                "the Stone tab of the {name} interface {} \"Preview As...\"",
                if preview { "shows" } else { "lacks" }
            ),
        );
        // Kept in both: the Lighting tab's pose buttons, Diagnostics and the Ray-Traced view.
        parameters(ctx.app, 1);
        let pose = lighting_tab_shows(ctx.app, &["Face the Camera", "Product Shot"]);
        for (label, shown) in ["Face the Camera", "Product Shot"].into_iter().zip(pose) {
            ctx.expect(
                shown,
                "simple-trims",
                format!("the {name} interface lacks {label:?}"),
            );
        }
        for label in ["Optical Diagnostics", "Ray-Traced"] {
            let shown = ctx.app.main_view().has(label);
            ctx.expect(
                shown,
                "simple-trims",
                format!("the {name} interface lacks {label:?}"),
            );
        }
        ctx.check_health(&format!("Simple trims, {name} interface"));
    }
}
