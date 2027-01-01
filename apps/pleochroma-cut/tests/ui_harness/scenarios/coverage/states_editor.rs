//! Editor states that the other click-through states do not reach.
//!
//! The Solid viewport's toolbar, the empty design, forms with values that are not in the design
//! yet, the tier form's draft banners, the tier table's row actions and the library list's hover
//! menu.
//!
//! Proves: in each state every enabled button, tab, check box and combo box of the scope is
//! pressed once and every field touched (the engine of `overlays.rs`), after the state's `open`
//! function reached the page the way a user does: model flags first, then opener or typing.
//!
//! Three helpers make these states reachable:
//!
//! * typing: `routes::type_text` clicks a text field, replaces its text with key events and
//!   reads it back. The field's `edited` callback fires as for a user, so the "changes not
//!   applied yet" flags of the Apply buttons are up when the button is pressed;
//! * hovering: [`hover_first_row`] moves the pointer with `slint::Window::dispatch_event`
//!   (`PointerMoved`). The testing backend's `ElementHandle` has no hover call, but the window
//!   API reaches every `TouchArea.has-hover`, which shows a list row's "more actions" button;
//! * scrolling: `support::driving::scroll_to` moves a `ScrollView` so a field at the bottom of
//!   a dialog is inside the clip and therefore enumerated.

use self::tier_form::tier_form_states;
use super::{
    super::{Piece, editor::cut_facets_away, existing_install},
    common::settle_design,
    overlay_states::{
        Base, NONE, Scope, State, deny, design_tab, edit_tab, field, inspector, list_of, open_with,
        press_until, seen, shows, slider, state, text_mark, to_mark, type_text, wait_solved,
    },
    overlays, state_pieces,
};
use crate::support::{
    Ctx, HarnessApp,
    app::pump,
    coverage, driving, reach,
    smoke::{DenyMatch, DenyRule},
    waits::WORKER,
};
use pleochroma_cut::{
    EditorModel, EditorTierItem, ExportModel, ManipulateModel, OpticalModel, SolidPreviewModel,
    SolverState, VerdictModel, harness_routes::control::Control,
};
use slint::{ComponentHandle, Model};
use std::time::Duration;

mod design_settings;
mod list_rows;
mod tier_form;
use design_settings::design_settings_edited;
use list_rows::list_row_states;

/// The pieces of this file: one `overlay:editor-*:<state>` piece per state, and the Exporting
/// button check.
pub fn pieces() -> Vec<Piece> {
    let groups: [super::StateGroup; 6] = [
        ("editor-viewport", viewport_states),
        ("editor-empty", empty_design_states),
        ("editor-pending-applies", pending_apply_states),
        ("editor-tier-forms", tier_form_states),
        ("editor-tier-rows", tier_row_states),
        ("editor-list-rows", list_row_states),
    ];
    let mut all = Vec::new();
    for (group, states) in groups {
        all.extend(state_pieces(group, existing_install, states));
    }
    all.push(Piece::new(
        "coverage_editor_exporting_button",
        existing_install,
        exporting_button,
    ));
    all.push(Piece::new(
        "coverage_optical_scintillation_checkbox",
        existing_install,
        optical_scintillation_checkbox,
    ));
    all
}

const DENY_KEBAB: &[DenyRule] = &[
    deny(
        DenyMatch::Contains,
        "generate previews",
        "GPU render: LibraryModel.generate_previews_for_entry renders the design's pictures",
    ),
    deny(
        DenyMatch::Contains,
        "compute tilt curves",
        "GPU render: LibraryModel.compute_tilt_curves_for_entry renders a tilt curve",
    ),
];

// ---------------------------------------------------------------------------------------------
// Solid viewport
// ---------------------------------------------------------------------------------------------

/// The Diagram mode's pills (Reset View, Crown, Pavilion, Profile), the Cut slider and the cut
/// badge of a clean traced picture.
fn viewport_states() -> Vec<State> {
    vec![
        state(
            "Solid viewport, Diagram mode",
            Base::Design,
            Scope::Component("SolidViewportView"),
            NONE,
            |a| {
                to_mark(a, Control::named("Reset View"), |a| {
                    edit_tab(a);
                    wait_solved(a)?;
                    a.ui().global::<SolidPreviewModel>().set_view_mode(3);
                    pump(300);
                    Ok(())
                })
            },
        ),
        state(
            "Solid viewport, Cut slider",
            Base::Design,
            Scope::Component("SolidViewportView"),
            NONE,
            |a| {
                edit_tab(a);
                wait_solved(a)?;
                // The slider shows when the design has cutting steps and a solid.
                let model = a.ui().global::<SolidPreviewModel>();
                reach("the solved design has cutting steps", WORKER, || {
                    model.get_has_solid() && model.get_cut_step_count() > 1
                })?;
                seen(a, slider("Cut To"))
            },
        ),
        state(
            "Solid viewport, pick mode armed",
            Base::Design,
            Scope::Component("SolidViewportView"),
            NONE,
            pick_mode_armed,
        ),
        state(
            "Solid viewport, vanished-facet notice",
            Base::Design,
            Scope::Component("SolidViewportView"),
            NONE,
            vanished_facet_notice,
        ),
        state(
            "Design, clean traced picture, stone cut back",
            Base::Design,
            Scope::Component("LiveCutBadge"),
            NONE,
            |a| {
                let finished = Control::named("Show Finished").inside_component("LiveCutBadge");
                to_mark(a, finished, |a| {
                    design_tab(a);
                    wait_solved(a)?;
                    // A clean traced picture (Path-Traced without the Solid layer) has no Cut To
                    // slider; the badge beside Show says the stone is cut back while the cut is
                    // not on Finished. Step 0 exists in every design that has a tier.
                    let model = a.ui().global::<SolidPreviewModel>();
                    model.set_view_mode(1);
                    pump(300);
                    model.set_cut_step_count(6);
                    model.set_tier_cutoff(0);
                    model.set_cut_label("After P1 (1 of 6)".into());
                    pump(300);
                    Ok(())
                })
            },
        ),
    ]
}

/// The notice a real edit raises when it cuts facets away.
///
/// The first verdict of a design only sets the baseline (`verdict::notice_change`), so the state
/// waits for it, then cuts facets away with an edit. The problem banner has the slot first
/// (`VanishNoticeState.shown`); its own cross closes it.
fn vanished_facet_notice(a: &HarnessApp) -> Result<(), String> {
    let dismiss = Control::named("Dismiss").inside_component("VanishNotice");
    to_mark(a, dismiss, |a| {
        edit_tab(a);
        settle_design(a.ui())?;
        cut_facets_away(a.ui())?;
        let verdict = a.ui().global::<VerdictModel>();
        reach("the notice is raised", WORKER, || {
            verdict.get_vanish_notice_shown()
        })?;
        settle_design(a.ui())?;
        let hide = Control::named("Hide This Message");
        if shows(a, hide) {
            press_until(a, hide, "the problem banner is hidden", || {
                verdict.get_problem_banner_hidden()
            })?;
        }
        Ok(())
    })
}

/// Selects Lower Girdle, makes it meet the named facets Pavilion Main and Girdle (so the tier
/// form shows its Meet Point row) and, once the solve is over, writes the row's state, chip and
/// note the way Rust does for a tier with that pick state.
pub(super) fn meet_point_row(
    a: &HarnessApp,
    state: i32,
    chip: &str,
    note: &str,
) -> Result<(), String> {
    inspector(a, 0)?;
    wait_solved(a)?;
    let editor = a.ui().global::<EditorModel>();
    let (row, item) = editor
        .get_tiers()
        .iter()
        .enumerate()
        .find(|(_, tier)| tier.name.as_str() == "Lower Girdle")
        .ok_or("the template has no tier called Lower Girdle")?;
    let index = i32::try_from(row).map_err(|error| error.to_string())?;
    editor.set_selected_tier_index(index);
    pump(200);
    editor.invoke_save_tier(
        index,
        item.angle_full,
        1,
        "Pavilion Main, Girdle".into(),
        item.name,
        item.indices_full,
    );
    wait_solved(a)?;
    editor.set_meet_pick_state(state);
    editor.set_meet_pick_chip(chip.into());
    editor.set_meet_pick_note(note.into());
    pump(300);
    if chip.is_empty() {
        seen(a, Control::named("Pick Meet Point in View"))
    } else {
        seen(a, text_mark(chip).inside_component("TierFormTab"))
    }
}

/// The Meet Point row open on Lower Girdle, then pick mode armed the way the row's button does,
/// and the rings waited for (the frame that places them lands on the render thread).
fn pick_mode_armed(a: &HarnessApp) -> Result<(), String> {
    let cancel = Control::named("Cancel Pick");
    to_mark(a, cancel, |a| {
        meet_point_row(a, 0, "", "")?;
        let manipulate = a.ui().global::<ManipulateModel>();
        manipulate.set_pick_mode(true);
        manipulate.invoke_pick_toggled();
        reach("the pick rings are placed", Duration::from_secs(20), || {
            manipulate.get_pick_rings().row_count() > 0
        })?;
        pump(300);
        Ok(())
    })
}

/// The picture toolbar's Export button while an export is running ("Exporting..."): the overlay
/// passes deny the plain label "Export", so the press is made here. Proves the button brings the
/// export window back (`ExportModel.is_open`) instead of opening the Export menu.
fn exporting_button(ctx: &mut Ctx<'_>) {
    if let Err(message) = overlays::launch_base(&mut *ctx.app, ctx.profile, &ctx.seed, Base::Design)
    {
        ctx.report.add_simple(
            "-",
            "launch",
            format!("exporting button: cannot start: {message}"),
        );
        return;
    }
    design_tab(ctx.app);
    let ui = ctx.app.ui().clone_strong();
    let export = ui.global::<ExportModel>();
    export.set_is_exporting(true);
    pump(300);
    let pressed = press_until(
        ctx.app,
        Control::named("Exporting..."),
        "the export window opens",
        || export.get_is_open(),
    );
    if let Err(why) = pressed {
        ctx.expect(false, "exporting-button", why);
    } else {
        let menu = ctx.app.main_view().has("Export Menu");
        ctx.expect(
            !menu,
            "exporting-button-menu",
            "the Exporting... button opened the Export menu instead of the export window",
        );
    }
    ctx.check_health("exporting button");
}

/// The Optical Diagnostics panel's Scintillation check box: it is a control of the picture's
/// panel, found by its accessible label, and each press flips `OpticalModel.scintillation` (the
/// layer the overlay controller reads to trace the five rock cameras).
fn optical_scintillation_checkbox(ctx: &mut Ctx<'_>) {
    if let Err(message) = overlays::launch_base(&mut *ctx.app, ctx.profile, &ctx.seed, Base::Design)
    {
        ctx.report.add_simple(
            "-",
            "launch",
            format!("optical scintillation checkbox: cannot start: {message}"),
        );
        return;
    }
    design_tab(ctx.app);
    // The panel (and the toolbar button that opens it) exists only in Path-Traced mode; the app
    // starts the picture in Solid.
    ctx.app.ui().global::<SolidPreviewModel>().set_view_mode(1);
    pump(300);
    let ui = ctx.app.ui().clone_strong();
    let optical = ui.global::<OpticalModel>();
    optical.set_panel_open(true);
    pump(300);
    let layer = Control::named("Scintillation layer");
    let on = press_until(ctx.app, layer, "the scintillation layer is on", || {
        optical.get_scintillation()
    });
    if let Err(why) = on {
        ctx.expect(false, "optical-scintillation-on", why);
    } else {
        let off = press_until(ctx.app, layer, "the scintillation layer is off", || {
            !optical.get_scintillation()
        });
        if let Err(why) = off {
            ctx.expect(false, "optical-scintillation-off", why);
        }
    }
    ctx.check_health("optical scintillation checkbox");
}

// ---------------------------------------------------------------------------------------------
// The empty design
// ---------------------------------------------------------------------------------------------

/// The Design place over an empty design, made by the Empty template's Create.
fn empty_design_states() -> Vec<State> {
    vec![state(
        "Design place, empty design",
        Base::Startup,
        Scope::Window,
        NONE,
        |a| {
            let ui = a.ui();
            let editor = ui.global::<EditorModel>();
            editor.set_new_template_index(0);
            editor.set_new_dialog_open(true);
            pump(200);
            // Template 0 ("Empty") is the Empty form's create, not a gallery card's: the
            // gallery's Create has no template spec for index 0 and returns without a design.
            editor.invoke_new_design_create(
                1,
                "1.5".into(),
                "1.0".into(),
                "1.5".into(),
                0,
                "96".into(),
                "8".into(),
                true,
                0,
                0,
            );
            reach("the empty design is open", Duration::from_secs(15), || {
                editor.get_has_design()
            })?;
            edit_tab(a);
            wait_solved(a)?;
            seen(a, Control::named("Edit Design Settings"))
        },
    )]
}

// ---------------------------------------------------------------------------------------------
// Pending Apply buttons and the printed proportions
// ---------------------------------------------------------------------------------------------

/// Three forms with values that are not in the design yet: the Design sheet (each field applies
/// on Enter or when it is left; a new symmetry asks first), the Preform tab (the sizes wait for
/// Apply Preform; the yield fields apply when they are left) and the metadata editor, scrolled
/// to its last field.
fn pending_apply_states() -> Vec<State> {
    vec![
        state(
            "Design settings, edited values",
            Base::Design,
            Scope::Component("DesignSheet"),
            NONE,
            |a| {
                to_mark(
                    a,
                    Control::named("Close Design Settings"),
                    design_settings_edited,
                )
            },
        ),
        state(
            "Inspector: Preform, edited values",
            Base::Design,
            Scope::Component("EditorInspector"),
            NONE,
            |a| to_mark(a, field("Specific Gravity Override"), preform_edited),
        ),
        state(
            "Metadata editor, scrolled to the volume",
            Base::Library,
            Scope::Component("MetadataEditorDialog"),
            NONE,
            |a| {
                let volume = field("Volume (Vol/W\u{b3}):");
                to_mark(a, volume, |a| {
                    crate::scenarios::coverage::overlay_states::open_metadata_editor(a)?;
                    pump(300);
                    // The volume is the last field of the form; the form scrolls, and a field
                    // outside the clip is not enumerated.
                    driving::scroll_to(a, "MetadataEditorDialog", volume)
                })
            },
        ),
    ]
}

/// The Preform tab: shape sizes and the yield inputs typed, then Apply Preform pressed (its
/// reader label says "changes not applied yet" while the marker is up). The yield inputs have no
/// Apply button: Enter or leaving the field applies them.
fn preform_edited(a: &HarnessApp) -> Result<(), String> {
    inspector(a, 1)?;
    let typed = [
        ("Half-Width (Model Units, Girdle Half-Width = 1)", "1.3"),
        ("Length / Width (Ratio)", "1.5"),
        ("Depth (Model Units, Girdle Half-Width = 1)", "1.2"),
        ("Girdle Y-Offset (mm)", "0.1"),
        ("Girdle Width (mm)", "6.5"),
        ("Specific Gravity Override", "3.5"),
    ];
    for (label, text) in typed {
        type_text(a, label, text)?;
    }
    let apply = Control::named("Apply Preform, changes not applied yet");
    press_until(a, apply, "the preform is applied", || !shows(a, apply))?;
    coverage::record_site_id("PreformTab::tip-button-preform-pending");
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// The tier table
// ---------------------------------------------------------------------------------------------

/// Writes the row flags that make every row action show (the model is `in`, Rust-owned, and the
/// handlers behind the menu items work on the real design): row 0 offers Adopt, Pin, Add Anchor,
/// Complete Orbit and Detach, row 1 offers Reattach.
fn prepare_action_rows(a: &HarnessApp) -> Result<(), String> {
    edit_tab(a);
    wait_solved(a)?;
    let editor = a.ui().global::<EditorModel>();
    // Pin needs the mast of the design's last solve (`adopt::pinnable_mast`). The template's
    // worker stores it before `solve_state` reads "solved", so wait for that state, not only for
    // the solve to stop running.
    reach("the design is solved", Duration::from_secs(15), || {
        editor.get_solve_state() == SolverState::Solved
    })?;
    // The section header folds the table and unfolds it again (two presses).
    let header = Control::starting("TIERS (");
    press_until(a, header, "the table is folded", || {
        editor.get_tier_table_collapsed()
    })?;
    press_until(a, header, "the table is open again", || {
        !editor.get_tier_table_collapsed()
    })?;
    crate::support::effects::synthetic("tier rows with every action");
    let rows: Vec<EditorTierItem> = editor
        .get_tiers()
        .iter()
        .enumerate()
        .map(|(index, mut row)| {
            row.strategy_is_uncertain = false;
            row.kind = 0;
            match index % 3 {
                0 => {
                    row.constraint_kind = 0;
                    row.needs_anchor = true;
                    row.imported_meet_text = "meets tier 2".into();
                    row.orbit_status = "3/4 orbit".into();
                    row.orbit_incomplete = true;
                    row.is_detached = false;
                }
                1 => {
                    row.orbit_status = "orbit x4".into();
                    row.orbit_incomplete = false;
                    row.is_detached = true;
                }
                _ => {
                    row.constraint_kind = 0;
                    row.orbit_status = "orbit x4".into();
                    row.orbit_incomplete = false;
                    row.is_detached = false;
                }
            }
            row
        })
        .collect();
    editor.set_tiers(list_of(rows));
    pump(400);
    Ok(())
}

/// Prepares the rows, then opens `opener`; `mark` is on screen afterwards.
fn tier_menu(a: &HarnessApp, opener: &str, mark: &str) -> Result<(), String> {
    to_mark(a, Control::named(mark), |a| {
        prepare_action_rows(a)?;
        open_with(a, Control::named(opener), mark)
    })
}

/// The "..." menu of a tier row ("Actions for Tier N"): every action a row can offer is an item of
/// it (Adopt, Pin, Add Anchor, Complete Orbit, Detach or Reattach, move, Duplicate, Add to
/// Selection, Surface Finish, Delete), and its Surface Finish page; plus the tier list's own
/// menu ("Tier Table Menu": Adopt All, Select) and the Add Tier menu ("Add Tier Menu").
fn tier_row_states() -> Vec<State> {
    vec![
        state(
            "Tier table, row menu (Adopt, Pin, Add Anchor, Complete Orbit, Detach)",
            Base::Design,
            Scope::Component("EditorTierTable"),
            NONE,
            |a| tier_menu(a, "Actions for Tier 1", "Complete Orbit"),
        ),
        state(
            "Tier table, row menu (Reattach)",
            Base::Design,
            Scope::Component("EditorTierTable"),
            NONE,
            |a| tier_menu(a, "Actions for Tier 2", "Reattach"),
        ),
        state(
            "Tier table, row menu, Surface Finish page",
            Base::Design,
            Scope::Component("EditorTierTable"),
            NONE,
            |a| {
                to_mark(a, Control::named("Back to Tier Actions"), |a| {
                    prepare_action_rows(a)?;
                    open_with(a, Control::named("Actions for Tier 1"), "Surface Finish")?;
                    open_with(a, Control::named("Surface Finish"), "Back to Tier Actions")
                })
            },
        ),
        state(
            "Tier table, list menu",
            Base::Design,
            Scope::Component("TierTableToolbar"),
            NONE,
            |a| tier_menu(a, "Tier Table Menu", "Adopt All"),
        ),
        state(
            "Tier table, Add Tier menu",
            Base::Design,
            Scope::Component("TierTableToolbar"),
            NONE,
            |a| tier_menu(a, "More Ways to Add a Tier", "Concave Tier"),
        ),
    ]
}
