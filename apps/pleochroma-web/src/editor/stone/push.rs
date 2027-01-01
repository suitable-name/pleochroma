//! Pushes the Stone tab's state (`StoneModel`, `AxisCardModel` through [`super::axis`],
//! `ClarityModel` through [`super::clarity`], `StructureCardModel` through
//! [`super::structure`] and `PatternCardModel` through [`super::pattern`]).
//!
//! The option lists of the material and color tiles, the material card texts, the RI readouts,
//! the material guess, whether the tiles are enabled, the design's own girdle width text, the
//! MATERIAL EFFECTS section's values (Frosted Girdle, Edge Rounding, Inclusion Haze and the
//! haze slider's position), the Crystal Axis card (`super::axis::push`), the Clarity card's
//! Inclusions group (`super::clarity::push`), the Play-of-Color (Schiller) card
//! (`super::structure::push`) and the Color Pattern card (`super::pattern::push`) are pushed every
//! time, as are the row of the design's own color, the Material list's row and the design's
//! own index override. The RI Override field shows the typed text while one waits, else the
//! design's index, and is written only when that differs, so the caret stays. The SIZE
//! section's scratch text is seeded by the Preform tab's push, never here.

use super::{axis, clarity, colors, material, pattern, structure};
use crate::{AppWindow, StoneModel, editor::inspector::PushCtx};
use pleochroma::render_setup::inclusion_scale;
use pleochroma_editor::{
    material::{design_material_index, design_material_options, ri_source_text},
    material_lookup::material_guess,
    material_pick::is_zoned_design,
    stone_look::design_width_text,
};
use pleochroma_web_core::{
    design_color::DesignColors, settings::axis::design_values,
    stone_tab::material_card_with_records,
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::Cell;

thread_local! {
    /// The document (`WebApp::design_epoch`) the tab last showed; `None` without one.
    static SHOWN_EPOCH: Cell<Option<u64>> = const { Cell::new(None) };
}

/// Sets `model`'s option list to `options`, only when it differs (so a combo is not reset
/// on every refresh).
fn set_options_if_changed(
    current: &ModelRc<SharedString>,
    options: &[String],
    set: impl FnOnce(ModelRc<SharedString>),
) {
    let unchanged = current.row_count() == options.len()
        && current
            .iter()
            .zip(options)
            .all(|(existing, new)| existing == new.as_str());
    if !unchanged {
        set(ModelRc::new(VecModel::from(
            options
                .iter()
                .cloned()
                .map(SharedString::from)
                .collect::<Vec<_>>(),
        )));
    }
}

/// Blank: no design is loaded.
pub fn clear(ui: &AppWindow) {
    let model = ui.global::<StoneModel>();
    SHOWN_EPOCH.set(None);
    model.set_color_picker_open(false);
    model.set_menu_open(false);
    model.set_ri_open(false);
    model.set_custom_ri_pending(false);
    model.set_custom_ri_set(false);
    model.set_design_color(slint::Color::from_argb_u8(0, 0, 0, 0));
    model.set_material_name(SharedString::new());
    model.set_family_text(SharedString::new());
    model.set_dispersion_text(SharedString::new());
    model.set_dispersion_tip(SharedString::new());
    model.set_guess_text(SharedString::new());
    model.set_guess_name(SharedString::new());
    model.set_guess_others(SharedString::new());
    model.set_effective_ri_text(SharedString::new());
    model.set_critical_angle_text(SharedString::new());
    model.set_ri_source_text(SharedString::new());
    model.set_ri_text(SharedString::new());
    model.set_design_ri_text(SharedString::new());
    model.set_ri_problem(SharedString::new());
    // The MATERIAL EFFECTS section is not drawn without a design; its cards start folded.
    model.set_frosted(false);
    model.set_edge_rounding(0.0);
    model.set_haze_sigma(0.0);
    model.set_haze_position(0.0);
    model.set_edges_folded(true);
    model.set_clarity_folded(true);
    model.set_confirming_reset(false);
    axis::clear(ui);
    clarity::clear(ui);
    structure::clear(ui);
    pattern::clear(ui);
}

/// The Material list's row and the two Custom RI flags; returns whether the question
/// "Custom RI..." is open, which keeps the list on that row and the index field blank.
fn push_material_row(model: &StoneModel<'_>, pcx: &PushCtx<'_>, options: &[String]) -> bool {
    let selection = &pcx.design.material;
    let pending = pcx
        .app
        .design
        .as_ref()
        .is_some_and(|open| material::custom_index_pending(&open.session.current_design_id()));
    model.set_material_index(if pending {
        i32::try_from(options.len().saturating_sub(1)).unwrap_or(i32::MAX)
    } else {
        design_material_index(selection, options)
    });
    model.set_custom_ri_pending(pending);
    model.set_custom_ri_set(
        selection.name.is_none() && selection.refractive_index_override.is_some(),
    );
    pending
}

/// The swatches, split halves and tooltips of the color tiles.
fn push_tiles(model: &StoneModel<'_>, design_colors: &DesignColors) {
    let swatch_bytes = design_colors.swatch_bytes();
    let swatches: Vec<slint::Color> = swatch_bytes
        .iter()
        .map(|&[r, g, b]| slint::Color::from_rgb_u8(r, g, b))
        .collect();
    model.set_color_swatches(ModelRc::new(VecModel::from(swatches)));
    // Each tile's second color: the across color of a pleochroic row (`Some` only when it
    // differs from the face-up swatch), else the swatch itself, which `color-split` leaves
    // undrawn as a split.
    let across: Vec<slint::Color> = design_colors
        .across
        .iter()
        .zip(&swatch_bytes)
        .map(|(across, swatch)| {
            let [r, g, b] = across.unwrap_or(*swatch);
            slint::Color::from_rgb_u8(r, g, b)
        })
        .collect();
    model.set_color_across(ModelRc::new(VecModel::from(across)));
    let split: Vec<bool> = design_colors
        .across
        .iter()
        .zip(&swatch_bytes)
        .map(|(across, swatch)| across.is_some_and(|rgb| rgb != *swatch))
        .collect();
    model.set_color_split(ModelRc::new(VecModel::from(split)));
    let tips: Vec<SharedString> = design_colors
        .tips()
        .into_iter()
        .map(SharedString::from)
        .collect();
    model.set_color_tips(ModelRc::new(VecModel::from(tips)));
}

/// One refresh of the Stone tab.
pub fn push(pcx: &PushCtx<'_>) {
    let model = pcx.ui.global::<StoneModel>();
    let design = pcx.design;
    // The color editor of another document has no stone any more.
    if SHOWN_EPOCH.replace(Some(pcx.app.design_epoch)) != Some(pcx.app.design_epoch) {
        model.set_color_picker_open(false);
    }

    // The material combo (built-ins, then custom materials, then "Custom RI...") follows
    // the session's custom materials; the color list is the keyed one of the design's material
    // (its variants, saved ones included, and the presets only on a one-color material).
    let options = design_material_options(pcx.custom);
    set_options_if_changed(&model.get_material_options(), &options, |m| {
        model.set_material_options(m);
    });
    let (design_colors, colors_changed) = colors::shown(design, pcx.custom);
    set_options_if_changed(&model.get_color_options(), &design_colors.labels(), |m| {
        model.set_color_options(m);
    });
    if colors_changed {
        push_tiles(&model, &design_colors);
    }
    model.set_color_legacy_note(design_colors.legacy_note);
    model.set_design_color(design_colors.design_swatch(design).map_or_else(
        || slint::Color::from_argb_u8(0, 0, 0, 0),
        |[r, g, b]| slint::Color::from_rgb_u8(r, g, b),
    ));
    // A zoned design's color comes from its zones: the tiles are grayed out with a note.
    model.set_color_enabled(!is_zoned_design(design, pcx.custom));
    // The design's own width text for the SIZE section's status sentence (never the scratch
    // text the field shares with the Preform tab).
    model.set_design_width_text(design_width_text(design.girdle_diameter_mm).into());
    let pending = push_material_row(&model, pcx, &options);
    let design_ri = design
        .material
        .refractive_index_override
        .filter(|_| !pending)
        .map_or_else(String::new, |v| format!("{v:.4}"));
    let (ri_text, ri_problem) = material::field_text(pcx.app.design_epoch, &design_ri);
    model.set_design_ri_text(design_ri.into());
    if model.get_ri_text().as_str() != ri_text {
        model.set_ri_text(ri_text.into());
    }
    model.set_ri_problem(ri_problem.into());
    // The lit tile is a fact about the design: written on every refresh.
    model.set_color_index(i32::try_from(design_colors.selected).unwrap_or(0));
    // The material card: the name, the family and dispersion lines, the effective RI and the
    // critical angle.
    let card = material_card_with_records(design, pcx.custom, &pcx.app.custom_records, pcx.n_d);
    model.set_material_name(card.name.into());
    model.set_family_text(card.family.into());
    model.set_dispersion_text(card.dispersion.into());
    model.set_dispersion_tip(card.dispersion_tip.into());
    model.set_effective_ri_text(card.effective_ri.into());
    model.set_critical_angle_text(card.critical.into());
    model.set_ri_source_text(ri_source_text(&design.material, pcx.custom).into());
    // The MATERIAL EFFECTS section: the design's own effects, with the haze slider's position
    // on the 0..=1 scale of `inclusion_scale`.
    let values = design_values(&design.render_effects);
    model.set_frosted(design.render_effects.girdle_frosted);
    model.set_edge_rounding(values.edge_rounding_radius);
    model.set_haze_sigma(values.inclusion_sigma_s);
    model.set_haze_position(inclusion_scale::sigma_s_to_position(
        values.inclusion_sigma_s,
    ));
    let (guess_text, guess_name, guess_others) =
        material_guess(design, pcx.n_d).unwrap_or_default();
    model.set_guess_text(guess_text.into());
    model.set_guess_name(guess_name.into());
    model.set_guess_others(guess_others.into());
    axis::push(pcx);
    clarity::push(pcx);
    structure::push(pcx);
    pattern::push(pcx);
}
