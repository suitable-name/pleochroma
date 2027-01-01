//! Editor regressions that always run, even when callback coverage is already complete.

use super::{
    Piece,
    common::{enabled_control, fixture_design, open_fixture, require, write_fixture},
    existing_install,
};
use crate::support::{
    Ctx,
    app::{drain_events, pump},
    driving::{press, stroke},
    query::WindowView,
    reach,
};
use pleochroma_cut::{
    EditorModel, MainWindow, ParametersModel, SettingsModel, SolverState, gui,
    harness_routes::control::Control, harness_support,
};
use pleochroma_cut_core::{
    ConstraintTier, Design, PreformSpec, ScheduleMeta, TierTarget, native::design_from_str,
};
use slint::{ComponentHandle, Model, SharedString, platform::Key};
use std::{fs, time::Duration};
use uiprobe::{AccessibleRole, ElementHandle};

/// How long an effect of a press or an edit is waited for.
const SOON: Duration = Duration::from_secs(15);

pub(super) fn pieces() -> Vec<Piece> {
    [
        (
            "editor:save_pending_effect",
            save_pending_effect as fn(&Ctx<'_>) -> Result<(), String>,
        ),
        (
            "editor:planned_preform_confirmation",
            planned_preform_confirmation,
        ),
        ("editor:facet_frost_key", facet_frost_key),
        (
            "editor:size_edit_clears_target_rows",
            size_edit_clears_target_rows,
        ),
    ]
    .into_iter()
    .map(|(name, run)| {
        Piece::new(name, existing_install, move |ctx| {
            let result = run(ctx);
            if let Err(message) = result {
                ctx.expect(false, name, message);
            }
            ctx.check_health(name);
        })
    })
    .collect()
}

fn inspector(ui: &MainWindow, tab: i32) {
    ui.set_active_tab(0);
    ui.invoke_active_tab_changed();
    ui.global::<ParametersModel>().invoke_show_panel(0);
    let editor = ui.global::<EditorModel>();
    editor.set_inspector_tab(tab);
    editor.set_inspector_collapsed(false);
    editor.set_inspector_height(2400.0);
    drain_events();
    pump(300);
}

/// A new width clears the reading of the tier cut to a depth at once; the fixed tiers keep
/// theirs, marked stale.
fn size_edit_clears_target_rows(ctx: &Ctx<'_>) -> Result<(), String> {
    let ui = ctx.app.ui();
    let editor = ui.global::<EditorModel>();
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    design.girdle_diameter_mm = Some(6.5);
    let pavilion_main = design.tier_id_at(5).ok_or("the design has no row 5")?;
    design
        .tier_targets
        .insert(pavilion_main, TierTarget::DepthMm(2.8));
    let path = write_fixture(ctx, "size-edit.psdd", &design)?;
    open_fixture(ui, &path)?;
    reach("the fixture is solved", SOON, || {
        editor.get_solve_state() == SolverState::Solved
    })?;

    let _hold = harness_support::hold_auto_solve_off();
    let answer = editor.invoke_commit_stone_width("8".into());
    require(answer.is_empty(), "the width was refused")?;
    let rows = editor.get_tiers();
    for index in 0..rows.row_count() {
        let row = rows.row_data(index).ok_or("a row is missing")?;
        if index == 5 {
            require(row.mast.as_str() == "-", "row 5 keeps its reading")?;
        } else {
            require(
                row.strategy.starts_with("stale ("),
                "a fixed tier lost its stale reading",
            )?;
        }
    }
    Ok(())
}

fn save_pending_effect(ctx: &Ctx<'_>) -> Result<(), String> {
    let ui = ctx.app.ui();
    let editor = ui.global::<EditorModel>();
    let settings = ui.global::<SettingsModel>();
    let design = fixture_design()?;
    let path = write_fixture(ctx, "pending-effect.psdd", &design)?;
    open_fixture(ui, &path)?;
    ui.global::<ParametersModel>().invoke_show_panel(1);
    reach("the Stone tab shows Girdle & Edges", SOON, || {
        enabled_control(ui, "Girdle & Edges", &[AccessibleRole::Button]).is_some()
    })?;
    if frosting_switch(ui).is_none() {
        let credit = press(
            ctx.app,
            Control::named("Girdle & Edges").role(AccessibleRole::Button),
        )?;
        let unfolded = reach("the Girdle & Edges group is open", SOON, || {
            frosting_switch(ui).is_some()
        });
        credit.judge(unfolded.is_ok());
        unfolded?;
    }
    reach("the Frosted Girdle switch is available", SOON, || {
        frosting_switch(ui).is_some()
    })?;
    require(
        !settings.get_girdle_frosted(),
        "the native fixture must start with a polished girdle",
    )?;
    let toggle = frosting_switch(ui).ok_or("the Frosted Girdle switch disappeared")?;
    toggle.invoke_accessible_default_action();
    drain_events();
    require(
        editor.get_live_effect_edit_pending() && !editor.get_is_dirty(),
        "the effect was not pending just before Save",
    )?;

    // No mock-time advance between the switch activation and native Save.
    editor.invoke_save_native();
    require(
        !editor.get_live_effect_edit_pending(),
        "native Save returned before draining the effect",
    )?;
    let mut expected = design.render_effects;
    expected.girdle_frosted = true;
    reach(
        "the immediate save has written the new effect",
        SOON,
        || {
            !editor.get_is_dirty()
                && fs::read_to_string(&path)
                    .ok()
                    .and_then(|text| design_from_str(&text).ok())
                    .is_some_and(|loaded| loaded.design.render_effects.girdle_frosted)
        },
    )?;
    let saved = fs::read_to_string(&path).map_err(|error| error.to_string())?;
    let loaded = design_from_str(&saved).map_err(|error| error.to_string())?;
    require(
        loaded.design.render_effects == expected,
        "the native file has different stored render effects",
    )?;

    editor.invoke_undo();
    require(
        editor.get_is_dirty() && !settings.get_girdle_frosted(),
        "undo did not return the live editor to a polished girdle",
    )?;
    harness_support::queue_picker_path(path);
    editor.invoke_open_native();
    require(
        editor.get_unsaved_dialog_open(),
        "the reload did not guard the dirty editor",
    )?;
    editor.invoke_unsaved_dialog_discard();
    reach(
        "the reloaded native file has its frost from disk",
        SOON,
        || {
            harness_support::pending_picker_answers() == 0
                && !editor.get_is_dirty()
                && !editor.get_can_undo()
                && settings.get_girdle_frosted()
        },
    )
}

fn frosting_switch(ui: &MainWindow) -> Option<ElementHandle> {
    enabled_control(ui, "Frosted Girdle", &[AccessibleRole::Checkbox])
}

type PreformDraft = (i32, SharedString, SharedString, SharedString, SharedString);

fn preform_draft(ui: &MainWindow) -> PreformDraft {
    let editor = ui.global::<EditorModel>();
    (
        editor.get_preform_shape_index(),
        editor.get_preform_half_width(),
        editor.get_preform_length_over_width(),
        editor.get_preform_depth(),
        editor.get_preform_y_offset_mm(),
    )
}

fn conversion_dialog(ctx: &Ctx<'_>) -> Result<ElementHandle, String> {
    let ui = ctx.app.ui();
    let credit = press(
        ctx.app,
        Control::named("Apply Preform, changes not applied yet"),
    )?;
    let editor = ui.global::<EditorModel>();
    let asked = reach(
        "Apply Preform asks for the planned conversion consent",
        SOON,
        || {
            editor.get_write_confirm_open()
                && editor.get_write_confirm_heading().as_str() == "Replace Planned Preform?"
        },
    );
    credit.judge(asked.is_ok());
    asked?;
    WindowView::of("MainWindow", ui)
        .root
        .query_descendants()
        .match_inherits("ConfirmActionDialog")
        .find_all()
        .into_iter()
        .find(|dialog| {
            dialog
                .query_descendants()
                .match_accessible_label("Replace Preform")
                .find_first()
                .is_some()
        })
        .ok_or_else(|| "the planned conversion alert was not mounted".to_owned())
}

fn answer(dialog: &ElementHandle, label: &str) -> Result<(), String> {
    let button = dialog
        .query_descendants()
        .match_accessible_label(label)
        .match_accessible_role(AccessibleRole::Button)
        .find_all()
        .into_iter()
        .find(|element| element.accessible_enabled() != Some(false))
        .ok_or_else(|| format!("the planned conversion alert did not offer {label:?}"))?;
    button.invoke_accessible_default_action();
    Ok(())
}

fn at_most_four_decimals(text: &str) -> bool {
    text.split_once('.')
        .is_none_or(|(_, decimals)| decimals.len() <= 4)
}

fn planned_preform_confirmation(ctx: &Ctx<'_>) -> Result<(), String> {
    let ui = ctx.app.ui();
    let editor = ui.global::<EditorModel>();
    let mut design = fixture_design()?;
    let stock = PreformSpec::block(1.678_901_234, 1.125, 3.234_567_891);
    design.preform = PreformSpec::from_planes(stock.planes(), "Harness planned rough".to_owned())
        .ok_or("the planned test planes do not form a preform")?;
    design.preform_y_offset = 0.123_456_789;
    let path = write_fixture(ctx, "planned-preform.psdd", &design)?;
    open_fixture(ui, &path)?;
    inspector(ui, 1);
    let original = gui::harness_preform_state().ok_or("the original preform was not available")?;
    require(
        original.0 == design.preform && original.1.to_bits() == design.preform_y_offset.to_bits(),
        "the editor did not hold the fixture's exact planned shape and Y-offset",
    )?;

    reach("the preform shape choices are mounted", SOON, || {
        enabled_control(
            ui,
            "Cylinder",
            &[AccessibleRole::Button, AccessibleRole::RadioButton],
        )
        .is_some()
            && !editor.get_preform_y_offset_mm().is_empty()
    })?;
    require(
        at_most_four_decimals(&editor.get_preform_y_offset_mm()),
        "the opened design's Y-offset was shown with all its digits",
    )?;
    let credit = press(ctx.app, Control::named("Cylinder"))?;
    credit.judge(editor.get_preform_shape_index() == 1);
    let half_width = enabled_control(
        ui,
        "Half-Width (Model Units, Girdle Half-Width = 1)",
        &[AccessibleRole::TextInput],
    )
    .ok_or("the conversion draft did not expose a half-width field")?;
    half_width.set_accessible_value("1.923456789");
    drain_events();
    let draft = preform_draft(ui);
    require(
        draft.0 == 1 && draft.1.as_str() == "1.923456789" && editor.get_preform_edit_pending(),
        "the controls did not stage the precise cylinder draft",
    )?;

    let dialog = conversion_dialog(ctx)?;
    require(
        gui::harness_preform_state() == Some(original.clone()),
        "the planned preform changed before the Cancel decision",
    )?;
    answer(&dialog, "Cancel")?;
    reach("Cancel closes the planned conversion alert", SOON, || {
        !editor.get_write_confirm_open()
    })?;
    require(
        gui::harness_preform_state() == Some(original.clone()) && !editor.get_is_dirty(),
        "Cancel changed the planned preform, Y-offset, or history position",
    )?;
    require(
        preform_draft(ui) == draft && editor.get_preform_edit_pending(),
        "Cancel lost the pending cylinder draft",
    )?;

    let dialog = conversion_dialog(ctx)?;
    require(
        gui::harness_preform_state() == Some(original.clone()),
        "the planned preform changed before the Accept decision",
    )?;
    answer(&dialog, "Replace Preform")?;
    let cylinder = PreformSpec::cylinder(
        96,
        1.923_456_789,
        original.0.length_over_width,
        original.0.depth,
    );
    reach(
        "Accept committed the precise cylinder as one edit",
        SOON,
        || {
            !editor.get_write_confirm_open()
                && !editor.get_preform_edit_pending()
                && editor.get_is_dirty()
                && gui::harness_preform_state()
                    == Some((cylinder.clone(), original.1, original.2 + 1))
        },
    )?;
    editor.invoke_solve();
    reach("the applied cylinder shows its Y-offset", SOON, || {
        !editor.get_preform_y_offset_mm().is_empty()
    })?;
    require(
        at_most_four_decimals(&editor.get_preform_y_offset_mm()),
        "Apply showed the untouched Y-offset with all its digits",
    )?;
    editor.invoke_undo();
    reach(
        "one Undo restored the clean planned planes and Y-offset",
        SOON,
        || gui::harness_preform_state() == Some(original.clone()) && !editor.get_is_dirty(),
    )
}

fn focused_facet_label(strip: &ElementHandle) -> Option<SharedString> {
    strip
        .query_descendants()
        .match_accessible_role(AccessibleRole::ListItem)
        .find_all()
        .into_iter()
        .find(|element| element.accessible_item_selected() == Some(true))
        .and_then(|element| element.accessible_label())
}

fn tab_to_facets(ui: &MainWindow) -> Result<(), String> {
    for _ in 0..512 {
        let strip = enabled_control(ui, "Facets of This Tier", &[AccessibleRole::List])
            .ok_or_else(|| "the facet strip disappeared while tabbing".to_owned())?;
        if focused_facet_label(&strip).is_some() {
            return Ok(());
        }
        stroke(ui.window(), Key::Tab);
    }
    Err("Tab never reached an enabled facet strip".to_owned())
}

fn frost_flags(ui: &MainWindow) -> Vec<bool> {
    ui.global::<EditorModel>()
        .get_selected_tier_chips()
        .iter()
        .map(|chip| chip.frosted)
        .collect()
}

fn facet_frost_key(ctx: &Ctx<'_>) -> Result<(), String> {
    let ui = ctx.app.ui();
    let editor = ui.global::<EditorModel>();
    let design = fixture_design()?;
    let path = write_fixture(ctx, "facet-key.psdd", &design)?;
    open_fixture(ui, &path)?;
    inspector(ui, 0);
    let tier = design
        .tiers
        .iter()
        .position(|tier| tier.indices.len() >= 2)
        .ok_or("the fixture must have a tier with multiple facets")?;
    editor.set_selected_tier_index(i32::try_from(tier).map_err(|error| error.to_string())?);
    reach(
        "the selected tier shows its enabled advanced facet strip",
        SOON,
        || {
            enabled_control(ui, "Facets of This Tier", &[AccessibleRole::List]).is_some_and(
                |strip| {
                    strip
                        .accessible_description()
                        .is_some_and(|description| description.contains("F toggles frost"))
                },
            ) && editor.get_selected_tier_chips().row_count() >= 2
        },
    )?;
    let before = frost_flags(ui);
    let last = editor
        .get_selected_tier_chips()
        .row_data(before.len() - 1)
        .ok_or("the last facet could not be read")?;
    tab_to_facets(ui)?;
    stroke(ui.window(), Key::End);
    let expected_label = format!("Position {}", last.label);
    let strip = enabled_control(ui, "Facets of This Tier", &[AccessibleRole::List])
        .ok_or("the facet strip disappeared after tabbing")?;
    require(
        focused_facet_label(&strip).is_some_and(|label| {
            label
                .strip_prefix(&expected_label)
                .is_some_and(|tail| tail.starts_with('.') || tail.starts_with(','))
        }),
        "End did not move keyboard focus to the last facet",
    )?;

    let mut expected = before.clone();
    expected[before.len() - 1] = !last.frosted;
    stroke(ui.window(), "f");
    reach(
        "pressing F changed only the keyboard-selected facet",
        SOON,
        || frost_flags(ui) == expected && editor.get_can_undo() && editor.get_is_dirty(),
    )?;
    editor.invoke_undo();
    reach(
        "one Undo restored the original facet finishes",
        SOON,
        || frost_flags(ui) == before && !editor.get_is_dirty(),
    )
}
