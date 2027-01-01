//! States of the click-through passes for the popups, menus and folds of the Design place.
//!
//! The picture toolbar's View menu on a narrow picture, its eight camera buttons on a wide one and
//! its Export menu, the gestures card, the figures card (folded, with Contrast and the Zones
//! (ASET-style) block, in the Simple interface and with its "How the Figures Are Measured"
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
    super::{Piece, existing_install},
    common,
    overlay_states::{
        Base, NONE, Scope, State, deny, design_tab, edit_tab, fold_panel, list_of, press_until,
        seen, shows, simple_interface, state, text_mark, to_mark, wait_solved,
    },
    state_pieces, states_simple_trims,
};
use crate::support::{
    Ctx, HarnessApp,
    app::pump,
    smoke::{DenyMatch, DenyRule},
};
use pleochroma_cut::{
    SolidPreviewModel, ViewportModel, harness_routes::control::Control, harness_support,
};
use slint::ComponentHandle;
use uiprobe::AccessibleRole;

mod panels;
use panels::{panel_states, stone_states};

mod status;

mod view_only;
use view_only::view_only_states;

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
    all.extend(status::pieces());
    all.push(view_only::no_reason_piece());
    all.push(Piece::new(
        "coverage_simple_trims",
        existing_install,
        states_simple_trims::simple_trims,
    ));
    all.push(Piece::new(
        "coverage_message_dismissed",
        existing_install,
        message_dismissed,
    ));
    all
}

/// The message toast's close button hides it.
fn message_dismissed(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    harness_support::raise_message(&ui, "info", "A note from the harness.");
    pump(200);
    let dismissed = press_until(
        ctx.app,
        Control::named("Dismiss this message"),
        "the message is hidden",
        || !ui.get_toast_visible(),
    );
    if let Err(why) = dismissed {
        ctx.expect(false, "message-dismissed", why);
    }
    ctx.check_health("message dismissed");
}

/// A window narrower than both toolbar thresholds (900 px for the Show overlays, 1040 px of picture
/// for the camera buttons), as tall as the passes' other states.
const NARROW: (u32, u32) = (860, 3200);

/// A window wide enough that the picture, with the side panel folded to its rail, passes 1040 px:
/// the camera buttons show one by one.
const WIDE: (u32, u32) = (2400, 3200);

/// The Export menu's cutting sheet row asks for a file; `coverage_export_toolbar_menu` answers it.
const DENY_SHEET: &[DenyRule] = &[deny(
    DenyMatch::Contains,
    "cutting sheet",
    "opens a file dialog (driven by coverage_export_toolbar_menu)",
)];

/// Narrows the main window (the layout re-flows at once).
fn narrow(a: &HarnessApp) {
    a.set_size(NARROW.0, NARROW.1);
    pump(300);
}

const DARK_SPLIT: &str = "Dark = Leak 9 % + Lost 12 %";
/// Two rows of the Export menu.
const RENDER_JOBS_ROW: Control<'_> =
    Control::named("Render Jobs...").inside_component("ExportMenu");
const CUTTING_SHEET_ROW: Control<'_> =
    Control::named("Cutting Sheet (PDF)...").inside_component("ExportMenu");

/// The picture toolbar's Export button, which opens the Export menu with its Render Jobs row.
fn open_export_menu(a: &HarnessApp) -> Result<(), String> {
    press_until(
        a,
        Control::named("Export"),
        "the Export menu is open",
        || shows(a, RENDER_JOBS_ROW),
    )
}

/// The Design place with the picture in view mode `mode` (1 Path-Traced, 4 Ray-Traced), once the
/// design's own solve is over.
fn traced_view(a: &HarnessApp, mode: i32) -> Result<(), String> {
    design_tab(a);
    wait_solved(a)?;
    a.set_size(WIDE.0, WIDE.1);
    let preview = a.ui().global::<SolidPreviewModel>();
    if preview.get_view_mode() != mode {
        preview.set_view_mode(mode);
        preview.invoke_view_mode_changed(mode);
    }
    pump(400);
    common::require(
        preview.get_view_mode() == mode,
        "the requested traced view did not stay selected",
    )
}

/// The Design place in Path-Traced view over a library design (the face-up figures card is the
/// library design's) with the figures a finished render pushes: Contrast, the four zone shares and
/// the line that splits Dark. The figures are written, so they count as synthetic.
fn measured_figures(a: &HarnessApp) -> Result<(), String> {
    traced_view(a, 1)?;
    open_live_card(a)?;
    crate::support::effects::synthetic("figures of a finished render");
    let viewport = a.ui().global::<ViewportModel>();
    viewport.set_figures_measured(true);
    viewport.set_figures_fire_measured(true);
    viewport.set_figures_scintillation_measured(true);
    viewport.set_brilliance_pct(62.0);
    viewport.set_fire_index(0.42);
    viewport.set_scintillation_pct(61.0);
    viewport.set_windowing_pct(9.0);
    viewport.set_extinction_pct(29.0);
    viewport.set_contrast(27.3);
    viewport.set_aset_shares(list_of(vec![44.0, 19.0, 16.0, 21.0]));
    viewport.set_aset_split_text(DARK_SPLIT.into());
    pump(300);
    Ok(())
}

const fn live_card_control(label: &str) -> Control<'_> {
    Control::named(label).inside_component("LiveFigures")
}

fn open_live_card(a: &HarnessApp) -> Result<(), String> {
    design_tab(a);
    common::library_view(a.ui())?;
    let viewport = a.ui().global::<ViewportModel>();
    common::require(
        viewport.get_view_owner() == 2 && viewport.get_view_only(),
        "the library row is not held on the picture",
    )?;
    let fold = live_card_control("Fold Figures");
    let show = live_card_control("Show Figures");
    if shows(a, show) {
        press_until(a, show, "the held library row's figures unfold", || {
            shows(a, fold) && !shows(a, show)
        })?;
    }
    seen(a, fold)
}

// ---------------------------------------------------------------------------------------------
// The picture
// ---------------------------------------------------------------------------------------------

/// Every state of the picture: the toolbar and its menus, the figures card, the banner and the
/// status pill.
fn picture_states() -> Vec<State> {
    let mut all = toolbar_states();
    all.extend(figures_states());
    all
}

/// The View and Export menus, the narrow and wide toolbars and the gestures card.
fn toolbar_states() -> Vec<State> {
    let mut states = toolbar_menu_states();
    states.extend(toolbar_width_and_gesture_states());
    states
}

/// The menus of [`toolbar_states`].
fn toolbar_menu_states() -> Vec<State> {
    vec![
        state(
            // Below 1040 px of picture the camera buttons fold into the View menu: the eight
            // poses (Reset Camera, Front, Top, Bottom, Left, Right, Fit, Turn 90 degrees);
            // Tilt Curve and Diagnostics lose their texts.
            "Design, narrow, View menu",
            Base::Design,
            Scope::Popup("ViewMenu"),
            NONE,
            |a| {
                let turn = Control::named("Turn 90\u{b0}").inside_component("ViewMenu");
                to_mark(a, turn, |a| {
                    design_tab(a);
                    wait_solved(a)?;
                    narrow(a);
                    press_until(a, Control::named("View"), "the View menu is open", || {
                        shows(a, turn)
                    })
                })
            },
        ),
        state(
            // Below 900 px the overlay toggles fold into the Show menu; its entries keep the
            // labels of the toggles.
            "Design, narrow, Show menu",
            Base::Design,
            Scope::Popup("ShowMenu"),
            NONE,
            |a| {
                let item = Control::component("ShowMenu");
                to_mark(a, item, |a| {
                    design_tab(a);
                    wait_solved(a)?;
                    narrow(a);
                    press_until(
                        a,
                        Control::named("Show Overlays"),
                        "the Show menu is open",
                        || shows(a, item),
                    )
                })
            },
        ),
        state(
            // The Export button opens the menu: Picture, Tilt Video, Cutting Sheet (PDF) and
            // Render Jobs. The sheet row asks for a file, which `coverage_export_toolbar_menu`
            // answers.
            "Design, Export menu",
            Base::Design,
            Scope::Popup("ExportMenu"),
            DENY_SHEET,
            |a| {
                to_mark(a, RENDER_JOBS_ROW, |a| {
                    edit_tab(a);
                    wait_solved(a)?;
                    open_export_menu(a)
                })
            },
        ),
        state(
            // With nothing of the editor's design on the picture the sheet row is disabled.
            "Design, Export menu, library design",
            Base::Library,
            Scope::Popup("ExportMenu"),
            DENY_SHEET,
            |a| {
                to_mark(a, RENDER_JOBS_ROW, |a| {
                    common::library_view(a.ui())?;
                    open_export_menu(a)
                })?;
                common::require(
                    !shows(a, CUTTING_SHEET_ROW),
                    "the cutting sheet row is enabled for a library design",
                )
            },
        ),
    ]
}

/// The narrow and wide toolbars and the gestures card of [`toolbar_states`].
fn toolbar_width_and_gesture_states() -> Vec<State> {
    vec![
        state(
            "Design, narrow toolbar",
            Base::Design,
            Scope::Component("GemViewportToolbarActions"),
            NONE,
            |a| {
                traced_view(a, 1)?;
                narrow(a);
                seen(a, Control::named("View"))
            },
        ),
        state(
            // The picture passes 1040 px with the side panel folded to its rail: the eight camera
            // buttons, Tilt Curve and Diagnostics with their texts.
            "Design, wide toolbar, eight camera buttons",
            Base::Design,
            Scope::Component("GemViewportToolbarActions"),
            NONE,
            |a| {
                traced_view(a, 1)?;
                fold_panel(a);
                a.set_size(WIDE.0, WIDE.1);
                pump(300);
                seen(a, Control::named("Reset Camera"))?;
                common::require(
                    !shows(a, Control::named("View")),
                    "the camera buttons are still folded into View",
                )
            },
        ),
        state(
            // The card opens by itself while the gestures were never seen; the state makes sure
            // it is open, whatever the saved flag says.
            "Design, gestures card",
            Base::Design,
            Scope::Component("GesturesButton"),
            NONE,
            |a| {
                design_tab(a);
                wait_solved(a)?;
                open_gestures(a)
            },
        ),
        state(
            // A traced picture: the card gains "Right drag: Move the light".
            "Design, gestures card, traced picture",
            Base::Design,
            Scope::Component("GesturesButton"),
            NONE,
            |a| {
                traced_view(a, 1)?;
                open_gestures(a)?;
                seen(a, text_mark("Move the light"))
            },
        ),
    ]
}

/// The gestures card, which may be open from the start.
fn open_gestures(a: &HarnessApp) -> Result<(), String> {
    let got_it = Control::named("Got It");
    if !shows(a, got_it) {
        press_until(
            a,
            Control::named("Gestures"),
            "the gestures card is open",
            || shows(a, got_it),
        )?;
    }
    seen(a, got_it)
}

/// The figures card: folded, with Contrast and zones, its popover and the Simple interface.
fn figures_states() -> Vec<State> {
    vec![
        state(
            // "Fold Figures" folds the FACE-UP card to one line (ViewportModel.figures_folded_set);
            // the pass then presses its "Show Figures".
            "Design, figures card folded",
            Base::Library,
            Scope::Component("LiveFigures"),
            NONE,
            |a| {
                open_live_card(a)?;
                to_mark(a, live_card_control("Show Figures"), |a| {
                    let viewport = a.ui().global::<ViewportModel>();
                    press_until(
                        a,
                        live_card_control("Fold Figures"),
                        "the held library row's figures card is folded",
                        || {
                            viewport.get_figures_folded()
                                && shows(a, live_card_control("Show Figures"))
                        },
                    )
                })
            },
        ),
        state(
            // The card with its Contrast row and Zones (ASET-style) block (Advanced interface): the
            // pass presses the card (Copy the Figures), the ? button and Fold Figures.
            "Design, figures card with Contrast and zones",
            Base::Library,
            Scope::Component("LiveFigures"),
            NONE,
            |a| {
                to_mark(
                    a,
                    text_mark(DARK_SPLIT).inside_component("LiveFigures"),
                    measured_figures,
                )?;
                seen(
                    a,
                    Control::named("Contrast 27")
                        .role(AccessibleRole::Text)
                        .inside_component("LiveFigures"),
                )
            },
        ),
        state(
            // The ? button opens the popover over the viewport; its link opens the manual.
            "Design, figures popover open",
            Base::Library,
            Scope::Component("FiguresHelp"),
            NONE,
            |a| {
                measured_figures(a)?;
                let viewport = a.ui().global::<ViewportModel>();
                let link = Control::named("Open in the Manual").inside_component("FiguresHelp");
                let help = live_card_control("How these figures are measured");
                let open = || {
                    press_until(a, help, "the live figures explanation is open", || {
                        viewport.get_figures_help_open() && shows(a, link)
                    })
                };
                open()?;
                press_until(
                    a,
                    Control::named("Close").inside_component("FiguresHelp"),
                    "the live figures explanation closes",
                    || !viewport.get_figures_help_open() && !shows(a, link),
                )?;
                open()
            },
        ),
        state(
            // Contrast stays, the zones block goes.
            "Design, figures card, Simple interface",
            Base::Library,
            Scope::Component("LiveFigures"),
            NONE,
            |a| {
                measured_figures(a)?;
                simple_interface(a)?;
                open_live_card(a)?;
                let contrast = Control::named("Contrast 27")
                    .role(AccessibleRole::Text)
                    .inside_component("LiveFigures");
                seen(a, contrast)?;
                common::require(
                    a.ui()
                        .global::<pleochroma_cut::PreferencesModel>()
                        .get_simple_mode()
                        && !shows(a, text_mark(DARK_SPLIT).inside_component("LiveFigures")),
                    "the Simple interface still shows the advanced zones line",
                )
            },
        ),
    ]
}

// ---------------------------------------------------------------------------------------------
// The editor's toolbars and menus
// ---------------------------------------------------------------------------------------------

/// Presses `opener` on the settled Design place; `mark` is on screen afterwards.
fn menu_on_design(a: &HarnessApp, opener: &str, mark: &str) -> Result<(), String> {
    let mark = Control::named(mark);
    to_mark(a, mark, |a| {
        edit_tab(a);
        wait_solved(a)?;
        press_until(a, Control::named(opener), "the menu is open", || {
            shows(a, mark)
        })
    })
}

fn auto_solve_menu(a: &HarnessApp) -> Result<(), String> {
    edit_tab(a);
    wait_solved(a)?;
    let editor = a.ui().global::<pleochroma_cut::EditorModel>();
    let original = editor.get_auto_solve_budget_ms();
    let options = [
        (0, "Auto-Solve Off"),
        (150, "Auto-Solve 150 ms"),
        (300, "Auto-Solve 300 ms"),
        (1000, "Auto-Solve 1 s"),
        (3000, "Auto-Solve 3 s"),
    ];
    let choose = |budget, label| {
        let item = Control::named(label);
        press_until(
            a,
            Control::named("Auto-Solve"),
            "the Auto-Solve choices are open",
            || shows(a, item),
        )?;
        press_until(
            a,
            item,
            "the Auto-Solve budget follows the chosen entry",
            || !shows(a, item) && editor.get_auto_solve_budget_ms() == budget,
        )
    };
    for (budget, label) in options {
        if editor.get_auto_solve_budget_ms() != budget {
            choose(budget, label)?;
        }
    }
    let (_, original_label) = options
        .into_iter()
        .find(|&(budget, _)| budget == original)
        .ok_or("the initial Auto-Solve budget is not offered by the menu")?;
    if editor.get_auto_solve_budget_ms() != original {
        choose(original, original_label)?;
    }
    menu_on_design(a, "Auto-Solve", "Auto-Solve 1 s")
}

fn design_checks(a: &HarnessApp) -> Result<(), String> {
    use slint::Model;
    let ui = a.ui();
    edit_tab(a);
    wait_solved(a)?;
    let editor = ui.global::<pleochroma_cut::EditorModel>();
    let table = editor
        .get_tiers()
        .iter()
        .find(|row| row.name == "Table")
        .ok_or("the template does not have a Table to remove")?;
    editor.invoke_remove_tier(table.index);
    let verdict = ui.global::<pleochroma_cut::VerdictModel>();
    let chip = Control::named("Design Checks");
    if !shows(a, chip) && shows(a, Control::named("Solve")) {
        let before = harness_support::solve_generation();
        press_until(
            a,
            Control::named("Solve"),
            "the stone without a table solves",
            || harness_support::solve_generation() > before && !editor.get_solve_running(),
        )?;
    }
    crate::support::reach(
        "the missing table produces a verdict and the Design Checks chip",
        std::time::Duration::from_secs(30),
        || {
            !verdict.get_stale()
                && !verdict.get_busy()
                && verdict.get_level() >= 1
                && verdict
                    .get_reasons()
                    .iter()
                    .any(|reason| reason.fix_label == "Add a Table")
                && shows(a, chip)
        },
    )?;
    menu_on_design(a, "Design Checks", "Close the Verdict")
}

fn edit_states() -> Vec<State> {
    vec![
        state(
            "Design place, narrow toolbar",
            Base::Design,
            Scope::Component("SolidViewportToolbar"),
            NONE,
            |a| {
                edit_tab(a);
                wait_solved(a)?;
                narrow(a);
                seen(a, Control::named("Show Overlays"))
            },
        ),
        state(
            // The chevron of the Solve split button: the Auto-Solve times and Cancel Solve.
            "Design place, Solve chevron menu",
            Base::Design,
            Scope::Menu("Auto-Solve Menu"),
            NONE,
            auto_solve_menu,
        ),
        state(
            // Set as Baseline and Compare are items of the Baseline menu.
            "Design place, Baseline menu",
            Base::Design,
            Scope::Menu("Baseline Menu"),
            NONE,
            |a| menu_on_design(a, "Baseline", "Set as Baseline"),
        ),
        state(
            // The header's "..." menu: Build This Design, Edit Metadata, Export as Gem Cut Studio
            // File, Delete This Design. The header shows its actions only for a selected library
            // design (`detail.title`), so the base is the library, not a template design. The
            // menu is a popup: the scope names no component, so the pass takes the controls the
            // opener added (the question behind Delete and a design with a web page are states
            // of `reach_presses.rs`).
            "Header, Design Actions Menu",
            Base::Library,
            Scope::Popup("DesignActionsMenuPopup"),
            NONE,
            |a| {
                let export = Control::named("Export Gem Cut Studio File");
                to_mark(a, export, super::reach_presses::open_design_actions)
            },
        ),
        state(
            // The "Design Checks" chip of the command bar opens the verdict popover.
            "Design place, Design Checks chip",
            Base::Design,
            Scope::Popup("VerdictPopover"),
            NONE,
            design_checks,
        ),
    ]
}
