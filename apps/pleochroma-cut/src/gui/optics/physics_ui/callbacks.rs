//! Recipe and color-picker callback registration for the physics color dialog.

use pleochroma::{
    cast::f64_to_u32,
    optics::chromophore::{Atmosphere, Growth},
};

use super::{
    Ctrl, PHYSICS_COLOR_UI, PhysicscolorModel, color, color_conflict_resolved, color_preset_chosen,
    fixed_color_picked, format_hex, hex_draft, parse_hex, pick_solve,
};
use crate::gui::optics::physics_state::STRENGTH_RANGE;

const STRENGTH_TICKS_PER_UNIT: u32 = 20;

/// The recipe-editing callbacks: amounts, fractions, view, locks, items, strength, treatments
/// and path.
pub(super) fn register_recipe_callbacks(m: &PhysicscolorModel<'_>, ctrl: &Ctrl) {
    let c = ctrl.clone();
    m.on_amount_changed(move |id, pos| {
        c.edit(|s, cat| {
            s.set_amount_pos(&id, f64::from(pos), cat);
            None
        });
    });
    let c = ctrl.clone();
    m.on_amount_released(move || {
        c.edit(|s, _| {
            s.release();
            None
        });
    });
    let c = ctrl.clone();
    m.on_fraction_changed(move |id, f| {
        c.edit(|s, cat| {
            s.set_fraction(&id, f64::from(f), cat);
            None
        });
    });
    let c = ctrl.clone();
    m.on_view_changed(move |fractions| {
        c.edit(|s, _| {
            s.view_fractions = fractions;
            None
        });
    });
    let c = ctrl.clone();
    m.on_lock_toggled(move |id| {
        c.edit(|s, _| {
            s.toggle_lock(&id);
            None
        });
    });
    let c = ctrl.clone();
    m.on_remove_item(move |id| {
        c.edit(|s, cat| {
            s.remove_item(&id, cat);
            None
        });
    });
    let c = ctrl.clone();
    m.on_add_item(move |id| {
        c.edit(|s, cat| {
            s.add_item(&id, cat);
            None
        });
    });
    let c = ctrl.clone();
    m.on_strength_changed(move |v| {
        if v.is_finite() {
            let ticks_per_unit = f64::from(STRENGTH_TICKS_PER_UNIT);
            // Slint adds its floating-point step to the previous position on arrow presses.
            // Quantize only edits, using the slider's declared 0.05 increment.
            let bounded = f64::from(v).clamp(STRENGTH_RANGE.0, STRENGTH_RANGE.1);
            let tick = f64_to_u32((bounded * ticks_per_unit).round());
            c.edit(|s, cat| {
                s.set_strength(f64::from(tick) / ticks_per_unit, cat);
                None
            });
        }
    });
    let c = ctrl.clone();
    m.on_strength_released(move || {
        c.edit(|s, _| {
            s.release();
            None
        });
    });
    let c = ctrl.clone();
    m.on_treatment_toggled(move |id, on| {
        c.edit(|s, cat| {
            s.toggle_treatment(&id, on, cat);
            None
        });
    });
    let c = ctrl.clone();
    m.on_path_changed(move |mm| {
        c.edit(|s, cat| {
            s.set_path(mm, cat);
            None
        });
    });
    let c = ctrl.clone();
    m.on_path_released(move || {
        c.edit(|s, _| {
            s.release();
            None
        });
    });
    register_growth_callbacks(m, ctrl);
}

/// The growth-chemistry callbacks: the switch, the growth and atmosphere choices, the Fermi
/// level (from the dopants or fixed) and the total amount. Their slider drags end with
/// `amount_released`, like the amounts'.
fn register_growth_callbacks(m: &PhysicscolorModel<'_>, ctrl: &Ctrl) {
    let c = ctrl.clone();
    m.on_growth_chemistry_toggled(move |on| {
        c.edit(|s, cat| {
            s.set_growth_chemistry(on, cat);
            None
        });
    });
    let c = ctrl.clone();
    m.on_growth_chosen(move |i| {
        c.edit(|s, cat| {
            s.set_growth(if i == 1 { Growth::Flux } else { Growth::Melt }, cat);
            None
        });
    });
    let c = ctrl.clone();
    m.on_atmosphere_chosen(move |i| {
        c.edit(|s, cat| {
            let atmosphere = usize::try_from(i)
                .ok()
                .and_then(|i| Atmosphere::ALL.get(i).copied());
            if let Some(atmosphere) = atmosphere {
                s.set_atmosphere(atmosphere, cat);
            }
            None
        });
    });
    let c = ctrl.clone();
    m.on_fermi_mode_chosen(move |fixed| {
        c.edit(|s, cat| {
            s.set_fermi_fixed(fixed, cat);
            None
        });
    });
    let c = ctrl.clone();
    m.on_fermi_level_changed(move |ev| {
        c.edit(|s, cat| {
            s.set_fermi_level(f64::from(ev), cat);
            None
        });
    });
    let c = ctrl.clone();
    m.on_total_changed(move |pos| {
        c.edit(|s, cat| {
            s.set_total_pos(f64::from(pos), cat);
            None
        });
    });
}

/// The pick/solve, stop and recipe choice, fantasy picker, data-update, undo/redo, template,
/// conflict and hex callbacks.
pub(super) fn register_pick_callbacks(m: &PhysicscolorModel<'_>, ctrl: &Ctrl) {
    let c = ctrl.clone();
    m.on_pick_solve(move |col| pick_solve(&c, col));
    let c = ctrl.clone();
    m.on_stop_solve(move || {
        c.edit(|s, _| {
            s.stop_solve();
            None
        });
    });
    let c = ctrl.clone();
    m.on_choose_found(move |index| {
        c.edit(|s, cat| {
            if let Ok(index) = usize::try_from(index) {
                s.choose_found(index, cat);
            }
            None
        });
    });
    let c = ctrl.clone();
    m.on_fixed_color_picked(move |r, g, b| fixed_color_picked(&c, [r, g, b]));
    let c = ctrl.clone();
    m.on_update_data(move || {
        c.edit(|s, cat| {
            s.update_data(cat);
            None
        });
    });
    let c = ctrl.clone();
    m.on_undo(move || {
        c.edit(|s, cat| {
            s.undo(cat);
            None
        });
    });
    let c = ctrl.clone();
    m.on_redo(move || {
        c.edit(|s, cat| {
            s.redo(cat);
            None
        });
    });
    let c = ctrl.clone();
    m.on_template_selected(move |name| {
        c.edit(|s, cat| {
            // Never with the editor hidden: a new host would replace the recipe it cannot show.
            if PHYSICS_COLOR_UI
                && s.is_physics()
                && let Some(host) = cat.host_for_material(&name)
            {
                s.select_host(&host.id, cat);
            }
            None
        });
    });
    let c = ctrl.clone();
    m.on_color_preset_chosen(move |idx| color_preset_chosen(&c, idx));
    let c = ctrl.clone();
    m.on_color_conflict_resolved(move |keep| color_conflict_resolved(&c, keep));
    m.on_format_hex(|c| format_hex(c).into());
    m.on_parse_hex(|text, fallback| parse_hex(&text).map_or(fallback, color));
    m.on_hex_state(|text| hex_draft(&text).code());
}
