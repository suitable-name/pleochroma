//! The Stone tab's effects: Inclusion Haze, Frosted Girdle, Edge Rounding, Girdle Width, the
//! silk presets and the Play-of-Color (Schiller) card.

use super::{
    axis,
    panel::{self, PANEL, STONE},
};
use crate::{
    EditorModel, RenderEffectsModel, SettingsModel,
    harness_effects::route_rules::reading::turned,
    harness_routes::{
        clear_area,
        control::Control,
        operator::{Operator, Pause},
        scroll::{self, Area},
        table::Step,
    },
    harness_support,
};
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// The bits of the fold cards in `ParametersModel.stone_folds`.
const EDGES: i32 = 2;
const CLARITY: i32 = 4;
const STRUCTURE: i32 = 8;

/// How far along its width a slider is dragged: far enough to see, small enough to stay subtle.
const NUDGE: f32 = 0.35;

/// The Girdle Width the lesson's example types, in millimeters.
const WIDTH_TEXT: &str = "8";
const WIDTH_MM: f64 = 8.0;

/// Opens the Stone tab with its card `label` (bit `bit`) open.
fn card(op: &mut dyn Operator, label: &str, bit: i32) -> Result<(), String> {
    panel::show_tab(op, STONE)?;
    panel::open_fold(op, label, bit)
}

/// Scrolls to and presses the side panel's control `label` of the role `role`.
fn press_choice(op: &mut dyn Operator, label: &str, role: AccessibleRole) -> Result<(), String> {
    panel::press_in_panel(op, Control::named(label).role(role).inside_component(PANEL))
}

/// Drags the Inclusion Haze slider to the right.
pub(super) fn haze(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    card(op, "Clarity", CLARITY)?;
    let ui = op.ui();
    let settings = ui.global::<SettingsModel>();
    let before = settings.get_inclusion_sigma_s();
    panel::drag_slider_by(op, "Inclusion Haze", NUDGE)?;
    if settings.get_inclusion_sigma_s() > before {
        op.credit("SettingsModel.stone_inclusion_edited");
        Ok(())
    } else {
        Err("dragging Inclusion Haze did not raise its value".into())
    }
}

/// Switches Frosted Girdle on.
pub(super) fn girdle_frosted(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    card(op, "Girdle & Edges", EDGES)?;
    let ui = op.ui();
    let settings = ui.global::<SettingsModel>();
    if settings.get_girdle_frosted() {
        return Err("Frosted Girdle is on before the lesson presses it".into());
    }
    press_choice(op, "Frosted Girdle", AccessibleRole::Checkbox)?;
    if settings.get_girdle_frosted() {
        op.credit("SettingsModel.girdle_frosted_changed");
        Ok(())
    } else {
        Err("pressing Frosted Girdle did not switch it on".into())
    }
}

/// Drags the Edge Rounding slider to the right.
pub(super) fn edge_rounding(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    card(op, "Girdle & Edges", EDGES)?;
    let ui = op.ui();
    let settings = ui.global::<SettingsModel>();
    let before = settings.get_edge_rounding_radius();
    panel::drag_slider_by(op, "Edge Rounding", NUDGE)?;
    if settings.get_edge_rounding_radius() > before {
        op.credit("SettingsModel.edge_rounding_changed");
        Ok(())
    } else {
        Err("dragging Edge Rounding did not raise its value".into())
    }
}

/// Types a Girdle Width under SIZE and presses Enter.
pub(super) fn girdle_width(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    panel::show_tab(op, STONE)?;
    let field = Control::named("Girdle Width in Millimeters")
        .role(AccessibleRole::TextInput)
        .inside_component("StoneTab");
    scroll::reveal(op, field, Area::FirstIn(PANEL))?;
    op.type_into(field, WIDTH_TEXT)?;
    op.keys("Return")?;
    let ui = op.ui();
    let editor = ui.global::<EditorModel>();
    let limit = op.timeout();
    if op.wait(limit, &mut || {
        editor
            .get_design_girdle_diameter_text()
            .parse::<f64>()
            .is_ok_and(|width| (width - WIDTH_MM).abs() < 0.001)
    }) {
        op.credit("EditorModel.commit_stone_width");
        Ok(())
    } else {
        Err("Enter did not set the Girdle Width in the design".into())
    }
}

/// Presses the silk preset `name` of the Clarity card.
fn press_preset(op: &mut dyn Operator, name: &str) -> Result<(), String> {
    card(op, "Clarity", CLARITY)?;
    press_choice(op, name, AccessibleRole::Button)?;
    let ui = op.ui();
    if ui
        .global::<RenderEffectsModel>()
        .get_inclusion_preset()
        .as_str()
        == name
    {
        op.credit("RenderEffectsModel.inclusion_preset_chosen");
        Ok(())
    } else {
        Err(format!("pressing {name} did not choose that preset"))
    }
}

/// Chooses the Star Silk preset.
pub(super) fn star_silk(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    let ui = op.ui();
    if !ui
        .global::<RenderEffectsModel>()
        .get_inclusion_preset()
        .is_empty()
    {
        return Err("a silk preset is chosen before the lesson chooses one".into());
    }
    press_preset(op, "Star Silk")
}

/// Set Silk Turn, a drag of the Silk Turn slider and Show Silk Directions.
pub(super) fn turn_silk(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    card(op, "Clarity", CLARITY)?;
    let ui = op.ui();
    let model = ui.global::<RenderEffectsModel>();
    if !model.get_inclusion_turn_set() {
        press_choice(op, "Set Silk Turn", AccessibleRole::Checkbox)?;
        let limit = op.timeout();
        if !op.wait(limit, &mut || model.get_inclusion_turn_set()) {
            return Err("Set Silk Turn did not switch the turn on".into());
        }
    }
    panel::drag_slider_by(op, "Silk Turn", NUDGE)?;
    if model.get_inclusion_turn_deg() <= 0.5 {
        return Err("dragging Silk Turn did not turn the silk".into());
    }
    if !model.get_show_silk_directions() {
        press_choice(op, "Show Silk Directions", AccessibleRole::Checkbox)?;
    }
    if model.get_show_silk_directions() {
        op.credit("RenderEffectsModel.inclusions_edited");
        Ok(())
    } else {
        Err("Show Silk Directions did not switch on".into())
    }
}

/// Chooses `name` in the Stone tab's Material list with the keys, like a learner with the list
/// open.
fn choose_material(op: &mut dyn Operator, name: &str) -> Result<(), String> {
    panel::show_tab(op, STONE)?;
    let ui = op.ui();
    let editor = ui.global::<EditorModel>();
    let options = editor.get_material_combo_options();
    let wanted = (0..options.row_count())
        .find(|&at| {
            options
                .row_data(at)
                .is_some_and(|option| option.trim().eq_ignore_ascii_case(name))
        })
        .and_then(|at| i32::try_from(at).ok())
        .ok_or_else(|| format!("{name} is not in the Material list"))?;
    let start = editor.get_material_combo_index();
    if start == wanted {
        return Ok(());
    }
    panel::press_in_panel(
        op,
        Control::named("Material")
            .role(AccessibleRole::Combobox)
            .inside_component("StoneTab"),
    )?;
    // Every arrow key of the open list applies the material at once, so each press waits for
    // the list to follow it. A list that did not take the key is closed: the combo itself then
    // has the focus, and its arrow keys select the same way.
    let mut escaped = false;
    for _ in 0..3 * (wanted - start).abs() + 4 {
        let current = editor.get_material_combo_index();
        if current == wanted {
            break;
        }
        op.keys(if wanted > current { "Down" } else { "Up" })?;
        if !op.wait(Duration::from_millis(600), &mut || {
            editor.get_material_combo_index() != current
        }) {
            if escaped {
                break;
            }
            escaped = true;
            op.keys("Escape")?;
        }
    }
    if !escaped {
        op.keys("Return")?;
    }
    let limit = op.timeout();
    if op.wait(limit, &mut || editor.get_material_combo_index() == wanted) {
        Ok(())
    } else {
        Err(format!("the Material list did not select {name}"))
    }
}

/// Chrysoberyl, its Crystal Axis and Second Axis, then Cat's-Eye Silk.
pub(super) fn cats_eye(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    choose_material(op, "Chrysoberyl (Yellow)")?;
    axis::turn_second_axis(op)?;
    press_preset(op, "Cat's-Eye Silk")
}

/// Opens the Play-of-Color (Schiller) card, which is named after the material's own structure.
fn structure_card(op: &mut dyn Operator) -> Result<(), String> {
    panel::show_tab(op, STONE)?;
    let ui = op.ui();
    let model = ui.global::<RenderEffectsModel>();
    let title = if model.get_structure_available() {
        model.get_structure_title().to_string()
    } else {
        "Play-of-Color".to_owned()
    };
    panel::open_fold(op, &title, STRUCTURE)
}

/// Picks the Pinfire pattern.
pub(super) fn pinfire(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    structure_card(op)?;
    press_choice(op, "Pinfire", AccessibleRole::RadioButton)?;
    let ui = op.ui();
    if ui.global::<RenderEffectsModel>().get_structure_pattern() == 0 {
        op.credit("RenderEffectsModel.structure_edited");
        Ok(())
    } else {
        Err("pressing Pinfire did not choose that pattern".into())
    }
}

/// Drags the low end of the Color Range to the right.
pub(super) fn color_range(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    structure_card(op)?;
    let ui = op.ui();
    let model = ui.global::<RenderEffectsModel>();
    let before = model.get_structure_low_nm();
    panel::drag_slider_by(op, "Color Range, Low End", 0.2)?;
    if model.get_structure_low_nm() > before + 0.5 {
        op.credit("RenderEffectsModel.structure_edited");
        Ok(())
    } else {
        Err("dragging Color Range, Low End did not move it up".into())
    }
}

/// Presses Reseed.
pub(super) fn reseed(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    structure_card(op)?;
    let ui = op.ui();
    let model = ui.global::<RenderEffectsModel>();
    let before = model.get_structure_seed();
    press_choice(op, "Reseed", AccessibleRole::Button)?;
    if model.get_structure_seed() == before {
        Err("Reseed did not draw a new seed".into())
    } else {
        op.credit("RenderEffectsModel.structure_reseed");
        Ok(())
    }
}

/// Longer than the pause after which a change of the card becomes an undo step.
const EFFECTS_COMMITTED: Duration = Duration::from_millis(600);

/// The two drags of the step that turns the stone, there and back, in logical pixels.
const TURNS: [(f32, f32); 2] = [(90.0, 20.0), (-90.0, -20.0)];

/// Turns the stone there and back, so the flash goes and comes, then draws the patches again
/// and takes that back with Ctrl+Z (the Stone tab has no Undo button).
pub(in crate::harness_routes) fn turn_and_reseed(
    op: &mut dyn Operator,
    step: Step<'_>,
) -> Result<(), String> {
    op.design_place()?;
    for by in TURNS {
        let before = harness_support::camera_pose().0;
        let start = clear_area::drag_start(&op.ui(), by)?;
        op.drag(None, start, (start.0 + by.0, start.1 + by.1))?;
        op.wait_for("dragging the picture did not turn the stone", &mut || {
            turned(before, harness_support::camera_pose().0)
        })?;
        op.pause(Pause::Result)?;
    }
    let ui = op.ui();
    let model = ui.global::<RenderEffectsModel>();
    let seed = model.get_structure_seed();
    reseed(op, step)?;
    op.pause(Pause::Result)?;
    // The undo step is written a moment after the last change of the card; an earlier Ctrl+Z
    // would take back the change before it.
    op.wait(EFFECTS_COMMITTED, &mut || false);
    op.keys("Ctrl+Z")?;
    op.wait_for("Ctrl+Z did not bring the old seed back", &mut || {
        model.get_structure_seed() == seed
    })
}

/// Drags the Coverage slider to the left.
pub(super) fn coverage(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    structure_card(op)?;
    let ui = op.ui();
    let model = ui.global::<RenderEffectsModel>();
    let before = model.get_structure_coverage();
    panel::drag_slider_by(op, "Coverage", -0.3)?;
    if model.get_structure_coverage() < before - 0.005 {
        op.credit("RenderEffectsModel.structure_edited");
        Ok(())
    } else {
        Err("dragging Coverage did not lower it".into())
    }
}
