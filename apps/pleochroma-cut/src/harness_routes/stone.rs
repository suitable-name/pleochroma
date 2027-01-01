//! The crystal axis and the stone effects, worked in the Stone tab, on the Solid view's toolbar
//! and on the handle over the stone.

mod axis;
mod effects;
pub(super) mod panel;

pub(super) use axis::{compare_axis_turns, read_doubling, show_second_axis_note};
pub(super) use effects::turn_and_reseed;

use super::{
    control::Control,
    lists,
    operator::Operator,
    scroll::{self, Area},
    table::{Route, event, goal},
};
use crate::{EditorModel, harness_effects::forms::list_place, harness_support};
use slint::{ComponentHandle, Model, SharedString};
use uiprobe::AccessibleRole;
use pleochroma_editor::guide::viewing_events::{
    CRYSTAL_AXIS_ALONG_WIDTH_CHOSEN, CRYSTAL_AXIS_AS_MATERIAL, CRYSTAL_AXIS_BEST_BLUE_CHOSEN,
    CRYSTAL_AXIS_DRAG_CANCELLED, CRYSTAL_AXIS_DRAGGED, CRYSTAL_AXIS_IN_TABLE_PLANE_CHOSEN,
    CRYSTAL_AXIS_SET_FOR_STONE, CRYSTAL_AXIS_SHOWN, CRYSTAL_AXIS_THROUGH_TABLE_CHOSEN,
    CRYSTAL_AXIS_VIOLET_CHOSEN, CRYSTAL_SECOND_AXIS_CHANGED, STONE_EDGE_ROUNDING_CHANGED,
    STONE_GIRDLE_FROSTED_CHANGED, STONE_HAZE_CHANGED, STONE_WIDTH_SET,
};

/// Sets the design's material with one click on its entry of the Stone tab's Material list.
///
/// # Errors
///
/// The list does not offer `name`, or the design did not take it.
pub fn choose_material(op: &mut dyn Operator, name: &str) -> Result<(), String> {
    panel::show_tab(op, panel::STONE)?;
    let ui = op.ui();
    let editor = ui.global::<EditorModel>();
    let options: Vec<SharedString> = editor.get_material_combo_options().iter().collect();
    let (place, entry) = list_place(options.iter().map(SharedString::as_str), name)
        .and_then(|place| {
            let at = usize::try_from(place).ok()?;
            Some((place, options.get(at)?))
        })
        .ok_or_else(|| format!("{name:?} is not in the Material list"))?;
    let mut applied = || {
        editor.get_material_combo_index() == place
            && harness_support::editor_stone_state()
                .and_then(|(_, material)| material)
                .is_some_and(|held| held.eq_ignore_ascii_case(name.trim()))
    };
    if applied() {
        return Ok(());
    }
    let combo = Control::named("Material")
        .role(AccessibleRole::Combobox)
        .inside_component("StoneTab");
    scroll::reveal(op, combo, Area::FirstIn(panel::PANEL))?;
    lists::pick_entry(op, combo, entry.as_str())?;
    op.wait_for(&format!("the design did not take the material {name:?}"), &mut applied)?;
    if !op.find(combo).first().is_some_and(|found| found.value.as_deref() == Some(entry.as_str())) {
        return Err(format!("the Material picker did not show {entry:?} after the choice"));
    }
    Ok(())
}

/// The routes of this group.
pub const ROUTES: &[Route] = &[
    event(STONE_HAZE_CHANGED, effects::haze),
    event(STONE_GIRDLE_FROSTED_CHANGED, effects::girdle_frosted),
    event(STONE_EDGE_ROUNDING_CHANGED, effects::edge_rounding),
    event(STONE_WIDTH_SET, effects::girdle_width),
    event(CRYSTAL_AXIS_SHOWN, axis::show_axis),
    event(CRYSTAL_AXIS_SET_FOR_STONE, axis::set_for_stone),
    event(CRYSTAL_AXIS_AS_MATERIAL, axis::as_material),
    event(CRYSTAL_AXIS_THROUGH_TABLE_CHOSEN, axis::through_table),
    event(CRYSTAL_AXIS_IN_TABLE_PLANE_CHOSEN, axis::in_table_plane),
    event(CRYSTAL_AXIS_ALONG_WIDTH_CHOSEN, axis::along_width),
    event(CRYSTAL_AXIS_BEST_BLUE_CHOSEN, axis::best_blue),
    event(CRYSTAL_AXIS_VIOLET_CHOSEN, axis::violet),
    event(CRYSTAL_SECOND_AXIS_CHANGED, axis::second_axis),
    event(CRYSTAL_AXIS_DRAGGED, axis::drag_handle),
    event(CRYSTAL_AXIS_DRAG_CANCELLED, axis::cancel_drag),
    goal("the tourmaline axis lies at zero azimuth", axis::flat_at_zero),
    goal("the tourmaline axis runs lengthwise", axis::flat_lengthwise),
    goal("the tourmaline axis lies across the width", axis::flat_across),
    goal("an inclusion preset chosen", effects::star_silk),
    goal("Silk Turn dragged", effects::turn_silk),
    goal("the Cat's-Eye Silk preset chosen", effects::cats_eye),
    goal("the Pinfire pattern chosen", effects::pinfire),
    goal("the Color Range changed", effects::color_range),
    goal("a new seed drawn", effects::reseed),
    goal("the Coverage changed", effects::coverage),
];
