//! The Rust half of the Stone tab's Crystal Axis section and of the axis readouts
//! (`CrystalAxisModel`, `ui/models/crystal_axis.slint`).
//!
//! Every rule and every edit is the shared `pleochroma_editor::crystal_axis`, so the desktop,
//! the browser and the Android app offer the same presets, the same refusals and the same
//! note; this module is the Slint and render-context adapter around it. The values themselves
//! (the "set for this stone" switch, tilt, azimuth, the Second Axis) are the design's render
//! effects and ride the same live path as the other Stone-tab controls
//! (`render::stone_effects`, `render::material`): a change shows at once in the render context
//! and a debounced commit writes one undoable `Edit::SetRenderEffects`. This module adds
//!
//! - the presets (Through the Table, In the Table Plane, Along the Width, and the ones named by
//!   the colors they give), each one a single set of the controls and so one undo step;
//! - the Second Axis switch and turn;
//! - the section's derived state;
//! - the readouts of the metrics strip (the axis angle to the table normal and Doubling);
//! - the "Crystal Axis" toolbar toggle's persistence and its session-only switch-on
//!   ([`show_axis_for_session`], which the planner's "Open in Editor" calls for a stone with an
//!   axis).
//!
//! [`shown_axes`] is the one place the overlay (`editor::manipulate::crystal_axis_overlay`)
//! asks what axes the stone shows, the Y (beta) direction of a biaxial stone included.

use crate::gui::messages::MessageKind;
use crate::{
    CrystalAxisModel, MainWindow, SettingsModel,
    bridge::render_thread::RenderContext,
    gui::{
        render::stone_effects,
        show_toast,
        tutorial_events::{raise, raise_weak},
    },
};
use pleochroma::{
    cast::f64_to_f32, geometry::plane::GpuFacetPlane, optics::materials::GemMaterial,
};
use pleochroma_cut_core::{AxisPreset, ColorPreset, StoneRenderEffects};
use pleochroma_editor::{
    crystal_axis::{self, AxisEditError, EffectiveAxes, PresetChoice},
    guide::viewing_events as events,
    stone_orientation::width_azimuth_deg_of_planes,
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::{
    sync::{Arc, Mutex},
};

/// The material the render context traces: the override, else the material of that name.
/// `None` for a name nobody knows.
pub(in crate::gui) fn resolved_material(ctx: &RenderContext) -> Option<GemMaterial> {
    ctx.base_material().cloned()
}

/// The render effects the Stone tab's controls stand for, as the shared rules read them.
pub(in crate::gui) fn control_effects(ui: &MainWindow) -> StoneRenderEffects {
    stone_effects::effects_from_controls(ui, &StoneRenderEffects::default())
}

/// The axes the stone shows now with the controls as they are, or `None` for an isotropic
/// material.
pub(in crate::gui) fn shown_axes(ui: &MainWindow, material: &GemMaterial) -> Option<EffectiveAxes> {
    crystal_axis::effective_axes(&control_effects(ui), material)
}

/// Shows the Crystal Axis values of `effects` in the controls. The turn control keeps its value
/// while the Second Axis is not set. Setting a property from Rust fires no callback.
pub(in crate::gui) fn push_axis_controls(ui: &MainWindow, effects: &StoneRenderEffects) {
    let settings = ui.global::<SettingsModel>();
    settings.set_c_axis_override_enabled(effects.c_axis_override_enabled);
    settings.set_c_axis_tilt_deg(f64_to_f32(effects.c_axis_tilt_deg));
    settings.set_c_axis_azimuth_deg(f64_to_f32(effects.c_axis_azimuth_deg));
    let (second_set, second_deg) = stone_effects::second_controls_for(effects);
    let axis = ui.global::<CrystalAxisModel>();
    axis.set_second_set(second_set);
    if second_set {
        axis.set_second_deg(second_deg);
    }
}

// --- What the section was worked out from -------------------------------------------------

/// The stone the Stone tab's derived state was last worked out from. A camera move leaves it.
///
/// The planes and the custom materials are held by their `Arc`s, so an address is never reused
/// while it is compared with.
pub(in crate::gui) struct TracedStone {
    active_planes: Arc<Vec<GpuFacetPlane>>,
    custom_materials: Arc<Vec<GemMaterial>>,
    material_name: String,
    material_override: Option<GemMaterial>,
}

impl TracedStone {
    /// The stone `ctx` traces now.
    #[must_use]
    pub(in crate::gui) fn of(ctx: &RenderContext) -> Self {
        Self {
            active_planes: Arc::clone(&ctx.active_planes),
            custom_materials: Arc::clone(&ctx.custom_materials),
            material_name: ctx.material_name.clone(),
            material_override: ctx.material_override.clone(),
        }
    }

    /// Whether `ctx` still traces this stone.
    #[must_use]
    pub(in crate::gui) fn is_still(&self, ctx: &RenderContext) -> bool {
        Arc::ptr_eq(&self.active_planes, &ctx.active_planes)
            && Arc::ptr_eq(&self.custom_materials, &ctx.custom_materials)
            && self.material_name == ctx.material_name
            && self.material_override == ctx.material_override
    }
}

// --- The design's width direction ---------------------------------------------------------

/// The exact bits of every plane (normal and distance) a width was measured for.
type PlaneBits = Vec<[u32; 4]>;

/// What [`design_width_azimuth_deg`] last measured, keyed on the exact planes it measured.
type WidthCache = Option<(PlaneBits, Option<f64>)>;

/// Every plane's normal and distance bits: a key that changes with any plane. A turned box has
/// the same count, the same sum of distances and the same normal Y sum, so nothing less tells it
/// apart; an in-place edit or a reused allocation is told apart too.
fn plane_bits(planes: &[GpuFacetPlane]) -> PlaneBits {
    planes
        .iter()
        .map(|plane| {
            [
                plane.normal[0].to_bits(),
                plane.normal[1].to_bits(),
                plane.normal[2].to_bits(),
                plane.d.to_bits(),
            ]
        })
        .collect()
}

crate::gui::window_local::window_local! {
    static WIDTH_CACHE: WidthCache, holds: |_| false;
}

/// The azimuth of the width direction of the stone `planes` bound
/// (`width_azimuth_deg_of_planes`), or `None` without a closed stone. Remembered for the planes
/// it measured: the Stone tab asks on every refresh.
pub(in crate::gui) fn design_width_azimuth_deg(planes: &Arc<Vec<GpuFacetPlane>>) -> Option<f64> {
    let key = plane_bits(planes);
    if let Some(known) = WIDTH_CACHE.with(|cell| {
        cell
            .as_ref()
            .filter(|(cached, _)| *cached == key)
            .map(|(_, azimuth)| *azimuth)
    }) {
        return known;
    }
    let azimuth = width_azimuth_deg_of_planes(planes);
    WIDTH_CACHE.set(Some((key, azimuth)));
    azimuth
}

// --- The section's state ------------------------------------------------------------------

/// Shows the shared section state (`axis_section_with`) in `CrystalAxisModel`: the biaxial
/// flag, the color-named presets, the lit preset, the Along-the-Width availability, the note
/// and the axis readout. Called when the section is shown and whenever an input changed
/// (`CrystalAxisModel.refresh` / `overlay_changed`).
pub(in crate::gui) fn refresh_section(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>) {
    let (material, planes) = {
        let ctx = RenderContext::lock(render_ctx);
        (resolved_material(&ctx), Arc::clone(&ctx.active_planes))
    };
    // The presets and the width are worked out only for a material that has an axis.
    let oriented = material
        .as_ref()
        .filter(|material| crystal_axis::has_crystal_axis(material));
    let presets: Arc<[ColorPreset]> = oriented.map_or_else(
        || Arc::from([]),
        |material| shown_presets(render_ctx, material),
    );
    let width_azimuth = oriented.and_then(|_| design_width_azimuth_deg(&planes));
    let section = crystal_axis::axis_section_with(
        &control_effects(ui),
        material.as_ref(),
        width_azimuth,
        &presets,
    );
    let model = ui.global::<CrystalAxisModel>();
    model.set_biaxial(section.offers.biaxial);
    model.set_biaxial_text(section.biaxial_text.as_str().into());
    set_color_presets(&model, &section.color_presets);
    model.set_width_preset_available(section.offers.width_preset_available);
    model.set_active_preset(section.active.map_or(-1, PresetChoice::model_index));
    model.set_note(section.note.into());
    model.set_axis_angle_text(
        section
            .axis_angle_deg
            .map_or_else(SharedString::new, |deg| format!("{deg:.0}\u{b0}").into()),
    );
    if !section.offers.available {
        model.set_doubling_text(SharedString::new());
    }
}

/// The color-named presets of `material`, from the context's memo: what the buttons show is
/// what a click on one picks, worked out once while the material stays the same. The context
/// is not held while they are worked out.
fn shown_presets(
    render_ctx: &Arc<Mutex<RenderContext>>,
    material: &GemMaterial,
) -> Arc<[ColorPreset]> {
    let memo = RenderContext::lock(render_ctx).color_presets.clone();
    memo.presets(material)
}

/// Shows `presets` as the section's color-named preset buttons, leaving the model alone when
/// they are already what it shows (so a refresh per slider tick does not rebuild the buttons).
fn set_color_presets(model: &CrystalAxisModel<'_>, presets: &[ColorPreset]) {
    let shown: Vec<String> = model
        .get_color_preset_names()
        .iter()
        .map(|name| name.to_string())
        .collect();
    let wanted: Vec<&str> = presets.iter().map(|p| p.id.label()).collect();
    if shown.iter().map(String::as_str).eq(wanted.iter().copied()) {
        return;
    }
    model.set_color_preset_names(ModelRc::new(VecModel::from(
        wanted
            .iter()
            .map(|name| SharedString::from(*name))
            .collect::<Vec<_>>(),
    )));
    model.set_color_preset_swatches(ModelRc::new(VecModel::from(
        presets
            .iter()
            .map(|p| {
                slint::Color::from_rgb_u8(p.swatch_srgb[0], p.swatch_srgb[1], p.swatch_srgb[2])
            })
            .collect::<Vec<_>>(),
    )));
}

/// Shows the Doubling figure the metrics worker measured (arc-minutes), for an anisotropic
/// material; the readout stays empty for an isotropic one.
pub(in crate::gui) fn push_doubling(ui: &MainWindow, arcmin: f32) {
    let anisotropic = ui.global::<SettingsModel>().get_c_axis_override_available();
    let text = if anisotropic && arcmin.is_finite() {
        format!("{arcmin:.1} arcmin")
    } else {
        String::new()
    };
    ui.global::<CrystalAxisModel>()
        .set_doubling_text(text.into());
}

// --- Editing ------------------------------------------------------------------------------

/// Switches the toolbar's "Crystal Axis" toggle on for this session, without saving it: the
/// first time the axis is edited, or a planned stone with an axis is opened (the Rough
/// Planner's "Open in Editor" calls this). A toggle the user turned off stays off until they
/// turn it on again, because this is only called when something edits or opens an axis.
pub(in crate::gui) fn show_axis_for_session(ui: &MainWindow) {
    let model = ui.global::<CrystalAxisModel>();
    if !model.get_show_axis() {
        model.set_show_axis(true);
    }
}

/// Makes the render context trace the controls' current effects and queues their commit. The
/// one path every preset and the Second Axis take, so each is one set of the controls and one
/// undo step.
pub(in crate::gui) fn apply_controls(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>) {
    // The controls carry no render physics; the context keeps the design's own.
    let effects = control_effects(ui);
    {
        let mut ctx = RenderContext::lock(render_ctx);
        stone_effects::apply_control_values_to_context(&mut ctx, &effects);
    }
    show_axis_for_session(ui);
    ui.global::<SettingsModel>().invoke_stone_effects_edited();
}

/// Runs one shared Crystal Axis rule on the controls' effects against the traced material and
/// puts the result into the controls and the picture. A refusal is shown and changes nothing.
/// Whether the rule applied.
fn edit_axis(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    rule: impl FnOnce(&StoneRenderEffects, &GemMaterial) -> Result<StoneRenderEffects, AxisEditError>,
) -> bool {
    let material = resolved_material(&RenderContext::lock(render_ctx));
    let outcome = material
        .as_ref()
        .ok_or(AxisEditError::NoAxis)
        .and_then(|material| rule(&control_effects(ui), material));
    let applied = match outcome {
        Ok(next) => {
            push_axis_controls(ui, &next);
            apply_controls(ui, render_ctx);
            true
        }
        Err(refusal) => {
            show_toast(ui, refusal.message(), MessageKind::Warning);
            false
        }
    };
    refresh_section(ui, render_ctx);
    applied
}

/// A geometry preset button: sets the tilt and azimuth (the Second Axis is left as it is).
fn choose_geometry_preset(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>, index: i32) {
    let Some(preset) = usize::try_from(index)
        .ok()
        .and_then(|i| AxisPreset::ALL.get(i).copied())
    else {
        return;
    };
    let planes = Arc::clone(&RenderContext::lock(render_ctx).active_planes);
    let width = design_width_azimuth_deg(&planes);
    if edit_axis(ui, render_ctx, |effects, material| {
        crystal_axis::with_geometry_preset(effects, material, preset, width)
    }) {
        // A tutorial step may wait for a preset.
        raise(ui, events::geometry_preset_event(preset));
    }
}

/// A color-named preset button: sets the Crystal Axis and the Second Axis together.
fn choose_color_preset(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>, index: i32) {
    let Ok(index) = usize::try_from(index) else {
        return;
    };
    let mut chosen = None;
    if edit_axis(ui, render_ctx, |effects, material| {
        let presets = shown_presets(render_ctx, material);
        chosen = presets.get(index).map(|preset| preset.id);
        crystal_axis::with_color_preset_from(effects, material, &presets, index)
    }) && let Some(id) = chosen
    {
        raise(ui, events::color_preset_event(id));
    }
}

/// The Second Axis switch or turn changed.
fn change_second_axis(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    set: bool,
    degrees: f32,
) {
    let degrees = degrees.clamp(0.0, 180.0);
    // The turn control keeps its value while the switch is off.
    ui.global::<CrystalAxisModel>().set_second_deg(degrees);
    let turn = set.then(|| f64::from(degrees));
    if edit_axis(ui, render_ctx, |effects, material| {
        crystal_axis::with_second_axis(effects, material, turn)
    }) {
        raise(ui, events::CRYSTAL_SECOND_AXIS_CHANGED);
    } else {
        ui.global::<CrystalAxisModel>().set_second_set(false);
    }
}

/// Wires the `CrystalAxisModel` callbacks of the Stone tab and the toolbar toggle. Called once
/// from `render::material::setup_material_effect_override_callbacks`.
pub(in crate::gui) fn setup(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>) {
    let model = ui.global::<CrystalAxisModel>();

    let ctx = Arc::clone(render_ctx);
    let ui_weak = ui.as_weak();
    model.on_refresh(move || {
        if let Some(ui) = ui_weak.upgrade() {
            refresh_section(&ui, &ctx);
        }
    });

    let ctx = Arc::clone(render_ctx);
    let ui_weak = ui.as_weak();
    model.on_geometry_preset_chosen(move |index: i32| {
        if let Some(ui) = ui_weak.upgrade() {
            choose_geometry_preset(&ui, &ctx, index);
        }
    });

    let ctx = Arc::clone(render_ctx);
    let ui_weak = ui.as_weak();
    model.on_color_preset_chosen(move |index: i32| {
        if let Some(ui) = ui_weak.upgrade() {
            choose_color_preset(&ui, &ctx, index);
        }
    });

    let ctx = Arc::clone(render_ctx);
    let ui_weak = ui.as_weak();
    model.on_second_axis_changed(move |set: bool, degrees: f32| {
        if let Some(ui) = ui_weak.upgrade() {
            change_second_axis(&ui, &ctx, set, degrees);
        }
    });

    // Remembered per user. The session-only switch-on does not reach this handler.
    let ui_weak = ui.as_weak();
    model.on_show_axis_toggled(move |show: bool| {
        crate::gui::preferences::persist_show_crystal_axis(show);
        // A tutorial step waits for the axis line to be turned on; hiding it raises nothing.
        if show {
            raise_weak(&ui_weak, events::CRYSTAL_AXIS_SHOWN);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_cut_core::color_presets;

    fn tanzanite() -> GemMaterial {
        GemMaterial::by_name("Tanzanite").expect("a built-in material")
    }

    #[test]
    fn the_width_azimuth_of_a_box_is_measured_from_its_planes() {
        // A box twice as long along X as along Z: its narrowest direction is along Z.
        let plane = |normal: [f32; 3], d: f32| GpuFacetPlane { normal, d };
        let planes = Arc::new(vec![
            plane([1.0, 0.0, 0.0], -2.0),
            plane([-1.0, 0.0, 0.0], -2.0),
            plane([0.0, 0.0, 1.0], -1.0),
            plane([0.0, 0.0, -1.0], -1.0),
            plane([0.0, 1.0, 0.0], -1.0),
            plane([0.0, -1.0, 0.0], -1.0),
        ]);
        let azimuth = design_width_azimuth_deg(&planes).expect("a closed box");
        assert!((azimuth - 90.0).abs() < 1e-6, "{azimuth}");
        // The second ask is the cached answer.
        assert_eq!(design_width_azimuth_deg(&planes), Some(azimuth));
        // Planes that bound nothing give no width.
        let open = Arc::new(vec![plane([0.0, 1.0, 0.0], -1.0)]);
        assert_eq!(design_width_azimuth_deg(&open), None);
    }

    /// A 90 degree turn about Y keeps the plane count, the sum of the
    /// distances and the normal Ys, and an in-place edit keeps the allocation, yet the width
    /// direction changes: the cache must not answer the old one.
    #[test]
    fn a_quarter_turn_of_the_same_allocation_measures_the_new_width_direction() {
        let plane = |normal: [f32; 3], d: f32| GpuFacetPlane { normal, d };
        let mut planes = Arc::new(vec![
            plane([1.0, 0.0, 0.0], -2.0),
            plane([-1.0, 0.0, 0.0], -2.0),
            plane([0.0, 0.0, 1.0], -1.0),
            plane([0.0, 0.0, -1.0], -1.0),
            plane([0.0, 1.0, 0.0], -1.0),
            plane([0.0, -1.0, 0.0], -1.0),
        ]);
        let before = design_width_azimuth_deg(&planes).expect("a closed box");
        // Turn the box about Y: X normals become Z normals and back, in the same allocation.
        for p in Arc::make_mut(&mut planes).iter_mut() {
            p.normal = [p.normal[2], p.normal[1], p.normal[0]];
        }
        let after = design_width_azimuth_deg(&planes).expect("a closed box");
        assert!((before - after).abs() > 45.0, "{before} -> {after}");
    }

    #[test]
    fn the_traced_stone_changes_with_its_planes_and_material_and_not_with_the_camera() {
        let mut ctx = RenderContext::default();
        let held = TracedStone::of(&ctx);
        assert!(held.is_still(&ctx));
        ctx.distance = 9.0;
        ctx.yaw = 1.0;
        assert!(held.is_still(&ctx), "a camera move");

        let planes = Arc::clone(&ctx.active_planes);
        ctx.active_planes = Arc::new(Vec::clone(&planes));
        assert!(!held.is_still(&ctx), "another allocation of planes");
        ctx.active_planes = planes;

        let catalog = Arc::clone(&ctx.custom_materials);
        ctx.custom_materials = Arc::new(vec![GemMaterial::sapphire()]);
        assert!(!held.is_still(&ctx), "another catalog");
        ctx.custom_materials = catalog;

        let name = std::mem::replace(&mut ctx.material_name, "Tanzanite".into());
        assert!(!held.is_still(&ctx), "another material");
        ctx.material_name = name;

        let previous = ctx.material_override.replace(GemMaterial::sapphire());
        assert!(!held.is_still(&ctx), "an override");
        ctx.material_override = previous;
        assert!(held.is_still(&ctx));
    }

    #[test]
    fn the_stone_tab_sees_the_material_the_picture_is_traced_in() {
        let custom = Arc::new(vec![GemMaterial {
            name: "My Tanzanite".to_owned(),
            ..tanzanite()
        }]);
        let traced = |name: &str, material_override: Option<GemMaterial>| {
            resolved_material(&RenderContext {
                custom_materials: Arc::clone(&custom),
                material_name: name.to_owned(),
                material_override,
                ..RenderContext::default()
            })
        };

        let own = traced("my tanzanite", None).expect("the custom material");
        assert_eq!(own.name, "My Tanzanite");
        let overridden = traced("my tanzanite", GemMaterial::by_name("Sapphire"));
        assert_eq!(overridden.expect("the override").name, "Sapphire");
        assert!(traced("No Such Stone", None).is_none());
        let built_in = traced("Tanzanite", None).expect("the built-in material");
        assert_eq!(built_in.name, "Tanzanite");
        assert_eq!(built_in.optical_character, tanzanite().optical_character);
    }

    #[test]
    fn one_control_step_turns_the_zones_once() {
        use pleochroma_cut_core::material::pattern::{
            PatternAxis, TemplateId, crystal_axis_frame, template,
        };

        let source = pleochroma_rules::SourceText::new(
            "crystal_axis_ui.rs",
            include_str!("crystal_axis_ui.rs"),
        )
        .expect("a Rust file")
        .without_test_items(&[]);
        assert!(!source.code().contains("axis_applied"));

        let mut pattern = template(TemplateId::Bicolor, PatternAxis::FollowsCrystalAxis);
        for at in pattern.unsolved_colors() {
            pattern.set_color_bands(at, vec![[520.0, 40.0, 0.3]]);
        }
        let mut fan = GemMaterial::diamond();
        fan.name = "Fan".to_owned();
        fan.zoning = pattern.to_zoned().expect("converts");
        let mut ctx = RenderContext {
            custom_materials: Arc::new(vec![fan]),
            material_name: "Fan".to_owned(),
            ..RenderContext::default()
        };
        let effects = StoneRenderEffects {
            c_axis_override_enabled: true,
            c_axis_tilt_deg: 90.0,
            ..StoneRenderEffects::default()
        };
        stone_effects::apply_control_values_to_context(&mut ctx, &effects);
        let axis = ctx.c_axis_override.expect("the Crystal Axis is applied");
        let zoning = ctx.custom_materials[0].zoning.as_ref().expect("zoned");
        assert_eq!(zoning.frame, crystal_axis_frame(axis));
    }

    /// Fails when the section's buttons and a click on one work the presets
    /// out each for itself, or when another material is answered with the held ones.
    #[test]
    fn the_buttons_and_a_click_share_one_calculation_until_the_material_changes() {
        let render_ctx = Arc::new(Mutex::new(RenderContext::default()));
        let memo = RenderContext::lock(&render_ctx).color_presets.clone();
        let shown = shown_presets(&render_ctx, &tanzanite());
        let picked = shown_presets(&render_ctx, &tanzanite()).get(1).copied();
        assert_eq!(memo.computes(), 1);
        assert_eq!(picked, shown.get(1).copied());
        assert_eq!(shown.to_vec(), color_presets(&tanzanite()));

        let alexandrite = GemMaterial::by_name("Alexandrite").expect("a built-in material");
        assert_eq!(
            shown_presets(&render_ctx, &alexandrite).to_vec(),
            color_presets(&alexandrite)
        );
        assert_eq!(memo.computes(), 2);
    }
}
