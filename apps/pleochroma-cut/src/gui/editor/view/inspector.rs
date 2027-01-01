//! The design settings panel and the viewport material link.
//!
//! Covers [`refresh_design_settings`], the "linked to design" material sync
//! ([`sync_viewport_material_link`], which traces with
//! `pleochroma_editor::material_lookup::design_stone_material`), the material-guess badge, and
//! the Tier tab's per-facet chip row ([`push_selected_tier_chips`]).

use super::state::{
    EditorState, ScratchGroup, ScratchGroups, builtin_preset_names, index_chip_items, push_rows,
    ri_source_text,
};
use crate::{
    EditorModel, IndexChipItem, MainWindow, SettingsModel, ViewportModel,
    bridge::render_thread::{PlanesOwner, RenderContext},
    gui::{
        editor::{
            body_color_combo,
            material_lookup::{
                StoneMaterial, applied_material_guess, design_stone_material, material_guess,
            },
        },
        optics::color_variant_store::{SavedVariants, saved_variants},
        refresh_material_options,
        render::{
            physics_effects_ui::push_figures_note, render_body_color::display_rgb_for_stone,
            stone_effects,
        },
        rough_colour::material_zones::{size_relative_materials, tell_zone_problems},
        startup_settings::show_traced_material,
    },
};
use pleochroma::geometry::stone_metrics::ExternalProportions;
use pleochroma::optics::materials::{GemMaterial, variants::ColorVariant};
use pleochroma_cut_core::{Design, TierFrosting, critical_angle_deg};
use pleochroma_editor::{
    files::split_title,
    material::{design_material_index, gear_segment_of, material_title},
    printed_proportions::PrintedFigure,
    surface_finish::{TierFinish, ground_note, tier_finish},
    tier_hidden::HiddenTierValues,
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::sync::{Arc, Mutex};

mod gem_card;
use gem_card::material_identity;
pub(in crate::gui) use gem_card::push_gem_card;

/// The material-guess badge of [`refresh_design_settings`]. Split out to stay under the
/// function-length lint.
///
/// An inferred material is shown as a guess, never as a fact. When `design.material.name` is
/// `None` (an untouched `.asc` import carries only an `I`-line refractive index), the nearest
/// built-in preset within tolerance is offered as a guess, with the other close candidates in
/// the tooltip. Once a name is set, the three guess properties are cleared.
///
/// A material applied from a library entry (`EditorState::applied_library_material`) keeps the
/// badge while it is still the design's material. There is no "Set Material" button for it
/// (`material_guess_applied`), and it stays labelled as inferred.
fn push_material_guess(ui: &MainWindow, design: &Design, n_d: f64, applied: Option<&str>) {
    let guess = material_guess(design, n_d);
    let applied_guess = if guess.is_none() {
        applied_material_guess(design, n_d, applied)
    } else {
        None
    };
    ui.global::<EditorModel>()
        .set_material_guess_applied(applied_guess.is_some());
    let (text, name, others) = guess.or(applied_guess).unwrap_or_default();
    ui.global::<EditorModel>()
        .set_material_guess_text(text.into());
    ui.global::<EditorModel>()
        .set_material_guess_name(name.into());
    ui.global::<EditorModel>()
        .set_material_guess_other_candidates_text(others.into());
}

/// The material the design traces as, or the refusal's sentence for the cutter. A refusal
/// carries no stone: nothing else stands in for it (the viewport suspends tracing on the
/// sentence, [`RenderContext::material_unresolved`]).
pub(in crate::gui::editor) fn traced_stone(
    design: &Design,
    custom: &[GemMaterial],
) -> Result<StoneMaterial, String> {
    design_stone_material(design, custom).map_err(|problem| problem.sentence())
}

/// The picture's readout for a design's body color: the traced material's name with the
/// color's label (`Sapphire (Yellow)`), or `""` when the design sets no color or nothing traces
/// (`stone` is the refusal). It names the same stone as
/// `sync_viewport_material_link`, computed whether or not the viewport is linked. A custom
/// color's hex is taken at the design's own girdle width (`0.0` = not set), like the toolbar
/// swatch. The width is read from the design being shown, not from the render context.
fn body_color_readout(design: &Design, stone: Result<&StoneMaterial, &String>) -> String {
    let stone_width_mm = pleochroma::cast::f64_to_f32(design.girdle_diameter_mm.unwrap_or(0.0));
    let rgb = design.material.body_color_override;
    // A color variant is named by its own label (`Sapphire (Padparadscha)`); the legacy colors
    // keep their preset label or on-screen hex.
    let is_variant = design.material.color_variant_override.is_some();
    design
        .material
        .color_label()
        .map_or_else(String::new, |color| {
            let Ok(stone) = stone else {
                return String::new();
            };
            let name = stone.name();
            rgb.filter(|rgb| !is_variant && body_color_combo::is_custom(Some(*rgb)))
                .map_or_else(
                    || format!("{name} ({color})"),
                    |rgb| {
                        // A custom color is named by its on-screen hex, not just "custom color".
                        let [r, g, b] = display_rgb_for_stone(rgb, stone_width_mm);
                        format!("{name} (Custom #{r:02x}{g:02x}{b:02x})")
                    },
                )
        })
}

/// Whether the design's material is a custom material whose color is a physics recipe -- the
/// explicit `RenderContext::custom_material_physics` list, never inferred from the bands.
fn is_physics_material(design: &Design, ctx: &RenderContext) -> bool {
    design.material.name.as_deref().is_some_and(|name| {
        ctx.custom_material_physics
            .iter()
            .any(|n| n.eq_ignore_ascii_case(name))
    })
}

/// Whether the design's material has color zones and gets its body color from them.
fn is_zoned_material(design: &Design, ctx: &RenderContext) -> bool {
    pleochroma_editor::material_pick::is_zoned_design(design, &ctx.custom_materials)
}

/// The chip color of a row: transparent for a row that has none.
fn swatch_color(rgb: Option<[u8; 3]>) -> slint::Color {
    rgb.map_or_else(
        || slint::Color::from_argb_u8(0, 0, 0, 0),
        |[r, g, b]| slint::Color::from_rgb_u8(r, g, b),
    )
}

/// The Material list's row, the material's name and the index override, as the design has them.
/// While the list asks for a custom index (`pending`), it stands on its last row and the field
/// is blank.
pub(in crate::gui::editor) fn push_material_row(
    ui: &MainWindow,
    design: &Design,
    options: &[String],
    pending: bool,
) {
    let model = ui.global::<EditorModel>();
    let material = &design.material;
    let row = if pending {
        i32::try_from(options.len().saturating_sub(1)).unwrap_or(i32::MAX)
    } else {
        design_material_index(material, options)
    };
    model.set_material_combo_index(row);
    model.set_material_title(material_title(material).into());
    model.set_custom_ri_pending(pending);
    model.set_custom_ri_set(
        material.name.is_none() && material.refractive_index_override.is_some(),
    );
    let index_override = material.refractive_index_override.filter(|_| !pending);
    model.set_design_ri_override_text(
        index_override
            .map_or_else(String::new, |v| format!("{v:.4}"))
            .into(),
    );
}

/// The color combo half of [`refresh_design_settings`]. The option list is the keyed list of
/// [`body_color_combo::shown_colors`]: the material's own color, its color variants, the
/// presets and the trailing "Custom..." entry. The labels are pushed only when the list
/// changed; swatches and tooltips are pushed every time. The selected index is written every
/// time: only Rust writes it. `readout` (see [`body_color_readout`]) is always pushed, and
/// `swatch` is the design's color face up.
fn push_body_color_fields(
    ui: &MainWindow,
    design: &Design,
    readout: String,
    (physics_material, zoned_material): (bool, bool),
    shown: &body_color_combo::ShownColors,
    swatch: Option<[u8; 3]>,
) {
    let model = ui.global::<EditorModel>();
    let labels: Vec<SharedString> = shown
        .items
        .iter()
        .map(|item| SharedString::from(item.label.as_str()))
        .collect();
    let current = model.get_body_color_options();
    let list_unchanged = current.row_count() == labels.len()
        && current
            .iter()
            .zip(labels.iter())
            .all(|(shown_now, new)| shown_now == *new);
    if !list_unchanged {
        model.set_body_color_options(ModelRc::new(VecModel::from(labels)));
    }
    // The swatch chip and the tooltip of each row (a combo row has neither of its own). The
    // lists keep their model objects, so the Stone tab's color tiles are not built again.
    let swatches: Vec<slint::Color> = shown
        .items
        .iter()
        .map(|item| swatch_color(item.swatch_rgb()))
        .collect();
    push_rows(&model.get_body_color_swatches(), swatches, |new| {
        model.set_body_color_swatches(new);
    });
    let across: Vec<slint::Color> = shown.across.iter().map(|&rgb| swatch_color(rgb)).collect();
    push_rows(&model.get_body_color_swatches_across(), across, |new| {
        model.set_body_color_swatches_across(new);
    });
    let tips: Vec<SharedString> = shown
        .items
        .iter()
        .map(|item| SharedString::from(item.tooltip.as_str()))
        .collect();
    push_rows(&model.get_body_color_tips(), tips, |new| {
        model.set_body_color_tips(new);
    });
    model.set_body_color_index(i32::try_from(shown.selected).unwrap_or(0));
    model.set_design_color_swatch(swatch_color(swatch));
    // A legacy single color on a pleochroic material keeps rendering as saved. The Stone tab
    // says so and offers "Convert...".
    model.set_body_color_legacy_note(shown.legacy_note);
    // A snapshot of a saved variant that was edited since: "Variant Changed: Update".
    model.set_body_color_variant_stale(shown.stale_variant);
    model.set_body_color_readout(readout.into());
    // The override replaces the whole absorption tensor, so a physics material greys it out.
    // One already set (a color variant included) gets a warning instead.
    model.set_design_material_is_physics(physics_material);
    // A zoned material's color is its zones: the override is ignored for it, so the control is
    // greyed out with a note (the Stone tab) instead of silently doing nothing.
    model.set_design_material_is_zoned(zoned_material);
    model.set_physics_override_conflict(
        physics_material && design.material.has_body_color_override(),
    );
}

/// What the color rows of the Stone tab show for the open design.
struct BodyColorView {
    shown: body_color_combo::ShownColors,
    readout: String,
    physics: bool,
    zoned: bool,
}

/// The color rows of the design: the combo's keyed list, the picture's readout and whether the
/// material is a physics or a zoned one.
fn body_color_view(
    state: &EditorState,
    ctx: &RenderContext,
    saved: &[ColorVariant],
    stone: Result<&StoneMaterial, &String>,
) -> BodyColorView {
    let design = &state.design;
    let shown = body_color_combo::shown_colors(
        &state.body_color_list,
        design,
        &ctx.custom_materials,
        saved,
    );
    let zoned = is_zoned_material(design, ctx);
    // A zoned material ignores the override, so the readout never names a color it lacks.
    let readout = if zoned {
        String::new()
    } else {
        body_color_readout(design, stone)
    };
    BodyColorView {
        shown,
        readout,
        physics: is_physics_material(design, ctx),
        zoned,
    }
}

/// The window's saved variants of the design's material; nothing is looked up without one.
fn saved_for(ui: &MainWindow, design: &Design, custom: &[GemMaterial]) -> SavedVariants {
    body_color_combo::host_material(design, custom)
        .map_or_else(SavedVariants::default, |host| saved_variants(ui, &host.name))
}

/// Pushes the color rows of the Stone tab again, for a saved list that landed.
pub(in crate::gui::editor) fn refresh_body_colors(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    state: &EditorState,
) {
    let custom = RenderContext::custom_catalog(render_ctx);
    let saved = saved_for(ui, &state.design, &custom);
    let stone = traced_stone(&state.design, &custom);
    let view = body_color_view(
        state,
        &RenderContext::lock(render_ctx),
        &saved.list,
        stone.as_ref(),
    );
    let swatch = body_color_combo::design_swatch(&state.design, &custom, &view.shown);
    push_body_color_fields(
        ui,
        &state.design,
        view.readout,
        (view.physics, view.zoned),
        &view.shown,
        swatch,
    );
}

/// Pushes the design settings panel: the material combo, the refractive index and critical
/// angle readouts, and the gear, symmetry and mirror fields. While "linked to design" is on,
/// it also syncs the viewport's render material and its displayed selection. Used by
/// [`super::panel::refresh_editor_panel_from_solve_with`] and
/// [`super::panel_stale::push_stale_content`].
///
/// The sync is gated on `viewport_material_linked` alone, so a display override made while
/// unlinked is never overwritten.
///
/// Returns the design's effective refractive index, which `tier_items` and
/// `tier_items_stale_with_last_solved` reuse for the per-tier margin column.
///
/// `delta` (from [`EditorState::record_scratch_push`], computed once by the caller) gates the
/// gear, symmetry and detail field pushes separately, so an edit that changed only one of
/// them does not reseed the others and discard typing in progress. The material row is written on
/// every refresh.
pub(in crate::gui::editor) fn refresh_design_settings(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    state: &EditorState,
    delta: ScratchGroups,
) -> f64 {
    let design = &state.design;

    // The stone width comes first: a new width rescales the color zones of the custom
    // materials, and with them the stone resolved below.
    push_stone_fields(ui, render_ctx, design);
    let custom = RenderContext::custom_catalog(render_ctx);
    // Before the link, which looks the traced material up in the view's list. No lock is held:
    // the list's setters run handlers.
    sync_view_material_options(ui, &custom);
    // The saved variants come from the window's own lists; the look is done before the lock,
    // which the render thread takes every frame.
    let saved = saved_for(ui, design, &custom);
    // The `RenderContext` lock (the render thread takes it every frame) is held only in this
    // block, not across the pushes below, which need only `design` and `ui`.
    let (n_d, options, view, traced_name, c_axis_available) = {
        let stone = traced_stone(design, &custom);
        let mut ctx = RenderContext::lock(render_ctx);
        let view = body_color_view(state, &ctx, &saved.list, stone.as_ref());
        // Unlike `effective_refractive_index`, this also resolves a custom material by name.
        let n_d = design.effective_refractive_index_with(&ctx.custom_materials);
        push_material_figures(ui, design, &ctx);
        // Custom materials can change any time, independently of `design`, so the option
        // list is refreshed every time.
        let options = state.material_combo_options(&ctx.custom_materials);
        // The design's own traced material, published ahead of the link gate so "Preview as..."
        // can tell the design's material from another one even while a preview is running
        // (`ctx.material_name` is then the preview's).
        ui.global::<ViewportModel>().set_design_material_name(
            stone.as_ref().map_or("", StoneMaterial::name).into(),
        );
        let traced_name = sync_viewport_material_link(ui, &mut ctx, design, &stone);
        let c_axis_available = traced_c_axis_available(&ctx);
        drop(ctx);
        (n_d, options, view, traced_name, c_axis_available)
    };
    let swatch = body_color_combo::design_swatch(design, &custom, &view.shown);
    push_body_color_fields(
        ui,
        design,
        view.readout,
        (view.physics, view.zoned),
        &view.shown,
        swatch,
    );
    // Set only after the `render_ctx` guard above is dropped -- see
    // `sync_viewport_material_link`'s own doc comment.
    if let Some(name) = traced_name {
        show_traced_material(ui, &name);
    }
    // The Crystal Axis controls follow the material the view traces: a design switched from
    // an isotropic material to an anisotropic one must offer them (and the reverse).
    ui.global::<SettingsModel>()
        .set_c_axis_override_available(c_axis_available);
    // The Stone tab's Inclusions and Play-of-Color groups follow the traced material too.
    crate::gui::render::physics_effects_ui::refresh(ui, render_ctx);
    push_figures_note(ui, design);
    push_material_options(ui, &options);
    push_material_row(ui, design, &options, state.custom_ri_pending());
    ui.global::<EditorModel>()
        .set_effective_ri_text(format!("{n_d:.4}").into());
    ui.global::<EditorModel>()
        .set_critical_angle_text(format!("{:.2}\u{b0}", critical_angle_deg(n_d)).into());
    push_material_guess(ui, design, n_d, state.applied_library_material.as_deref());
    push_sheet_fields(ui, state, delta);

    n_d
}

/// The refractive index source and the Stone tab's figures of the design's material.
fn push_material_figures(ui: &MainWindow, design: &Design, ctx: &RenderContext) {
    let model = ui.global::<EditorModel>();
    model.set_ri_source_text(ri_source_text(&design.material, &ctx.custom_materials).into());
    let (family, dispersion, dispersion_tip) = material_identity(design, ctx);
    model.set_material_family_text(family.into());
    model.set_material_dispersion_text(dispersion.into());
    model.set_material_dispersion_tip(dispersion_tip.into());
    push_gem_card(
        ui,
        design.material.name.as_deref(),
        &ctx.custom_materials,
        &ctx.custom_material_gem_data,
        &ctx.custom_material_specific_gravity,
    );
}

/// The stone width and render effects are the design's own, preview or not: syncs the render
/// context from the design, pushes the Stone tab's controls when they differ and no live edit
/// waits to commit, follows a width change (size sentences, swatches) and tells of zones that
/// do not fit the width.
/// It touches no solve state, so it also serves a commit that changed nothing.
pub(in crate::gui::editor) fn push_stone_fields(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    design: &Design,
) {
    let pending = stone_effects::live_edit_pending(ui);
    let stone = {
        let mut ctx = RenderContext::lock(render_ctx);
        sync_stone_from_design(&mut ctx, design, pending)
    };
    publish_stone_fields(ui, render_ctx, design, pending, stone);
}

/// Publishes the controls for a stone sync after the render context's lock has been released.
pub(in crate::gui::editor) fn publish_stone_fields(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    design: &Design,
    pending: bool,
    stone: StoneSync,
) {
    if !pending
        && (stone.effects_applied
            || stone_effects::effects_from_controls(ui, &design.render_effects)
                != design.render_effects)
    {
        stone_effects::push_effects_to_controls(ui, &design.render_effects);
    }
    if stone.width_changed {
        // The panels say what the design's width is; the design is the only place it is edited.
        let girdle_mm = pleochroma::cast::f64_to_f32(design.girdle_diameter_mm.unwrap_or(0.0));
        crate::gui::render::stone_width::push_shown_width(ui, girdle_mm);
        // The toolbar swatches show the color at this size: `EditorModel.render_color_key` follows.
        let editor = ui.global::<EditorModel>();
        editor.set_stone_width_pulse(editor.get_stone_width_pulse().wrapping_add(1));
    }
    if stone.effects_applied {
        // Color patterns that follow the Crystal Axis turn with the design's axis.
        crate::gui::color_pattern::follow::axis_applied(render_ctx);
    }
    tell_zone_problems(ui, render_ctx);
}

/// Refreshes the view's material list when the materials held differ from it. An open or a
/// close adds or removes the design's own material without any save or delete in the editor.
fn sync_view_material_options(ui: &MainWindow, custom: &[GemMaterial]) {
    let names = pleochroma_editor::material::render_material_options(custom);
    let shown = ui.global::<ViewportModel>().get_material_options();
    let unchanged = shown.row_count() == names.len()
        && shown
            .iter()
            .zip(&names)
            .all(|(current, new)| current == new.as_str());
    if !unchanged {
        refresh_material_options(ui, custom);
    }
}

/// Pushes the material combo's option list.
fn push_material_options(ui: &MainWindow, options: &[String]) {
    // `options` is cached by `EditorState::material_combo_options`. Push a new model only
    // when the list differs, since a new model resets the combo box rows.
    let current_options = ui.global::<EditorModel>().get_material_combo_options();
    let unchanged = current_options.row_count() == options.len()
        && current_options
            .iter()
            .zip(options.iter())
            .all(|(current, new)| current == new.as_str());
    if !unchanged {
        ui.global::<EditorModel>()
            .set_material_combo_options(ModelRc::new(VecModel::from(
                options
                    .iter()
                    .cloned()
                    .map(SharedString::from)
                    .collect::<Vec<_>>(),
            )));
    }
}

/// Sets the New Design dialog's material list, so it is not a literal kept in step with
/// `builtin_preset_names` in Slint. The list is constant: it is set once, at the window's setup.
pub(in crate::gui::editor) fn push_new_material_options(ui: &MainWindow) {
    ui.global::<EditorModel>()
        .set_new_material_options(ModelRc::new(VecModel::from(
            builtin_preset_names()
                .into_iter()
                .map(SharedString::from)
                .collect::<Vec<_>>(),
        )));
}

/// Writes the design's stored printed proportions into the five chip texts of the Design sheet.
pub(in crate::gui::editor) fn push_printed_proportions(
    ui: &MainWindow,
    printed: Option<&ExternalProportions>,
) {
    let model = ui.global::<EditorModel>();
    model.set_printed_vol_w3_text(PrintedFigure::VolW3.text(printed).into());
    model.set_printed_lw_text(PrintedFigure::Lw.text(printed).into());
    model.set_printed_cw_text(PrintedFigure::Cw.text(printed).into());
    model.set_printed_pw_text(PrintedFigure::Pw.text(printed).into());
    model.set_printed_hw_text(PrintedFigure::Hw.text(printed).into());
}

/// The gear, symmetry, header/footnote and printed-proportion scratch pushes, each gated on its
/// own `delta` flag so an edit that changed one never re-seeds (and discards typing in) the
/// others.
fn push_sheet_fields(ui: &MainWindow, state: &EditorState, delta: ScratchGroups) {
    let design = &state.design;
    if delta.changed(ScratchGroup::Printed) {
        push_printed_proportions(ui, state.session.printed_proportions().as_ref());
    }
    if delta.changed(ScratchGroup::Gear) {
        let model = ui.global::<EditorModel>();
        model.set_gear_teeth(design.meta.gear_teeth);
        model.set_gear_segment(gear_segment_of(design.meta.gear_teeth));
        model.set_gear_custom_text(design.meta.gear_teeth.to_string().into());
    }
    if delta.changed(ScratchGroup::Symmetry) {
        ui.global::<EditorModel>()
            .set_symmetry_order_text(design.meta.symmetry_order.to_string().into());
        ui.global::<EditorModel>().set_mirror(design.meta.mirror);
        // A typed-but-unapplied preview no longer matches the reseeded design, so it is cleared.
        ui.global::<EditorModel>()
            .set_symmetry_preview_text("".into());
        ui.global::<EditorModel>()
            .set_symmetry_preview_refused(false);
    }
    if delta.changed(ScratchGroup::Meta) {
        // The title is the first header that is no marker; the other lines, markers included,
        // are in the multiline editor.
        let (title, extra_headers) = split_title(&design.meta.headers);
        ui.global::<EditorModel>().set_design_title(title.into());
        ui.global::<EditorModel>()
            .set_design_extra_headers(extra_headers.join("\n").into());
        ui.global::<EditorModel>()
            .set_design_footnotes(design.meta.footnotes.join("\n").into());
        ui.global::<EditorModel>()
            .set_design_gear_index_offset(format!("{}", design.meta.gear_index_offset).into());
    }
}

/// The viewport's material sync, which runs while the view follows the design (not while a
/// material preview is on). The stone width and effects are synced by
/// [`sync_stone_from_design`]. Split out to stay under the function-length lint.
///
/// Returns `None` while the view does not follow the design, else the traced name, `""` for a
/// refusal. It is returned rather than shown here: the name has a `changed` handler that reads
/// the library, and the caller holds the `render_ctx` lock across this call, which would stall
/// the render thread. The caller shows the name after dropping the lock.
#[must_use]
pub(in crate::gui::editor) fn sync_viewport_material_link(
    ui: &MainWindow,
    ctx: &mut RenderContext,
    design: &Design,
    stone: &Result<StoneMaterial, String>,
) -> Option<String> {
    // A library design or a job stone on the viewport is not this design's picture: never
    // sync it.
    if matches!(
        ctx.planes_owner,
        PlanesOwner::Catalogue { .. } | PlanesOwner::Job { .. }
    ) || !ui.global::<ViewportModel>().get_viewport_material_linked()
    {
        return None;
    }
    let (name, unresolved, resolved) = match stone {
        Ok(stone) => (
            stone.name().to_owned(),
            None,
            Some(stone.rendered(design.girdle_diameter_mm.unwrap_or(7.0))),
        ),
        Err(sentence) => (String::new(), Some(sentence.clone()), None),
    };
    if ctx.material_unresolved != unresolved {
        ctx.material_unresolved.clone_from(&unresolved);
        ctx.dirty = true;
    }
    // The resolved material itself, not only its name: `material_override` is what the
    // tracer, the HUD metrics, the tilt sweep and the hover preview use before a name lookup.
    //
    // It is keyed on `name`, the material the design is traced as, and not on the raw
    // `design.material`. A raw selection with no name falls back to diamond in
    // `MaterialSelection::resolve`, and that override would then beat the name. Here
    // `design_stone_material` refuses instead, so the name and the override always describe
    // the same stone (both come from the one `StoneMaterial`). The body-color variant is
    // carried in the override, while `material_name` stays the species.
    if ctx.material_override != resolved {
        ctx.material_override = resolved;
        ctx.dirty = true;
    }
    if ctx.material_name != name {
        // Cloned, not moved: `name` is returned. `clone_from` reuses the existing
        // allocation instead of dropping it for a fresh one.
        ctx.material_name.clone_from(&name);
        ctx.dirty = true;
    }
    // The displayed name follows the traced material on every refresh, so it never
    // shows a material the trace no longer uses.
    Some(name)
}

/// Whether the material the view traces now has a crystal axis to orient: the design sync's
/// `material_override` when it set one, else the traced name looked up like the render does.
pub(in crate::gui::editor) fn traced_c_axis_available(ctx: &RenderContext) -> bool {
    ctx.base_material().is_some_and(crate::gui::is_c_axis_override_available)
}

/// What [`sync_stone_from_design`] changed.
#[derive(Clone, Copy)]
pub(in crate::gui::editor) struct StoneSync {
    /// The stone width moved (the size sentences and the swatches follow).
    pub width_changed: bool,
    /// The design's effects were pushed into the render context.
    pub effects_applied: bool,
}

/// Makes the render context's stone width and render effects the design's own. Unlike the
/// material, they follow the design whether or not a material preview is on, so there is one
/// stone width, `design.girdle_diameter_mm`.
///
/// The effects are left alone while a Stone-tab control waits to commit its change to the design
/// ([`stone_effects::live_edit_pending`]), so a refresh during a slider drag does not take the
/// slider's value back. The caller pushes the controls after dropping the context lock.
#[must_use]
pub(in crate::gui::editor) fn sync_stone_from_design(
    ctx: &mut RenderContext,
    design: &Design,
    pending_effect_edit: bool,
) -> StoneSync {
    // A library design or a job stone on the viewport keeps its own view-only width and
    // effects.
    if matches!(
        ctx.planes_owner,
        PlanesOwner::Catalogue { .. } | PlanesOwner::Job { .. }
    ) {
        return StoneSync {
            width_changed: false,
            effects_applied: false,
        };
    }
    // 0.0 = not set in the design: the render assumes the 7 mm the built-in colors are tuned for.
    let stone_width_mm = pleochroma::cast::f64_to_f32(design.girdle_diameter_mm.unwrap_or(0.0));
    let width_changed = (ctx.stone_width_mm - stone_width_mm).abs() > f32::EPSILON;
    if width_changed {
        ctx.stone_width_mm = stone_width_mm;
        ctx.dirty = true;
    }
    // Always, not only when the width moved: a job on the picture may have had another width.
    size_relative_materials(ctx);
    let effects_applied =
        !pending_effect_edit && !stone_effects::context_matches(ctx, &design.render_effects);
    if effects_applied {
        stone_effects::apply_effects_to_context(ctx, &design.render_effects);
    }
    StoneSync {
        width_changed,
        effects_applied,
    }
}

/// Builds the per-facet chip row for the tier loaded in the Tier tab
/// (`EditorModel.selected_tier_index`; empty for "Add Tier" or an out-of-range value).
/// It is built on the UI thread for that one tier only, because [`crate::EditorTierItem`]
/// is built on a background thread and must be `Send`.
#[must_use]
fn selected_tier_chips(design: &Design, selected_tier_index: i32) -> Vec<IndexChipItem> {
    let Some(index) = usize::try_from(selected_tier_index).ok() else {
        return Vec::new();
    };
    let Some(tier) = design.tiers.get(index) else {
        return Vec::new();
    };
    let frosting = design.tier_frosting(index);
    let mut chips = index_chip_items(&tier.indices, &tier.detached);
    if let Some(frosting) = frosting {
        // A chip's position is the tier's own `f64` rounded to `f32`, so match by position
        // in the tier's index list rather than by value. Positions are compared on the
        // wheel, so 0 and the gear are one tooth.
        let gear = f64::from(design.meta.gear_teeth_abs().max(1));
        for (chip, &stored) in chips.iter_mut().zip(&tier.indices) {
            chip.frosted = frosting.covers_on_gear(stored, gear);
        }
    }
    chips
}

/// The number `EditorModel.selected_tier_finish` holds for `finish`.
const fn finish_index(finish: TierFinish) -> i32 {
    match finish {
        TierFinish::Polished => 0,
        TierFinish::Frosted => 1,
        TierFinish::Ground => 2,
    }
}

/// Pushes the selected tier's chips, finish and hidden values into `EditorModel`.
/// Called after every change of the selected tier: a refresh, a stale refresh and a plain
/// row or facet click.
pub(in crate::gui::editor) fn push_selected_tier_chips(ui: &MainWindow, state: &EditorState) {
    let selected = ui.global::<EditorModel>().get_selected_tier_index();
    // How the loaded tier is finished (the Finish switch), and whether only some facets are
    // frosted (a note under it; the chips mark which).
    let loaded = usize::try_from(selected)
        .ok()
        .filter(|&index| index < state.design.tiers.len());
    let frosting = loaded.and_then(|index| state.design.tier_frosting(index));
    let finish = loaded.map_or(TierFinish::Polished, |index| {
        tier_finish(&state.design, index)
    });
    ui.global::<EditorModel>()
        .set_selected_tier_finish(finish_index(finish));
    let note = loaded.map_or_else(String::new, |index| ground_note(&state.design, index));
    ui.global::<EditorModel>()
        .set_selected_tier_ground_note(note.into());
    ui.global::<EditorModel>().set_selected_tier_hides_values(
        loaded.is_some_and(|index| HiddenTierValues::of(&state.design, index).in_use()),
    );
    ui.global::<EditorModel>()
        .set_selected_tier_frosted_partly(matches!(frosting, Some(TierFrosting::Facets(_))));
    let chips = selected_tier_chips(&state.design, selected);
    push_rows(
        &ui.global::<EditorModel>().get_selected_tier_chips(),
        chips,
        |model| ui.global::<EditorModel>().set_selected_tier_chips(model),
    );
    // The Surface Finish section of the same tier (`SurfaceModel`).
    crate::gui::editor::callbacks::publish_selected_tier(ui, &state.design);
    // The Meet Point row and the Pick Meet pill of the same tier.
    crate::gui::editor::manipulate::publish_meet_pick_row(ui, state);
}

#[cfg(test)]
mod tests;
