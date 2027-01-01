//! The view-only "Preview as..." material pick and the live material effects of the Stone tab.
//!
//! Crystal-axis orientation, inclusion haze, frosted girdle and edge rounding are applied here.
//! Render quality controls live in [`super::quality`].
//!
//! The design is the single source of truth for the stone's material, size and effects:
//!
//! * A preview material is the ONLY way the view shows another material than the design's. It
//!   starts only from the Stone tab's "Preview as..." picker (never implicitly), and
//!   "Back to Design" ends it (`editor::callbacks::tier_actions::viewport_material`).
//! * The effect controls change the picture at once (here) and a debounced commit writes the
//!   design (`viewport_material`), so a drag is smooth and costs one undo step.

use crate::gui::messages::MessageKind;
use crate::{
    CrystalAxisModel, EditorModel, LibraryModel, MainWindow, SettingsModel, ViewportModel,
    bridge::{
        preview_render::material_ri_at_sodium_d,
        render_thread::{PlanesOwner, RenderContext},
    },
    gui::{
        editor::JOB_OWNS_VIEW,
        is_c_axis_override_available,
        library::detail::refresh_row_material,
        optics::c_axis::angles_to_c_axis,
        render::{crystal_axis_ui, physics_effects_ui, render_body_color, stone_effects},
        show_toast,
        startup_settings::show_traced_material,
    },
    settings::{SettingsPersister, model::DEFAULT_MATERIAL},
};
use pleochroma::{cast::f64_to_f32, render_setup::inclusion_scale};
use pleochroma_cut_core::StoneRenderEffects;
use pleochroma_editor::crystal_axis::{self, AxisEditError};
use slint::{ComponentHandle, SharedString};
use std::sync::{Arc, Mutex};

/// Where an explicit "use this material" action ended up
/// ([`apply_explicit_material`]); the wire value of `EditorModel.apply-named-material`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::gui) enum ExplicitApply {
    /// The open design took it (or already had it) as a design edit.
    Design,
    /// A library design is on the viewport: the material became the library view selection.
    Library,
    /// The design was busy and nothing was applied (the editor already toasted the refusal).
    Busy,
    /// A render job's view shows: its material is changed in Edit Render Job, nothing was applied.
    Job,
}

impl ExplicitApply {
    /// The value the Slint callback returns.
    pub(in crate::gui) const fn code(self) -> i32 {
        match self {
            Self::Design => 0,
            Self::Library => 1,
            Self::Busy => 2,
            Self::Job => 3,
        }
    }

    /// The answer of a picture that is not the editor's design: a render job's view keeps its
    /// material, a library design takes the view selection. `None` for the editor's own picture.
    pub(in crate::gui) const fn for_picture(
        view_owner: i32,
        shows_editor_design: bool,
    ) -> Option<Self> {
        if view_owner == JOB_OWNS_VIEW {
            Some(Self::Job)
        } else if shows_editor_design {
            None
        } else {
            Some(Self::Library)
        }
    }

    /// The inverse of [`Self::code`]; anything unknown reads as the library case.
    const fn from_code(code: i32) -> Self {
        match code {
            0 => Self::Design,
            2 => Self::Busy,
            3 => Self::Job,
            _ => Self::Library,
        }
    }
}

/// After `name` changed in the list: lets the stone on the picture follow. A library row
/// resolves again, a render job keeps the material it was made with. The open design is asked
/// by the caller with `EditorModel.resync_render_material`, once the context is unlocked.
/// Returns whether the library row was resolved anew and changed.
pub(in crate::gui) fn follow_changed_material(ctx: &mut RenderContext, name: &str) -> bool {
    let row_changed = refresh_row_material(ctx);
    // Traced by name: the list already holds the new numbers.
    if ctx.material_override.is_none()
        && !matches!(ctx.planes_owner, PlanesOwner::Job { .. })
        && ctx.material_name.eq_ignore_ascii_case(name)
    {
        ctx.dirty = true;
    }
    row_changed
}

/// Makes the render trace the material called `material` and refreshes the UI values that
/// follow from it (the name the Stone tab and the preview badge show, crystal-axis availability,
/// the RI-tolerance filter's default). Returns `false`, changing nothing, when the view already
/// traces exactly that material by name.
///
/// The shared half of "Preview as..." (a design view) and of the library view's material pick.
fn trace_named_material(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    material: &str,
) -> bool {
    let mut ctx = RenderContext::lock(render_ctx);
    if ctx.material_name == material && ctx.material_override.is_none() {
        return false;
    }
    ctx.material_name = material.to_string();
    // Cleared, because `RenderContext::base_material` prefers `material_override` over the
    // name just written. The design sync sets one on every refresh.
    ctx.material_override = None;
    // A design that names no material suspends tracing outright; naming one by hand
    // is the way out of that.
    ctx.material_unresolved = None;
    ctx.dirty = true;
    // The Second Axis follows the material: only a biaxial stone has one, so a different
    // material may take or drop the design's turn while its Crystal Axis override stays.
    if ctx.c_axis_override.is_some() {
        let effects = stone_effects::effects_from_controls(
            ui,
            &pleochroma_cut_core::StoneRenderEffects::default(),
        );
        stone_effects::follow_crystal_axis(&mut ctx, &effects);
    }
    drop(ctx);
    // The Material Reference's "Preview As" picks a material that no list on screen wrote.
    show_traced_material(ui, material);
    show_traced_facts(ui, render_ctx);
    true
}

/// Shows what follows from the material the view traces.
///
/// That is whether it has a crystal axis to orient, the default of the RI filter, and, for a
/// library design, the gem card. Without a material there is no axis, the RI default stays as
/// it is and the card is hidden.
pub(in crate::gui) fn show_traced_facts(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>) {
    let (material, name, custom, gem_data, gravity) = {
        let ctx = RenderContext::lock(render_ctx);
        (
            ctx.base_material().cloned(),
            ctx.material_name.clone(),
            Arc::clone(&ctx.custom_materials),
            Arc::clone(&ctx.custom_material_gem_data),
            Arc::clone(&ctx.custom_material_specific_gravity),
        )
    };
    ui.global::<SettingsModel>().set_c_axis_override_available(
        material.as_ref().is_some_and(is_c_axis_override_available),
    );
    if let Some(material) = &material {
        ui.global::<LibraryModel>()
            .set_ri_material_default(f64_to_f32(material_ri_at_sodium_d(material)));
    }
    // The open design's own card belongs to the editor's refresh.
    if !ui.global::<ViewportModel>().get_shows_editor_design() {
        let shown = (!name.is_empty()).then_some(name.as_str());
        crate::gui::editor::push_gem_card(ui, shown, &custom, &gem_data, &gravity);
    }
}

/// Whether a "Preview as..." pick names the material the view already follows: the open design
/// is on the viewport and the pick is the design's own traced material (`design_material`, which
/// the editor refresh publishes, so it holds while a preview runs too). Such a pick starts no
/// preview -- it would only drop the design's body color and RI override and show a badge for
/// "the same" material.
fn is_designs_own_material(shows_editor_design: bool, design_material: &str, chosen: &str) -> bool {
    shows_editor_design && design_material == chosen
}

/// Remembers the material the person chose to view library designs in (the app preference
/// `selected_material`, which also seeds the next session).
fn remember_library_material(material: &str) {
    if let Some(persister) = SettingsPersister::installed_for_this_thread() {
        persister.update(|file| file.settings.selected_material = material.to_string());
    }
}

/// What the remembered material becomes when `deleted` is deleted: the default when it is the
/// remembered one, else `None` (nothing to write).
fn after_delete(remembered: &str, deleted: &str) -> Option<&'static str> {
    remembered
        .eq_ignore_ascii_case(deleted)
        .then_some(DEFAULT_MATERIAL)
}

/// Forgets `name` as the material library designs are shown in, when it is the remembered one.
pub(in crate::gui) fn forget_library_material(name: &str) {
    let Some(persister) = SettingsPersister::installed_for_this_thread() else {
        return;
    };
    let remembered = persister.snapshot().settings.selected_material;
    if let Some(replacement) = after_delete(&remembered, name) {
        persister.update(|file| replacement.clone_into(&mut file.settings.selected_material));
    }
}

/// The toast that says an edit of the design's material ended a preview of another one.
pub(in crate::gui) const VIEW_FOLLOWS_DESIGN: &str =
    "The view follows the design's material again.";

/// What a material pick is told while a render job's view shows.
pub(in crate::gui) const JOB_KEEPS_MATERIAL: &str = "This picture shows a render job. To change its material, press Edit... in the job's row of the Render Jobs window.";

/// `text`, followed by [`VIEW_FOLLOWS_DESIGN`] when the view showed a preview before the step
/// (`was_previewing`) and follows the design now: a success toast that would replace that
/// sentence carries it on.
pub(in crate::gui) fn with_view_follows(
    ui: &MainWindow,
    was_previewing: bool,
    text: String,
) -> String {
    if was_previewing && ui.global::<ViewportModel>().get_viewport_material_linked() {
        format!("{text} {VIEW_FOLLOWS_DESIGN}")
    } else {
        text
    }
}

/// An explicit "use this material" action (Save & Apply in the material editor, the planner's
/// "Use color") applied where it belongs, never as a hidden preview:
///
/// * with the open design on the viewport, the design's material becomes `name` as ONE undoable
///   design edit (together with `stone_width_mm`, when given), and a running preview ends so the
///   picture shows the result;
/// * with a library design on the viewport there is no design to edit, so `name` becomes the
///   library view selection (persisted as `selected_material`).
///
/// Returns where it went. For the library case the caller points the render context at the
/// material; the viewport's material list is selected here unless the design was busy
/// (nothing applied, the editor already toasted: the chip must not name a material the design
/// and the picture do not have, and callers must not report a success).
///
/// With a render job's view on the viewport nothing is applied: the cutter is told where the
/// job's material is changed, and the material list keeps its selection.
pub(in crate::gui) fn apply_explicit_material(
    ui: &MainWindow,
    name: &str,
    stone_width_mm: Option<f32>,
) -> ExplicitApply {
    let result = ExplicitApply::from_code(
        ui.global::<EditorModel>()
            .invoke_apply_named_material(name.into(), stone_width_mm.unwrap_or(0.0)),
    );
    match result {
        ExplicitApply::Busy => {}
        ExplicitApply::Job => show_toast(ui, JOB_KEEPS_MATERIAL, MessageKind::Info),
        ExplicitApply::Design | ExplicitApply::Library => {
            if result == ExplicitApply::Library {
                remember_library_material(name);
            }
            show_traced_material(ui, name);
        }
    }
    result
}

/// Wires up the Stone tab's two material pickers that do not touch the design:
///
/// * "Preview as..." (a design on the viewport): the view shows another material, leaving the
///   design alone. Starting a preview turns "following the design" off
///   (`viewport_material_linked`), clears any remembered view-only color so an old tint does not
///   color the new preview, and toasts what happened. Choosing the material already shown
///   changes nothing.
/// * "Material" of a library design on the viewport: a library design is not editable, so the
///   pick is the view selection and nothing else. It is remembered as `selected_material`, it
///   starts no preview (the badge is for a design's material only) and it ends when another
///   design takes the viewport.
///
/// A render job's view takes neither pick: its material is changed in Edit Render Job.
pub(in crate::gui) fn setup_material_changed_callback(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
) {
    let render_ctx_mat = render_ctx.clone();
    let ui_weak_mat = ui.as_weak();
    ui.global::<ViewportModel>()
        .on_preview_material_chosen(move |material: SharedString| {
            let Some(ui) = ui_weak_mat.upgrade() else {
                return;
            };
            let viewport = ui.global::<ViewportModel>();
            if is_designs_own_material(
                viewport.get_shows_editor_design(),
                &viewport.get_design_material_name(),
                &material,
            ) {
                // Picking the design's material again while previewing is the natural way
                // back: it ends the preview instead of starting one.
                if viewport.get_viewport_material_linked() {
                    show_toast(&ui, "That is the design's own material.", MessageKind::Info);
                } else {
                    viewport.invoke_preview_back_to_design();
                }
                return;
            }
            if !trace_named_material(&ui, &render_ctx_mat, &material) {
                return;
            }
            // A tint left over from an earlier preview must not color this one.
            render_body_color::clear_view_color(&render_ctx_mat);
            // Previewing is the independent choice; the design's own material is
            // untouched and "Back to Design" restores it.
            ui.global::<ViewportModel>()
                .set_viewport_material_linked(false);
            show_toast(
                &ui,
                &format!("Previewing {material}. The design keeps its own material."),
                MessageKind::Info,
            );
        });

    let render_ctx_lib = render_ctx.clone();
    let ui_weak_lib = ui.as_weak();
    ui.global::<ViewportModel>()
        .on_library_material_chosen(move |material: SharedString| {
            let Some(ui) = ui_weak_lib.upgrade() else {
                return;
            };
            if ui.global::<ViewportModel>().get_view_owner() == JOB_OWNS_VIEW {
                show_toast(&ui, JOB_KEEPS_MATERIAL, MessageKind::Info);
                return;
            }
            // Only a library view has this pick; a design view previews instead.
            if ui.global::<ViewportModel>().get_shows_editor_design() {
                return;
            }
            // The view color is a separate view-only choice and stays.
            if trace_named_material(&ui, &render_ctx_lib, &material) {
                remember_library_material(&material);
                show_toast(
                    &ui,
                    &format!(
                        "Showing this library design as {material}. The design is not changed."
                    ),
                    MessageKind::Info,
                );
            }
        });
}

/// Wires up the live half of the Stone tab's effects: crystal-axis orientation, inclusion
/// haze, frosted girdle and edge rounding. Each control changes the render context at once and
/// raises `SettingsModel.stone_effects_edited`, whose debounced handler writes the design (one
/// undoable edit). Nothing is written to the settings file.
pub(in crate::gui) fn setup_material_effect_override_callbacks(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
) {
    // The Crystal Axis section's presets, Second Axis and toolbar toggle (`CrystalAxisModel`).
    crystal_axis_ui::setup(ui, render_ctx);
    // The Inclusions, Play-of-Color and Abraded Edges groups (`RenderEffectsModel`).
    physics_effects_ui::setup(ui, render_ctx);
    setup_axis_angles_callback(ui, render_ctx);
    setup_axis_override_callback(ui, render_ctx);
    setup_girdle_and_edge_callbacks(ui, render_ctx);
    setup_inclusion_haze_callback(ui, render_ctx);
}

/// The Crystal Axis angle drag of the Stone tab.
fn setup_axis_angles_callback(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>) {
    // Crystal-axis angles: one callback carries both angles (the moved slider's new value plus
    // the other slider's current value), so a single-axis drag never has to guess where the
    // other axis sits. `angles_to_c_axis` is the one boundary crossing from these degree
    // sliders to the physical `Vec3` `RenderContext::c_axis_override` stores.
    let render_ctx_axis_angles = render_ctx.clone();
    let ui_weak_angles = ui.as_weak();
    ui.global::<SettingsModel>().on_c_axis_angles_changed(
        move |tilt_deg: f32, azimuth_deg: f32| {
            let Some(ui) = ui_weak_angles.upgrade() else {
                return;
            };
            let mut ctx = RenderContext::lock(&render_ctx_axis_angles);
            if let Err(refusal) = set_axis_angles(&ui, &mut ctx, tilt_deg, azimuth_deg) {
                // The sliders are not offered for such a material; nothing changes.
                tracing::warn!("Crystal Axis sliders: {}", refusal.message());
                return;
            }
            drop(ctx);
            crystal_axis_ui::show_axis_for_session(&ui);
            // Color patterns that follow the Crystal Axis turn with it.
            crate::gui::color_pattern::follow::axis_applied(&render_ctx_axis_angles);
            ui.global::<SettingsModel>().invoke_stone_effects_edited();
        },
    );
}

/// The sliders' angles through the shared `with_angles` rule into the render context. A
/// biaxial stone's Second Axis is derived from the Crystal Axis, and the one the silk reads
/// follows it too: one update path.
fn set_axis_angles(
    ui: &MainWindow,
    ctx: &mut RenderContext,
    tilt_deg: f32,
    azimuth_deg: f32,
) -> Result<(), AxisEditError> {
    let next = {
        let material = ctx.base_material().ok_or(AxisEditError::NoAxis)?;
        crystal_axis::with_angles(
            &axis_effects(ui, tilt_deg, azimuth_deg),
            material,
            f64::from(tilt_deg),
            f64::from(azimuth_deg),
        )?
    };
    apply_axis_override(ctx, Some(&next));
    ctx.dirty = true;
    Ok(())
}

/// The angles of `effects` at the `f32` precision of the sliders.
fn slider_angles(effects: &StoneRenderEffects) -> (f32, f32) {
    (
        f64_to_f32(effects.c_axis_tilt_deg),
        f64_to_f32(effects.c_axis_azimuth_deg),
    )
}

/// "Set for This Stone" through the shared `set_for_this_stone` rule: the sliders start from
/// the material's own axis, so the stone does not jump. An axis that is already set stays.
fn set_axis_for_stone(ui: &MainWindow, ctx: &mut RenderContext) -> Result<(), AxisEditError> {
    let settings = ui.global::<SettingsModel>();
    let current = StoneRenderEffects {
        // The switch is already on; what the picture traces says whether an axis was set.
        c_axis_override_enabled: ctx.c_axis_override.is_some(),
        ..axis_effects(
            ui,
            settings.get_c_axis_tilt_deg(),
            settings.get_c_axis_azimuth_deg(),
        )
    };
    let next = {
        let material = ctx.base_material().ok_or(AxisEditError::NoAxis)?;
        crystal_axis::set_for_this_stone(&current, material)?
    };
    let (tilt_deg, azimuth_deg) = slider_angles(&next);
    apply_axis_override(ctx, Some(&next));
    ctx.dirty = true;
    settings.set_c_axis_tilt_deg(tilt_deg);
    settings.set_c_axis_azimuth_deg(azimuth_deg);
    Ok(())
}

/// The Crystal Axis override switch of the Stone tab.
fn setup_axis_override_callback(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>) {
    // Crystal-axis override on/off. Turning it on seeds the two angle sliders from the selected
    // material's own axis (`set_axis_for_stone`), so enabling the override never makes the
    // stone visibly jump.
    let render_ctx_axis_toggle = render_ctx.clone();
    let ui_weak_axis_toggle = ui.as_weak();
    ui.global::<SettingsModel>()
        .on_c_axis_override_changed(move |enabled: bool| {
            let Some(ui) = ui_weak_axis_toggle.upgrade() else {
                return;
            };
            let mut ctx = RenderContext::lock(&render_ctx_axis_toggle);
            if enabled {
                if let Err(refusal) = set_axis_for_stone(&ui, &mut ctx) {
                    drop(ctx);
                    ui.global::<SettingsModel>()
                        .set_c_axis_override_enabled(false);
                    show_toast(&ui, refusal.message(), MessageKind::Warning);
                    return;
                }
                drop(ctx);
                // Editing the axis shows it, for this session.
                crystal_axis_ui::show_axis_for_session(&ui);
            } else {
                // No override: the silk reads no Second Axis.
                apply_axis_override(&mut ctx, None);
                ctx.dirty = true;
                drop(ctx);
            }
            // Color patterns that follow the Crystal Axis turn with it.
            crate::gui::color_pattern::follow::axis_applied(&render_ctx_axis_toggle);
            ui.global::<SettingsModel>().invoke_stone_effects_edited();
            // A tutorial step may wait for either end of the choice.
            crate::gui::tutorial_events::raise(
                &ui,
                if enabled {
                    pleochroma_editor::guide::viewing_events::CRYSTAL_AXIS_SET_FOR_STONE
                } else {
                    pleochroma_editor::guide::viewing_events::CRYSTAL_AXIS_AS_MATERIAL
                },
            );
        });
}

/// The frosted girdle switch and the edge rounding slider of the Stone tab.
fn setup_girdle_and_edge_callbacks(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>) {
    // Bruted (frosted) girdle finish: a plain on/off switch. See
    // `RenderContext::switches.girdle_frosted`'s doc comment.
    let render_ctx_girdle = render_ctx.clone();
    let ui_weak_girdle = ui.as_weak();
    ui.global::<SettingsModel>()
        .on_girdle_frosted_changed(move |frosted: bool| {
            let Some(ui) = ui_weak_girdle.upgrade() else {
                return;
            };
            let mut ctx = RenderContext::lock(&render_ctx_girdle);
            ctx.switches.girdle_frosted = frosted;
            ctx.dirty = true;
            drop(ctx);
            ui.global::<SettingsModel>().invoke_stone_effects_edited();
        });

    // Facet edge rounding radius, clamped to `0.0`-`0.03` (see
    // `RenderContext::edge_rounding_radius`).
    let render_ctx_edge = render_ctx.clone();
    let ui_weak_edge = ui.as_weak();
    ui.global::<SettingsModel>()
        .on_edge_rounding_changed(move |radius: f32| {
            let Some(ui) = ui_weak_edge.upgrade() else {
                return;
            };
            let clamped = radius.clamp(0.0, 0.03);
            let mut ctx = RenderContext::lock(&render_ctx_edge);
            ctx.edge_rounding_radius = clamped;
            ctx.dirty = true;
            drop(ctx);
            ui.global::<SettingsModel>().invoke_stone_effects_edited();
        });
}

/// The inclusion haze slider of the Stone tab.
fn setup_inclusion_haze_callback(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>) {
    // Inclusion haze. The slider carries a POSITION (0-1) and `position_to_sigma_s`
    // (`2 * position^2`, finer at the clean end) is the one boundary crossing to the
    // coefficient `scattering_sigma_s` (per model unit, independent of the stone size), which
    // is what the design stores and the label shows.
    let render_ctx_inc = render_ctx.clone();
    let ui_weak_inc = ui.as_weak();
    ui.global::<SettingsModel>()
        .on_stone_inclusion_edited(move |position: f32| {
            let Some(ui) = ui_weak_inc.upgrade() else {
                return;
            };
            let sigma_s = inclusion_scale::position_to_sigma_s(position);
            let mut ctx = RenderContext::lock(&render_ctx_inc);
            ctx.inclusion_sigma_s = sigma_s;
            ctx.dirty = true;
            drop(ctx);
            ui.global::<SettingsModel>().set_inclusion_sigma_s(sigma_s);
            ui.global::<SettingsModel>().invoke_stone_effects_edited();
        });
}

/// The effects an axis change at `(tilt_deg, azimuth_deg)` would have, with the Second Axis the
/// controls show: what [`stone_effects::follow_crystal_axis`] needs to derive the Second Axis of
/// the new Crystal Axis.
fn axis_effects(ui: &MainWindow, tilt_deg: f32, azimuth_deg: f32) -> StoneRenderEffects {
    let axis = ui.global::<CrystalAxisModel>();
    axis_effects_for(
        tilt_deg,
        azimuth_deg,
        stone_effects::second_turn_from_controls(axis.get_second_set(), axis.get_second_deg()),
    )
}

/// [`axis_effects`] for a Second Axis turn already read from the controls.
fn axis_effects_for(
    tilt_deg: f32,
    azimuth_deg: f32,
    second_deg: Option<f32>,
) -> StoneRenderEffects {
    StoneRenderEffects {
        c_axis_override_enabled: true,
        c_axis_tilt_deg: f64::from(tilt_deg),
        c_axis_azimuth_deg: f64::from(azimuth_deg),
        c_axis_second_azimuth_deg: second_deg.map(f64::from),
        ..StoneRenderEffects::default()
    }
}

/// The one update path of the live Crystal Axis handlers: the axis of `effects` becomes the
/// override, `None` clears it, and both derived axes follow.
fn apply_axis_override(ctx: &mut RenderContext, effects: Option<&StoneRenderEffects>) {
    let Some(effects) = effects else {
        ctx.c_axis_override = None;
        stone_effects::follow_crystal_axis(ctx, &StoneRenderEffects::default());
        return;
    };
    let (tilt_deg, azimuth_deg) = slider_angles(effects);
    ctx.c_axis_override = Some(angles_to_c_axis(tilt_deg, azimuth_deg));
    stone_effects::follow_crystal_axis(ctx, effects);
}

#[cfg(test)]
mod fallback_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma::optics::materials::GemMaterial;
    use pleochroma_cut_ui_units::on_ui_thread;

    /// Choosing the design's own material in "Preview as..." starts no preview, linked or while
    /// already previewing (the design's name is what is compared, not the traced one); any other
    /// pick, or a pick on a library design, still does its job.
    #[test]
    fn choosing_the_designs_own_material_starts_no_preview() {
        assert!(is_designs_own_material(true, "Sapphire", "Sapphire"));
        assert!(!is_designs_own_material(true, "Sapphire", "Ruby"));
        // Previewing Ruby over a Sapphire design: picking Sapphire is the design's own material.
        assert!(is_designs_own_material(true, "Sapphire", "Sapphire"));
        assert!(!is_designs_own_material(true, "Sapphire", "Ruby"));
        assert!(!is_designs_own_material(false, "Sapphire", "Sapphire"));
    }

    /// The Crystal Axis handlers' one update path (drag, override on, override off) moves the
    /// Second Axis the silk reads with the axis and clears it with the override.
    #[test]
    fn the_axis_handlers_keep_the_silks_second_axis_with_the_crystal_axis() {
        use pleochroma::optics::inclusions::{CrystalDir, CrystalFrame, Family, FamilyKind};
        let family = Family {
            kind: FamilyKind::Needle,
            dir: CrystalDir::AlongC,
            sigma: 0.2,
            p: 2,
            lobe: 0.05,
            rho: 0.0,
        };
        let material = GemMaterial::new_custom("Silky Corundum", 1.77, 0.018, -0.008, [0.0; 3])
            .with_inclusions(CrystalFrame::new(glam::Vec3::Y, None).resolve(&[family]));
        let mut ctx = RenderContext {
            material_override: Some(material),
            ..RenderContext::default()
        };
        ctx.scene_effects.inclusions = Some(pleochroma::optics::inclusions::spec::InclusionSpec {
            preset: "Fine Silk".to_owned(),
            density: 0.5,
            turn_deg: None,
            sheen: None,
            color: None,
        });
        let at = |tilt: f32, azimuth: f32| axis_effects_for(tilt, azimuth, Some(40.0));
        apply_axis_override(&mut ctx, Some(&at(20.0, 30.0)));
        let first = ctx.scene_effects.inclusion_second_axis;
        assert!(first.is_some(), "the drag gives the silk a Second Axis");
        apply_axis_override(&mut ctx, Some(&at(70.0, 120.0)));
        assert_ne!(
            ctx.scene_effects.inclusion_second_axis, first,
            "a later drag moves it"
        );
        apply_axis_override(&mut ctx, None);
        assert_eq!(ctx.c_axis_override, None);
        assert_eq!(ctx.alpha_axis_override, None);
        assert_eq!(
            ctx.scene_effects.inclusion_second_axis, None,
            "turning the override off clears it"
        );
    }

    #[test]
    fn an_axis_control_without_a_material_changes_nothing() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("a window");
            let mut ctx = RenderContext {
                material_name: "No Such Stone".into(),
                ..RenderContext::default()
            };
            assert_eq!(
                set_axis_angles(&ui, &mut ctx, 20.0, 30.0),
                Err(AxisEditError::NoAxis)
            );
            assert_eq!(
                set_axis_for_stone(&ui, &mut ctx),
                Err(AxisEditError::NoAxis)
            );
            assert_eq!(ctx.c_axis_override, None);

            ctx.material_name = "Sapphire".into();
            assert_eq!(set_axis_angles(&ui, &mut ctx, 20.0, 30.0), Ok(()));
            let set = ctx.c_axis_override;
            assert!(set.is_some());
            // The sliders hold what was dragged.
            let settings = ui.global::<SettingsModel>();
            settings.set_c_axis_tilt_deg(20.0);
            settings.set_c_axis_azimuth_deg(30.0);
            assert_eq!(set_axis_for_stone(&ui, &mut ctx), Ok(()));
            assert_eq!(ctx.c_axis_override, set);
        });
    }

    #[test]
    fn the_shown_material_follows_the_view() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("a window");
            let viewport = ui.global::<ViewportModel>();
            let editor = ui.global::<EditorModel>();
            // Follows the design, color readout, view material, a job's material, the label.
            for (follows, readout, traced, job, expected) in [
                (true, "Sapphire (Yellow)", "Sapphire", "", "Sapphire (Yellow)"),
                (true, "", "Sapphire", "", "Sapphire"),
                (false, "Sapphire (Yellow)", "Sapphire", "", "Sapphire"),
                (false, "Sapphire (Yellow)", "Sapphire", "Ruby", "Ruby"),
                (false, "", "", "", "No Material"),
            ] {
                viewport.set_view_material_name(traced.into());
                viewport.set_render_color_targets_design(follows);
                viewport.set_job_material_name(job.into());
                editor.set_body_color_readout(readout.into());
                assert_eq!(editor.invoke_shown_material().as_str(), expected);
            }
        });
    }

    #[test]
    fn the_explicit_apply_code_round_trips() {
        for result in [
            ExplicitApply::Design,
            ExplicitApply::Library,
            ExplicitApply::Busy,
            ExplicitApply::Job,
        ] {
            assert_eq!(ExplicitApply::from_code(result.code()), result);
        }
        assert_eq!(
            [
                ExplicitApply::Design.code(),
                ExplicitApply::Library.code(),
                ExplicitApply::Busy.code(),
                ExplicitApply::Job.code(),
            ],
            [0, 1, 2, 3]
        );
        assert_eq!(ExplicitApply::from_code(9), ExplicitApply::Library);
        assert_eq!(ExplicitApply::from_code(-1), ExplicitApply::Library);
    }

    #[test]
    fn a_picture_that_is_not_the_editors_names_its_answer() {
        for (view_owner, shows_editor_design, expected) in [
            (JOB_OWNS_VIEW, false, Some(ExplicitApply::Job)),
            (JOB_OWNS_VIEW, true, Some(ExplicitApply::Job)),
            (2, false, Some(ExplicitApply::Library)),
            (0, false, Some(ExplicitApply::Library)),
            (1, true, None),
        ] {
            assert_eq!(
                ExplicitApply::for_picture(view_owner, shows_editor_design),
                expected,
                "owner {view_owner}, design {shows_editor_design}"
            );
        }
    }
}
