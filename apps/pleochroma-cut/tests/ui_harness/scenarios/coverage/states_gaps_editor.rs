//! Editor and viewport states that the other click-through states do not reach.
//!
//! They are the places segment's three pills, the editor's File menu, the Path-Traced picture with
//! its Optical Diagnostics button, metrics strip and panel, the figures card's Contrast cell
//! against the Baseline, the Tune tab's Jump to Best and Revert This Tier, the trial's Compare
//! to Current, the Export dialog's Ray-Traced Fire box, the Optimize comparison pane, the
//! Material Editor's Crystal Axis, Inclusion Families and Play-of-Color Size controls, and the
//! Stone tab's Silk Turn.
//!
//! Proves: in each state every enabled button, tab, check box and combo box of the scope is
//! pressed once and every field touched (the engine of `overlays.rs`), after the state's `open`
//! function reached the page the way a user does: model flags first, then opener or typing.
//!
//! Some controls exist only in some shapes:
//!
//! * the picture starts in Solid, and the Optical Diagnostics button, the metrics strip and the
//!   panel exist only in Path-Traced (`SolidPreviewModel.view_mode` 1);
//! * the File menu items are checked by what they change (`file_menu.rs`);
//! * the Tune tab's Jump to Best and Revert This Tier are enabled only for a tuned tier of
//!   a design that left its Baseline; the Material Editor's axis, family-direction and size
//!   controls exist only after their own switch is on; the Silk Turn slider exists after
//!   "Set Silk Turn".

use super::{
    super::{
        Piece,
        aset_figures::{
            BRILLIANCE_CELL, CONTRAST_CELL, baseline_cells, show_baseline_cells,
            wait_for_live_baseline,
        },
        dialogs, existing_install,
    },
    common::{design_with_axis, require},
    overlay_states::{
        Base, DENY_TUNE_PAIR, NONE, Scope, State, state, design_tab, edit_tab, inspector,
        parameters_stone_open, press_until, seen, shows, slider, to_mark, wait_solved,
    },
    overlays,
    state_pieces,
    states_dialogs::{material_open, saved_material},
};
use crate::support::{
    Ctx, HarnessApp,
    app::{pump, wait_until},
    driving,
    effects::Credit,
    reach,
    waits::WORKER,
};
use file_menu::file_menu_items;
use panes::pane_states;
use pleochroma_cut::{
    CompareModel, CrystalAxisEditorModel, InclusionFamiliesModel, OpticalModel, RenderEffectsModel,
    SolidPreviewModel, StructureParamsModel, TrialsModel, TuneModel, VariantsModel,
    harness_routes::control::Control, harness_support,
};
use pleochroma_editor::live_deltas::DeltaFigure;
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::AccessibleRole;

mod file_menu;
mod panes;

/// The pieces of this file: one `overlay:gaps-editor-*:<state>` piece per state, and the File
/// menu, the Files & Downloads pill and the trial comparison.
pub fn pieces() -> Vec<Piece> {
    let groups: [super::StateGroup; 4] = [
        ("gaps-editor-viewport", viewport_states),
        ("gaps-editor-material", material_states),
        ("gaps-editor-tables", table_states),
        ("gaps-editor-panes", pane_states),
    ];
    let mut all = Vec::new();
    for (group, states) in groups {
        all.extend(state_pieces(group, existing_install, states));
    }
    all.push(Piece::new(
        "coverage_files_tab_pill",
        existing_install,
        files_tab_pill,
    ));
    all.push(Piece::new(
        "coverage_file_menu_items",
        existing_install,
        file_menu_items,
    ));
    all.push(Piece::new(
        "coverage_trials_compare_current",
        existing_install,
        trials_compare_current,
    ));
    all
}

// ---------------------------------------------------------------------------------------------
// Top tab pill
// ---------------------------------------------------------------------------------------------

/// The Files & Downloads and Cutting Instructions segments of the places segment, pressed through
/// their accessible labels (the segment's text carries no shortcut hint, and its accessible name
/// is the full name), then the Design segment back. Proves each press selects its place.
fn files_tab_pill(ctx: &mut Ctx<'_>) {
    for (label, tab) in [
        ("Files & Downloads", 2),
        ("Cutting Instructions", 1),
        ("Design", 0),
    ] {
        let pill = Control::named(label);
        let pressed = driving::press(ctx.app, pill.kind("PlaceSeg"))
            .or_else(|_| driving::press(ctx.app, pill));
        match pressed {
            Err(why) => {
                ctx.expect(false, "tab-pill", why);
            }
            Ok(credit) => {
                let selected = reach("the place is selected", WORKER, || {
                    ctx.app.ui().get_active_tab() == tab
                });
                credit.judge(selected.is_ok());
                let active = ctx.app.ui().get_active_tab();
                ctx.expect(
                    active == tab,
                    "tab-pill-selected",
                    format!("pressing {label:?} left active_tab at {active}, expected {tab}"),
                );
            }
        }
        ctx.check_health(label);
    }
}

// ---------------------------------------------------------------------------------------------
// Trial comparison
// ---------------------------------------------------------------------------------------------

/// The History tab's Trials page with one trial kept and selected, "Compare to Current" pressed:
/// the trial and the design now open side by side in the Compare window, which is closed again.
/// (The pass over the Trials page denies every "compare" label: the window renders both designs.)
fn trials_compare_current(ctx: &mut Ctx<'_>) {
    if let Err(message) = overlays::launch_base(&mut *ctx.app, ctx.profile, &ctx.seed, Base::Design)
    {
        ctx.report.add_simple(
            "-",
            "launch",
            format!("trial comparison: cannot start: {message}"),
        );
        return;
    }
    // The trial's buttons sit under the list, in the Inspector's scroll area: in the default
    // window only the strip above the list is on screen and the rest is not enumerated, so the
    // window is tall like the click-through passes' (`overlays::TALL`).
    ctx.app.set_size(overlays::TALL.0, overlays::TALL.1);
    if let Err(why) = inspector(ctx.app, 4) {
        ctx.expect(false, "coverage-reach", why);
        return;
    }
    ctx.app.ui().global::<VariantsModel>().set_view(2);
    pump(300);
    let kept = {
        let trials = ctx.app.ui().global::<TrialsModel>();
        let credit = Credit::callback("TrialsModel.keep_trial");
        trials.invoke_keep_trial();
        let kept = wait_until(Duration::from_secs(10), || {
            trials.get_rows().row_count() >= 1
        });
        credit.judge(kept);
        pump(250);
        if let Some(first) = trials.get_rows().row_data(0) {
            trials.invoke_select(first.number);
        }
        kept
    };
    if !ctx.expect(
        kept,
        "trials-keep",
        "Keep as Trial kept no trial for the comparison",
    ) {
        return;
    }
    pump(300);
    match driving::press(ctx.app, Control::named("Compare to Current")) {
        Err(why) => {
            ctx.expect(false, "trials-compare-current", why);
        }
        Ok(credit) => {
            let opened = wait_until(Duration::from_secs(15), || {
                harness_support::compare_window().is_some()
            });
            credit.judge(opened);
            ctx.expect(
                opened,
                "trials-compare-current-effect",
                "Compare to Current did not open the Compare window",
            );
            ctx.app.ui().global::<CompareModel>().invoke_close();
            pump(300);
        }
    }
    ctx.check_health("Compare to Current");
}

// ---------------------------------------------------------------------------------------------
// Path-Traced picture
// ---------------------------------------------------------------------------------------------

/// The Design place with the picture in Path-Traced mode, through the property the mode pill
/// writes (its `changed` handler does the rest).
fn path_traced(a: &HarnessApp) {
    design_tab(a);
    a.ui().global::<SolidPreviewModel>().set_view_mode(1);
    pump(400);
}

/// The Optical Diagnostics button and the metrics strip's "Copy the Five Gemological Numbers"
/// (panel closed, so the button opens it), then the panel's own controls.
fn viewport_states() -> Vec<State> {
    vec![
        state(
            // The design viewport's figures card with Baseline cells (the editor's own design is on
            // the picture): Contrast sits after Extinction and carries its change; the card's
            // click copies the figures.
            "Design place, figures card with a Contrast cell",
            Base::Design,
            Scope::Component("EditFigures"),
            NONE,
            |a| to_mark(a, CONTRAST_CELL, baseline_figures),
        ),
        state(
            "Design place, Path-Traced, toolbar and metrics",
            Base::Design,
            Scope::Component("SolidViewportView"),
            NONE,
            |a| {
                to_mark(a, Control::named("Optical Diagnostics"), |a| {
                    path_traced(a);
                    Ok(())
                })
            },
        ),
        state(
            "Design place, Optical Diagnostics panel",
            Base::Design,
            Scope::Component("OpticalPanel"),
            NONE,
            |a| {
                to_mark(a, Control::named("Scintillation layer"), |a| {
                    path_traced(a);
                    a.ui().global::<OpticalModel>().set_panel_open(true);
                    pump(300);
                    Ok(())
                })
            },
        ),
    ]
}

/// The figures card of the Design place with the cells a Baseline shows; the cells are written,
/// so they count as synthetic.
fn baseline_figures(a: &HarnessApp) -> Result<(), String> {
    edit_tab(a);
    wait_for_live_baseline(a)?;
    unfold_edit_figures(a)?;
    require(
        !shows(a, CONTRAST_CELL),
        "the live Baseline already shows the fixture's Contrast",
    )?;

    crate::support::effects::synthetic("Baseline cells");
    let face_cells = baseline_cells().into_iter().filter(|cell| {
        !matches!(
            cell.figure,
            DeltaFigure::TiltBrilliance | DeltaFigure::TiltWindowing | DeltaFigure::TiltExtinction
        )
    });
    show_baseline_cells(a.ui(), face_cells);
    unfold_edit_figures(a)?;
    seen(a, BRILLIANCE_CELL)
}

fn unfold_edit_figures(a: &HarnessApp) -> Result<(), String> {
    let unfold = Control::named("Show Figures").inside_component("EditFigures");
    let fold = Control::named("Fold Figures").inside_component("EditFigures");
    if shows(a, unfold) {
        press_until(a, unfold, "the editor's own figures card unfolds", || {
            shows(a, fold) && !shows(a, unfold)
        })?;
    }
    seen(a, fold)
}

// ---------------------------------------------------------------------------------------------
// Material Editor and the Stone tab
// ---------------------------------------------------------------------------------------------

/// The Material Editor over a saved biaxial material with the Crystal Axis set (and its Second
/// Axis), two inclusion families turned to the directions that have a Turn and a Tilt, and the
/// Play-of-Color section on with a custom size.
fn editor_axis_families_size(a: &HarnessApp) -> Result<(), String> {
    saved_material(a, "Harness Gaps Biaxial", 4, 3, 0.01, 0.004, "")?;
    material_open(a)?;
    let axis = a.ui().global::<CrystalAxisEditorModel>();
    axis.set_axis_mode(1);
    axis.set_second_mode(1);
    // Direction 3 (Tilted) has a Turn and a Tilt, direction 1 (In the Basal Plane) a Turn.
    let families = a.ui().global::<InclusionFamiliesModel>();
    families.invoke_add_family();
    families.invoke_add_family();
    families.invoke_edit_family(0, 1, 3.0);
    families.invoke_edit_family(1, 1, 1.0);
    let structure = a.ui().global::<StructureParamsModel>();
    structure.set_enabled(true);
    structure.invoke_load_defaults(1);
    structure.set_use_size(true);
    pump(300);
    let spin = |label: &'static str| Control::named(label).role(AccessibleRole::Spinbox);
    seen(a, spin("Second Axis Turn in Degrees"))?;
    seen(a, spin("Family 1 Tilt in Degrees"))
}

/// The Stone tab of a sapphire with the first inclusion preset chosen and "Set Silk Turn" on,
/// scrolled until the control called `to` shows.
fn silk_turn(a: &HarnessApp, to: Control<'static>) -> Result<(), String> {
    edit_tab(a);
    design_with_axis(a.ui(), "sapphire")?;
    // The Clarity card (silk) is folded until opened.
    parameters_stone_open(a)?;
    let effects = a.ui().global::<RenderEffectsModel>();
    effects.invoke_refresh();
    crate::support::reach(
        "a sapphire lists its inclusion presets",
        Duration::from_secs(8),
        || effects.get_inclusion_preset_names().row_count() > 0,
    )?;
    let name = effects
        .get_inclusion_preset_names()
        .row_data(0)
        .ok_or("no inclusion preset is listed")?;
    effects.invoke_inclusion_preset_chosen(name);
    effects.set_inclusion_turn_set(true);
    effects.invoke_inclusions_edited();
    pump(300);
    driving::scroll_to(a, "ParametersPanel", to)
}

fn material_states() -> Vec<State> {
    vec![
        state(
            "Material editor, crystal axis, family directions and play-of-color size",
            Base::Design,
            Scope::Component("MaterialEditorDialog"),
            NONE,
            |a| {
                let size = slider("Play-of-Color Size");
                to_mark(a, size, editor_axis_families_size)
            },
        ),
        state(
            "Parameters: Stone, silk turn of a sapphire",
            Base::Design,
            Scope::Component("ParametersPanel"),
            NONE,
            |a| {
                let turn = slider("Silk Turn");
                to_mark(a, turn, |a| silk_turn(a, turn))
            },
        ),
        state(
            "Parameters: Stone, silk turn of a sapphire, end",
            Base::Design,
            Scope::Component("ParametersPanel"),
            NONE,
            |a| {
                let directions = Control::named("Show Silk Directions");
                to_mark(a, directions, |a| silk_turn(a, directions))
            },
        ),
    ]
}

// ---------------------------------------------------------------------------------------------
// Tier table and Tune tab
// ---------------------------------------------------------------------------------------------

/// The Tune view on a design that left its Baseline (one nudge), tier 0 selected, once the app
/// offers Revert This Tier and the sweep behind the chart has found a better angle.
///
/// # Errors
///
/// The Baseline was not set, the tier could not be edited, or a button was not offered in time.
pub(super) fn tune_buttons(a: &HarnessApp) -> Result<(), String> {
    edit_tab(a);
    wait_solved(a)?;
    super::setups::set_baseline(a.ui())?;
    require(
        dialogs::nudge_first_tier(a.ui()),
        "tier 0 could not be edited",
    )?;
    wait_solved(a)?;
    inspector(a, 2)?;
    let tune = a.ui().global::<TuneModel>();
    tune.set_active(true);
    pump(600);
    let tiers = tune.get_tiers();
    let first = (0..tiers.row_count())
        .filter_map(|i| tiers.row_data(i))
        .find(|row| row.tier == 0);
    let row = first.ok_or("the Tune view lists no tier 0")?;
    tune.invoke_select_tier(row.id);
    pump(300);
    reach("Revert This Tier is offered", WORKER, || tune.get_can_revert())?;
    reach(
        "the small sweep has a better angle",
        Duration::from_secs(60),
        || tune.get_can_jump(),
    )
}

fn table_states() -> Vec<State> {
    vec![
        state(
            "Inspector: Optimize, Tune, design off its Baseline",
            Base::Edited,
            Scope::Component("EditorInspector"),
            DENY_TUNE_PAIR,
            |a| {
                to_mark(a, Control::named("Revert This Tier"), tune_buttons)
            },
        ),
        state(
            // The sweep chart, its metric legend and readout are folded until "Show sweep" (or
            // Jump to Best) opens them.
            "Inspector: Optimize, Tune, sweep shown",
            Base::Edited,
            Scope::Component("EditorInspector"),
            DENY_TUNE_PAIR,
            |a| {
                let hide = Control::named("Hide sweep");
                to_mark(a, hide, |a| {
                    tune_buttons(a)?;
                    press_until(a, Control::named("Show sweep"), "the sweep shows", || {
                        shows(a, hide)
                    })
                })
            },
        ),
    ]
}


