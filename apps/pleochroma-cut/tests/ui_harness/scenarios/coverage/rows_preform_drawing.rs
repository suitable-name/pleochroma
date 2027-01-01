//! The Preform tab never draws a typed-but-unapplied shape as if it were the design's rough.
//! Typed arithmetic (`1.25+0.1`), a depth below the 1.6 clamp and a nonzero Y-offset each hide
//! the schematic and the millimeter measures until Apply or Revert.

use super::{
    Piece,
    common::{enabled_control, fixture_design, open_fixture, require, write_fixture},
    existing_install,
};
use crate::support::{
    Ctx,
    app::{drain_events, pump},
    query::WindowView,
    reach,
};
use pleochroma_cut::{
    EditorModel, MainWindow, ParametersModel, PreferencesModel,
    harness_effects::judges::rows::MeasureSeen,
};
use pleochroma_cut_core::{Design, PreformSpec};
use slint::ComponentHandle;
use std::time::Duration;
use uiprobe::AccessibleRole;

const SCHEMATIC: &str = "Schematic view. The girdle offset is listed separately.";
const WAITING: &str = "Not applied yet";

pub(super) fn pieces() -> Vec<Piece> {
    vec![
        Piece::new(
            "editor:preform_drawing_waits_for_apply",
            existing_install,
            |ctx| {
                if let Err(message) = typed_values_hide_the_drawing(ctx) {
                    ctx.expect(false, "editor:preform_drawing_waits_for_apply", message);
                }
                ctx.check_health("editor:preform_drawing_waits_for_apply");
            },
        ),
        Piece::new(
            "editor:preform_drawing_shows_short_values",
            existing_install,
            |ctx| {
                if let Err(message) = the_preform_drawing_shows_the_applied_values_shortly(ctx) {
                    ctx.expect(false, "editor:preform_drawing_shows_short_values", message);
                }
                ctx.check_health("editor:preform_drawing_shows_short_values");
            },
        ),
    ]
}

/// How long the preform tab is waited for.
const SOON: Duration = Duration::from_secs(15);

fn drawn(ui: &MainWindow) -> bool {
    WindowView::of("MainWindow", ui).has(SCHEMATIC)
}

/// Whether the applied half-width in millimeters is on screen.
fn measured(ui: &MainWindow) -> bool {
    let text = ui.global::<EditorModel>().get_preform_half_width_mm_text();
    MeasureSeen {
        text: &text,
        on_screen: WindowView::of("MainWindow", ui).has(text.as_str()),
    }
    .problem(true)
    .is_none()
}

/// Writes `design` to `file`, opens it and shows the Preform tab with its drawing.
fn open_preform_tab(ctx: &Ctx<'_>, design: &Design, file: &str) -> Result<(), String> {
    let ui = ctx.app.ui();
    let editor = ui.global::<EditorModel>();
    let path = write_fixture(ctx, file, design)?;
    open_fixture(ui, &path)?;
    // The Girdle Y-Offset field is an Advanced control.
    let preferences = ui.global::<PreferencesModel>();
    preferences.set_simple_mode(false);
    preferences.invoke_simple_mode_changed(false);
    drain_events();
    ui.set_active_tab(0);
    ui.invoke_active_tab_changed();
    ui.global::<ParametersModel>().invoke_show_panel(0);
    editor.set_inspector_tab(1);
    editor.set_inspector_collapsed(false);
    editor.set_inspector_height(2400.0);
    drain_events();
    pump(300);
    reach("the Preform tab draws the applied rough", SOON, || drawn(ui))
}

fn section_description(ui: &MainWindow) -> String {
    enabled_control(ui, "Preform section", &[AccessibleRole::Image])
        .and_then(|section| section.accessible_description())
        .map_or_default(|text| text.to_string())
}

fn the_preform_drawing_shows_the_applied_values_shortly(ctx: &Ctx<'_>) -> Result<(), String> {
    let ui = ctx.app.ui();
    let editor = ui.global::<EditorModel>();
    let mut design = fixture_design()?;
    design.preform = PreformSpec::cylinder(96, 1.234_567, 1.0, 1.5);
    let solved = design.solve().map_err(|error| error.to_string())?;
    let scale = design
        .mm_per_unit_from_solved(&solved)
        .ok_or("the fixture has no millimeter scale")?;
    design.preform_y_offset = 0.3 / scale;
    open_preform_tab(ctx, &design, "preform-short-values.psdd")?;

    reach("the drawing shows the short applied values", SOON, || {
        let description = section_description(ui);
        description.starts_with("Half-width 1.23 ")
            && description.ends_with("girdle offset 0.3 mm")
    })?;
    let answer = editor.invoke_commit_stone_width("".into());
    require(answer.is_empty(), "the Girdle Width could not be taken away")?;
    reach("the drawing says the offset is not known", SOON, || {
        section_description(ui).ends_with("girdle offset not known")
    })?;
    require(
        editor.get_preform_half_width().as_str() == "1.234567",
        "the Half-Width field does not read the design's value",
    )
}

fn typed_values_hide_the_drawing(ctx: &Ctx<'_>) -> Result<(), String> {
    let ui = ctx.app.ui();
    let editor = ui.global::<EditorModel>();
    open_preform_tab(ctx, &fixture_design()?, "preform-drawing.psdd")?;
    // The measure comes from the solve, so it can arrive after the drawing.
    reach("the applied half-width is shown in millimeters", SOON, || {
        measured(ui)
    })?;
    let measure = editor.get_preform_half_width_mm_text();
    for (field, role, typed) in [
        (
            "Half-Width (Model Units, Girdle Half-Width = 1)",
            AccessibleRole::TextInput,
            "1.25+0.1",
        ),
        (
            "Depth (Model Units, Girdle Half-Width = 1)",
            AccessibleRole::TextInput,
            "1.2",
        ),
        ("Girdle Y-Offset (mm)", AccessibleRole::TextInput, "0.4"),
    ] {
        let input = enabled_control(ui, field, &[role])
            .ok_or_else(|| format!("no enabled field {field:?}"))?;
        let applied = input
            .accessible_value()
            .ok_or_else(|| format!("{field}: no text to type back"))?;
        // Typing the applied text again ends the draft and brings the drawing back.
        input.set_accessible_value(typed);
        drain_events();
        input.set_accessible_value(applied);
        drain_events();
        require(
            !editor.get_preform_edit_pending(),
            &format!("{field}: the draft stayed after the applied text was typed again"),
        )?;
        reach("typing the applied text brings the drawing back", SOON, || {
            drawn(ui)
        })?;
        input.set_accessible_value(typed);
        drain_events();
        require(
            !drawn(ui),
            &format!("{field}: the schematic stayed drawn for the typed {typed:?}"),
        )?;
        require(
            WindowView::of("MainWindow", ui).has(WAITING),
            &format!("{field}: the frame does not say {WAITING:?} for the typed {typed:?}"),
        )?;
        let stale = MeasureSeen {
            text: &measure,
            on_screen: WindowView::of("MainWindow", ui).has(measure.as_str()),
        };
        if let Some(problem) = stale.problem(false) {
            return Err(format!("{field}: {problem}"));
        }
        let revert = enabled_control(ui, "Revert", &[AccessibleRole::Button])
            .ok_or("Revert was not offered")?;
        revert.invoke_accessible_default_action();
        drain_events();
        reach("Revert brings the drawing and the measures back", SOON, || {
            drawn(ui) && measured(ui)
        })?;
    }
    Ok(())
}
