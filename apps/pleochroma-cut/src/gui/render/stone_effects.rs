//! The bridge between the per-design stone render effects
//! ([`pleochroma_cut_core::StoneRenderEffects`], stored on the `Design` and in the native
//! file) and the live render context plus the controls that mirror it.
//!
//! The Stone tab drives the picture live (`render::material`), and a debounced commit writes
//! the controls' values into the design as one undoable `Edit::SetRenderEffects`
//! (`editor::callbacks::tier_actions::viewport_material`). The editor refresh pushes the
//! design's own effects back into the context and the controls, except while a live edit
//! waits for its commit ([`live_edit_pending`]) so a slider drag is never overwritten.
//! Nothing here writes the settings file: the effects live in the design. The legacy
//! `AppSettings` stone fields are only read, for the one-time migration
//! ([`legacy_migration_edits`]).

use crate::{
    CrystalAxisModel, EditorModel, MainWindow, SettingsModel,
    bridge::{
        render_effects::inclusion_second_axis,
        render_thread::RenderContext,
    },
    gui::{optics::c_axis, tutorial_events::raise},
};
use glam::Vec3;
use pleochroma::optics::materials::GemMaterial;
use pleochroma::render_setup::inclusion_scale;
use pleochroma_cut_core::{Design, Edit, StoneRenderEffects};
use pleochroma_editor::{guide::viewing_events as events, stone_orientation::orientation_override};
use pleochroma_net::scene::effects::EdgeSpec;
use slint::ComponentHandle;

/// A stored render-effect value (f64 in the design) at the f32 precision the render
/// context and the Slint controls use.
fn to_f32(value: f64) -> f32 {
    pleochroma::cast::f64_to_f32(value)
}

/// A control changed this window's design and its commit is pending.
pub(in crate::gui) fn mark_live_edit_pending(ui: &MainWindow) {
    ui.global::<EditorModel>()
        .set_live_effect_edit_pending(true);
}

/// The window's pending live edit was committed or dropped.
pub(in crate::gui) fn clear_live_edit_pending(ui: &MainWindow) {
    ui.global::<EditorModel>()
        .set_live_effect_edit_pending(false);
}

#[must_use]
pub(in crate::gui) fn live_edit_pending(ui: &MainWindow) -> bool {
    ui.global::<EditorModel>().get_live_effect_edit_pending()
}

/// The effects the Stone tab's controls show, as the design's own type. Read from the controls
/// (their exact `f32` values), not from the render context, so a committed value converts back
/// to exactly what the context already holds.
///
/// The render-physics parts (oriented inclusions, play-of-color, abraded edges) are read from
/// their own controls ([`super::physics_effects_ui::physics_from_controls`]); `base` (the open
/// design's own effects) only supplies the exact stored values a control still holds, so an
/// unchanged control writes no history entry.
#[must_use]
pub(in crate::gui) fn effects_from_controls(
    ui: &MainWindow,
    base: &StoneRenderEffects,
) -> StoneRenderEffects {
    read_render_values(ui)
        .with_physics_of(&super::physics_effects_ui::physics_from_controls(ui, base))
}

pub(in crate::gui) struct CapturedEffects {
    render: StoneRenderEffects,
    physics: super::physics_effects_ui::PhysicsControls,
}

impl CapturedEffects {
    pub(in crate::gui) fn read(ui: &MainWindow) -> Self {
        Self {
            render: read_render_values(ui),
            physics: super::physics_effects_ui::PhysicsControls::read(ui),
        }
    }

    pub(in crate::gui) fn to_effects(&self, base: &StoneRenderEffects) -> StoneRenderEffects {
        self.render.with_physics_of(&self.physics.to_effects(base))
    }
}

fn read_render_values(ui: &MainWindow) -> StoneRenderEffects {
    let settings = ui.global::<SettingsModel>();
    let axis = ui.global::<CrystalAxisModel>();
    StoneRenderEffects::from_render_values(pleochroma_cut_core::RenderValues {
        inclusion_sigma_s: settings.get_inclusion_sigma_s(),
        c_axis_override_enabled: settings.get_c_axis_override_enabled(),
        c_axis_tilt_deg: settings.get_c_axis_tilt_deg(),
        c_axis_azimuth_deg: settings.get_c_axis_azimuth_deg(),
        c_axis_second_azimuth_deg: second_turn_from_controls(
            axis.get_second_set(),
            axis.get_second_deg(),
        ),
        girdle_frosted: settings.get_girdle_frosted(),
        edge_rounding_radius: settings.get_edge_rounding_radius(),
    })
}

/// The Second Axis turn the Stone tab's controls stand for: the value of the turn control while
/// its "set" switch is on, nothing while it is off (the material's own second direction).
#[must_use]
pub(in crate::gui) const fn second_turn_from_controls(set: bool, degrees: f32) -> Option<f32> {
    if set { Some(degrees) } else { None }
}

/// What the Second Axis controls show for `effects`: `(set, degrees)`. The inverse of
/// [`second_turn_from_controls`], so a Second Axis loaded from a file survives the write-back of
/// the controls (`effects_from_controls`) unchanged.
#[must_use]
pub(in crate::gui) fn second_controls_for(effects: &StoneRenderEffects) -> (bool, f32) {
    effects
        .c_axis_second_azimuth_deg
        .map_or((false, 0.0), |turn| (true, to_f32(turn)))
}

/// The axes that follow from the Crystal Axis of `effects` and the traced material.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct DerivedAxes {
    /// The Second Axis the render carries: a biaxial stone, or one whose material has inclusion
    /// families.
    alpha: Option<Vec3>,
    /// The axis the silk of a uniaxial stone turns about.
    silk: Option<[f32; 3]>,
}

/// The axes `effects` gives `material`. Both are `None` unless the design's override is on and
/// there is a material. The orientation is the one the scoring scenes resolve
/// (`stone_orientation::orientation_override`).
fn derived_axes(material: Option<&GemMaterial>, effects: &StoneRenderEffects) -> DerivedAxes {
    let Some(material) = material.filter(|_| effects.c_axis_override_enabled) else {
        return DerivedAxes::default();
    };
    // Only a biaxial stone has a Second Axis for the optics, and a uniaxial stone whose material
    // carries inclusion families reads it as the Silk Turn those families are rebased with
    // (`render_setup::apply_material_overrides`; the web passes it for every stone). For any
    // other material the render ignores it, so keeping it out of the context keeps a turn from
    // restarting an unchanged render.
    let reads_alpha = material.biaxial_delta_beta_alpha.is_some() || material.inclusions.is_some();
    DerivedAxes {
        alpha: orientation_override(effects, material)
            .and_then(|(_, alpha)| alpha.filter(|_| reads_alpha)),
        silk: inclusion_second_axis(effects, material).map(|axis| axis.to_array()),
    }
}

/// Writes `axes` into the context; the silk's axis only for a context that has inclusions.
const fn set_derived(ctx: &mut RenderContext, axes: DerivedAxes) {
    ctx.alpha_axis_override = axes.alpha;
    if ctx.scene_effects.inclusions.is_some() {
        ctx.scene_effects.inclusion_second_axis = axes.silk;
    }
}

/// Brings both derived axes of the context in line with `effects`' Crystal Axis and the material
/// the context traces. The live Stone-tab handlers and a material change call this after
/// changing either.
pub(super) fn follow_crystal_axis(ctx: &mut RenderContext, effects: &StoneRenderEffects) {
    let axes = derived_axes(ctx.base_material(), effects);
    set_derived(ctx, axes);
}

/// Whether the render physics the context carries is `effects`' own: the inclusions, the
/// play-of-color, the abraded edge and (while inclusions are on) the Second Axis they read,
/// `silk`.
fn physics_matches(
    ctx: &RenderContext,
    effects: &StoneRenderEffects,
    silk: Option<[f32; 3]>,
) -> bool {
    let held = &ctx.scene_effects;
    held.inclusions == effects.inclusion_spec()
        && held.structure == effects.structure_spec()
        && held.edge == EdgeSpec::from_abrasion(&effects.edge_abrasion())
        && (effects.inclusions.is_none() || held.inclusion_second_axis == silk)
}

/// Whether two optional directions are the same vector (to a tolerance far below a slider step).
fn same_direction(a: Option<Vec3>, b: Option<Vec3>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => (a - b).length() < 1e-5,
        _ => false,
    }
}

/// Whether the render context already traces with `effects`, up to the rounding the design's
/// stored values carry (six decimals), so a committed value does not look "changed" and restart
/// the render when the editor refresh compares it. The Second Axis counts: a design that carries
/// one is not "matched" by a context without it.
#[must_use]
pub(in crate::gui) fn context_matches(ctx: &RenderContext, effects: &StoneRenderEffects) -> bool {
    const EPS: f32 = 2e-6;
    let axis_matches = match (ctx.c_axis_override, effects.c_axis_override_enabled) {
        (None, false) => true,
        (Some(have), true) => {
            let want = c_axis::angles_to_c_axis(
                to_f32(effects.c_axis_tilt_deg),
                to_f32(effects.c_axis_azimuth_deg),
            );
            (have - want).length() < 1e-5
        }
        _ => false,
    };
    let axes = derived_axes(ctx.base_material(), effects);
    axis_matches
        && same_direction(ctx.alpha_axis_override, axes.alpha)
        && (ctx.inclusion_sigma_s - to_f32(effects.inclusion_sigma_s)).abs() <= EPS
        && ctx.switches.girdle_frosted == effects.girdle_frosted
        && (ctx.edge_rounding_radius - to_f32(effects.edge_rounding_radius)).abs() <= EPS
        && physics_matches(ctx, effects, axes.silk)
}

/// Pushes `effects` into the render context (and marks it dirty so the render restarts): the
/// controls' values ([`apply_control_values_to_context`]) and the render physics of the design.
pub(in crate::gui) fn apply_effects_to_context(
    ctx: &mut RenderContext,
    effects: &StoneRenderEffects,
) {
    let axes = write_control_values(ctx, effects);
    let second_axis = axes.silk.filter(|_| effects.inclusions.is_some());
    ctx.set_design_physics(
        effects.inclusion_spec(),
        second_axis,
        effects.structure_spec(),
        EdgeSpec::from_abrasion(&effects.edge_abrasion()),
    );
}

/// Pushes the values the Stone tab's controls carry into the render context and marks it dirty.
/// The render physics the context holds stays (the controls have no say in it), except that the
/// Second Axis the silk reads follows the Crystal Axis.
pub(in crate::gui) fn apply_control_values_to_context(
    ctx: &mut RenderContext,
    effects: &StoneRenderEffects,
) {
    write_control_values(ctx, effects);
}

/// [`apply_control_values_to_context`], answering the derived axes it worked out.
fn write_control_values(ctx: &mut RenderContext, effects: &StoneRenderEffects) -> DerivedAxes {
    let axes = derived_axes(ctx.base_material(), effects);
    ctx.inclusion_sigma_s = to_f32(effects.inclusion_sigma_s);
    ctx.c_axis_override = effects.c_axis_override_enabled.then(|| {
        c_axis::angles_to_c_axis(
            to_f32(effects.c_axis_tilt_deg),
            to_f32(effects.c_axis_azimuth_deg),
        )
    });
    set_derived(ctx, axes);
    ctx.switches.girdle_frosted = effects.girdle_frosted;
    ctx.edge_rounding_radius = to_f32(effects.edge_rounding_radius);
    // Color patterns that follow the Crystal Axis turn with it, whichever path set the axis
    // (the Stone tab, the overlay's handles, a reset, the editor refresh, a library row).
    crate::gui::color_pattern::follow::follow_context(ctx);
    ctx.dirty = true;
    axes
}

/// Shows `effects` in the controls that mirror them. Setting a property from Rust does not
/// fire the control's own "changed" callback, so nothing is written back by this.
pub(in crate::gui) fn push_effects_to_controls(ui: &MainWindow, effects: &StoneRenderEffects) {
    let settings = ui.global::<SettingsModel>();
    let sigma_s = to_f32(effects.inclusion_sigma_s);
    settings.set_inclusion_sigma_s(sigma_s);
    settings.set_inclusion_position(inclusion_scale::sigma_s_to_position(sigma_s));
    settings.set_c_axis_override_enabled(effects.c_axis_override_enabled);
    settings.set_c_axis_tilt_deg(to_f32(effects.c_axis_tilt_deg));
    settings.set_c_axis_azimuth_deg(to_f32(effects.c_axis_azimuth_deg));
    let (second_set, second_deg) = second_controls_for(effects);
    let axis = ui.global::<CrystalAxisModel>();
    axis.set_second_set(second_set);
    axis.set_second_deg(second_deg);
    settings.set_girdle_frosted(effects.girdle_frosted);
    settings.set_edge_rounding_radius(to_f32(effects.edge_rounding_radius));
    super::physics_effects_ui::push_physics(ui, effects);
}

/// Tells the open tutorial which Stone-tab effects a committed edit changed: the inclusion
/// haze, the frosted girdle and the edge rounding each have their own event. Called once the
/// edit is in the design, so the lesson step completes on the change that can be undone.
pub(in crate::gui) fn raise_effect_events(
    ui: &MainWindow,
    before: &StoneRenderEffects,
    after: &StoneRenderEffects,
) {
    if before.inclusion_sigma_s.to_bits() != after.inclusion_sigma_s.to_bits() {
        raise(ui, events::STONE_HAZE_CHANGED);
    }
    if before.girdle_frosted != after.girdle_frosted {
        raise(ui, events::STONE_GIRDLE_FROSTED_CHANGED);
    }
    if before.edge_rounding_radius.to_bits() != after.edge_rounding_radius.to_bits() {
        raise(ui, events::STONE_EDGE_ROUNDING_CHANGED);
    }
}

/// The edits that carry the legacy app-level stone values onto a design that has neither a
/// `[render_effects]` table nor a girdle width (see
/// `AppSettings::legacy_stone_defaults`): one `SetRenderEffects` when the legacy effects are
/// not the default, one `SetGirdleDiameterMm` when a legacy width was set. Empty for a
/// design that already has its own values.
#[must_use]
pub(in crate::gui) fn legacy_migration_edits(
    design: &Design,
    legacy: &crate::settings::model::LegacyStoneDefaults,
) -> Vec<Edit> {
    let mut edits = Vec::new();
    if design.render_effects.is_default() && !legacy.effects.is_default() {
        edits.push(Edit::SetRenderEffects {
            effects: legacy.effects,
        });
    }
    if design.girdle_diameter_mm.is_none() && legacy.stone_width_mm.is_some() {
        edits.push(Edit::SetGirdleDiameterMm {
            girdle_diameter_mm: legacy.stone_width_mm,
        });
    }
    edits
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::model::{AppSettings, SettingsFile};
    use pleochroma_editor::{EditorSession, stone_look::effects_edit};

    /// Float-cast cleanup: the f64-to-f32 narrowing keeps ordinary
    /// values, turns a value beyond f32 into infinity and keeps NaN as NaN.
    #[test]
    fn to_f32_narrows_without_the_as_operator_and_keeps_the_edges() {
        assert_eq!(to_f32(0.5), 0.5_f32);
        assert_eq!(to_f32(-90.0), -90.0_f32);
        assert_eq!(to_f32(1.0e300), f32::INFINITY);
        assert_eq!(to_f32(-1.0e300), f32::NEG_INFINITY);
        assert!(to_f32(f64::NAN).is_nan());
    }

    fn haze() -> StoneRenderEffects {
        StoneRenderEffects::from_render_values(pleochroma_cut_core::RenderValues {
            inclusion_sigma_s: 0.5,
            c_axis_override_enabled: true,
            c_axis_tilt_deg: 30.0,
            c_axis_azimuth_deg: 120.0,
            c_axis_second_azimuth_deg: None,
            girdle_frosted: true,
            edge_rounding_radius: 0.01,
        })
    }

    #[test]
    fn a_context_set_from_effects_matches_them_exactly() {
        let mut ctx = RenderContext::default();
        assert!(context_matches(&ctx, &StoneRenderEffects::default()));
        assert!(!context_matches(&ctx, &haze()));
        apply_effects_to_context(&mut ctx, &haze());
        assert!(context_matches(&ctx, &haze()));
    }

    /// A settings file with the legacy stone keys: the six effect keys and the width, all off
    /// their defaults.
    const OLD_FILE: &str = "[settings]\ninclusion_sigma_s = 0.5\ngirdle_frosted = true\n\
        c_axis_override_enabled = true\nc_axis_tilt_deg = 30.0\nc_axis_azimuth_deg = 120.0\n\
        edge_rounding_radius = 0.01\nstone_width_mm = 7.5\n";

    fn old_settings() -> AppSettings {
        toml::from_str::<SettingsFile>(OLD_FILE)
            .expect("an old settings file parses")
            .settings
    }

    #[test]
    fn the_old_app_level_values_are_applied_to_the_first_design_once_and_then_ignored() {
        let mut settings = old_settings();
        let mut first = EditorSession::fresh();
        assert!(first.design.render_effects.is_default());
        assert_eq!(first.design.girdle_diameter_mm, None);

        let legacy = settings
            .legacy_stone_defaults()
            .expect("the old values are offered");
        let edits = legacy_migration_edits(&first.design, &legacy);
        assert_eq!(edits.len(), 2, "the effects and the width");
        first
            .apply(Edit::Batch(edits))
            .expect("the migration applies");
        assert_eq!(first.design.girdle_diameter_mm, Some(7.5));
        let effects = first.design.render_effects;
        assert_eq!(effects.inclusion_sigma_s.to_bits(), 0.5f64.to_bits());
        assert!(effects.girdle_frosted && effects.c_axis_override_enabled);
        assert!(effects.edge_rounding_radius > 0.0);

        // The whole migration is one undo step.
        first.undo().expect("undoes").expect("something to undo");
        assert!(first.design.render_effects.is_default());
        assert_eq!(first.design.girdle_diameter_mm, None);

        // Once the flag is set the settings offer nothing, so a second design starts clean.
        settings.mark_stone_effects_migrated();
        assert_eq!(settings.legacy_stone_defaults(), None);
        let second = EditorSession::fresh();
        let later = settings
            .legacy_stone_defaults()
            .map_or_default(|legacy| legacy_migration_edits(&second.design, &legacy));
        assert_eq!(later.len(), 0);
        // The legacy keys stay in the file, untouched and unread.
        assert!(settings.stone_flags.girdle_frosted);
        assert_eq!(settings.stone_width_mm.to_bits(), 7.5f32.to_bits());
    }

    #[test]
    fn the_migration_never_overwrites_values_a_design_already_has() {
        let legacy = old_settings()
            .legacy_stone_defaults()
            .expect("the old values are offered");
        let mut session = EditorSession::fresh();
        session
            .apply(Edit::SetGirdleDiameterMm {
                girdle_diameter_mm: Some(6.0),
            })
            .expect("the width applies");
        let edits = legacy_migration_edits(&session.design, &legacy);
        assert_eq!(edits.len(), 1, "only the effects: the design has its width");
        assert!(matches!(edits[0], Edit::SetRenderEffects { .. }));
        session
            .apply(Edit::SetRenderEffects { effects: haze() })
            .expect("the effects apply");
        assert_eq!(legacy_migration_edits(&session.design, &legacy).len(), 0);
        assert_eq!(session.design.girdle_diameter_mm, Some(6.0));
    }

    #[test]
    fn an_unchanged_control_writes_no_history_entry_and_a_changed_one_is_undoable() {
        let mut session = EditorSession::fresh();
        assert!(effects_edit(&session.design, StoneRenderEffects::default()).is_none());
        let edit = effects_edit(&session.design, haze()).expect("a change is an edit");
        session.apply(edit).expect("the effects apply");
        assert_eq!(session.design.render_effects, haze().sanitised());
        assert!(effects_edit(&session.design, haze()).is_none());
        session.undo().expect("undoes").expect("something to undo");
        assert!(session.design.render_effects.is_default());
    }

    /// A design that carries a Second Axis (loaded from a file) and an axis override.
    fn with_second_axis() -> StoneRenderEffects {
        StoneRenderEffects {
            c_axis_override_enabled: true,
            c_axis_tilt_deg: 30.0,
            c_axis_azimuth_deg: 120.0,
            c_axis_second_azimuth_deg: Some(41.25),
            ..StoneRenderEffects::default()
        }
        .sanitised()
    }

    #[test]
    fn a_second_axis_loaded_from_a_file_survives_the_write_back_of_the_controls() {
        let loaded = with_second_axis();
        // What the Stone tab shows for it, and what the controls hand back on a commit.
        let (set, degrees) = second_controls_for(&loaded);
        assert!(set);
        assert_eq!(degrees.to_bits(), 41.25f32.to_bits());
        let written_back =
            StoneRenderEffects::from_render_values(pleochroma_cut_core::RenderValues {
                inclusion_sigma_s: 0.0,
                c_axis_override_enabled: true,
                c_axis_tilt_deg: 30.0,
                c_axis_azimuth_deg: 120.0,
                c_axis_second_azimuth_deg: second_turn_from_controls(set, degrees),
                girdle_frosted: false,
                edge_rounding_radius: 0.0,
            });
        assert_eq!(written_back, loaded);
        // So the GUI's write-back is no edit at all, and the Second Axis stays in the design.
        let mut session = EditorSession::fresh();
        session
            .apply(Edit::SetRenderEffects { effects: loaded })
            .expect("the effects apply");
        assert!(effects_edit(&session.design, written_back).is_none());
        assert_eq!(
            session.design.render_effects.c_axis_second_azimuth_deg,
            Some(41.25)
        );
        // A design without one shows the switch off, and the controls hand back no turn.
        let (set, degrees) = second_controls_for(&StoneRenderEffects::default());
        assert!(!set);
        assert_eq!(second_turn_from_controls(set, degrees), None);
    }

    #[test]
    fn the_context_carries_the_second_axis_and_notices_when_it_differs() {
        let effects = with_second_axis();
        let mut ctx = RenderContext::default();
        assert_eq!(
            ctx.alpha_axis_override, None,
            "a new context has no Second Axis"
        );
        // Tanzanite is biaxial: its Second Axis is the context's alpha override.
        ctx.material_name = "Tanzanite".to_string();
        apply_effects_to_context(&mut ctx, &effects);
        let alpha = ctx.alpha_axis_override.expect("the Second Axis is applied");
        let gamma = ctx.c_axis_override.expect("the Crystal Axis is applied");
        assert!(
            gamma.dot(alpha).abs() < 1e-4,
            "alpha is perpendicular to gamma"
        );
        assert!(context_matches(&ctx, &effects));

        // Another turn is a different stone, and a design without the turn is too.
        let other = StoneRenderEffects {
            c_axis_second_azimuth_deg: Some(100.0),
            ..effects
        };
        assert!(!context_matches(&ctx, &other));
        let without = StoneRenderEffects {
            c_axis_second_azimuth_deg: None,
            ..effects
        };
        assert!(!context_matches(&ctx, &without));

        // Overriding the axis off takes the Second Axis with it.
        apply_effects_to_context(&mut ctx, &StoneRenderEffects::default());
        assert_eq!(ctx.alpha_axis_override, None);
        assert_eq!(ctx.c_axis_override, None);
    }

    #[test]
    fn a_uniaxial_material_has_no_second_axis_in_the_context() {
        let mut ctx = RenderContext::default();
        assert_eq!(
            ctx.c_axis_override, None,
            "a new context has no axis override"
        );
        ctx.material_name = "Sapphire".to_string();
        apply_effects_to_context(&mut ctx, &with_second_axis());
        assert_eq!(ctx.alpha_axis_override, None);
        assert!(ctx.c_axis_override.is_some());
        assert!(context_matches(&ctx, &with_second_axis()));
    }

    /// A uniaxial custom material carrying its own inclusion families.
    fn uniaxial_with_families() -> GemMaterial {
        use pleochroma::optics::inclusions::{CrystalDir, CrystalFrame, Family, FamilyKind};
        let family = Family {
            kind: FamilyKind::Needle,
            dir: CrystalDir::AlongC,
            sigma: 0.2,
            p: 2,
            lobe: 0.05,
            rho: 0.0,
        };
        GemMaterial::new_custom("Silky Corundum", 1.77, 0.018, -0.008, [0.0; 3])
            .with_inclusions(CrystalFrame::new(Vec3::Y, None).resolve(&[family]))
    }

    /// A uniaxial custom material's stored families are rebased about the design's Second Axis
    /// (the Silk Turn), as the web app does. The context carries that axis for such a stone, so
    /// `apply_material_overrides` rebases the families about it instead of `(c, None)`.
    #[test]
    fn a_uniaxial_material_with_families_carries_the_second_axis_in_the_context() {
        let material = uniaxial_with_families();
        assert!(material.biaxial_delta_beta_alpha.is_none());
        let mut ctx = RenderContext {
            material_override: Some(material),
            ..RenderContext::default()
        };
        let effects = with_second_axis();
        apply_effects_to_context(&mut ctx, &effects);
        let alpha = ctx
            .alpha_axis_override
            .expect("the Second Axis is applied to the families");
        let gamma = ctx.c_axis_override.expect("the Crystal Axis is applied");
        assert!(
            gamma.dot(alpha).abs() < 1e-4,
            "alpha is perpendicular to gamma"
        );
        assert!(context_matches(&ctx, &effects));
        // Another turn is a different stone for such a material.
        let other = StoneRenderEffects {
            c_axis_second_azimuth_deg: Some(100.0),
            ..effects
        };
        assert!(!context_matches(&ctx, &other));
    }

    /// The one update path the live axis handlers share keeps the
    /// Second Axis of the silk in step with the Crystal Axis, and clears it when the override
    /// goes. Setting only `alpha_axis_override` would leave
    /// `scene_effects.inclusion_second_axis` stale.
    #[test]
    fn the_axis_handlers_path_updates_and_clears_the_silk_second_axis() {
        let mut ctx = RenderContext {
            material_override: Some(uniaxial_with_families()),
            ..RenderContext::default()
        };
        ctx.scene_effects.inclusions = Some(pleochroma::optics::inclusions::spec::InclusionSpec {
            preset: "Fine Silk".to_owned(),
            density: 0.5,
            turn_deg: None,
            sheen: None,
            color: None,
        });
        let first = with_second_axis();
        follow_crystal_axis(&mut ctx, &first);
        let before = ctx.scene_effects.inclusion_second_axis;
        assert!(
            before.is_some(),
            "the override gives the silk a Second Axis"
        );
        let turned = StoneRenderEffects {
            c_axis_tilt_deg: 60.0,
            ..first
        };
        follow_crystal_axis(&mut ctx, &turned);
        assert_ne!(
            ctx.scene_effects.inclusion_second_axis, before,
            "follows the axis"
        );
        follow_crystal_axis(&mut ctx, &StoneRenderEffects::default());
        assert_eq!(
            ctx.scene_effects.inclusion_second_axis, None,
            "cleared with the override"
        );
    }

    #[test]
    fn both_derived_axes_follow_the_material_and_the_override() {
        let built_in = |name: &str| GemMaterial::by_name(name).expect("a built-in material");
        let effects = with_second_axis();
        let without_turn = StoneRenderEffects {
            c_axis_second_azimuth_deg: None,
            ..effects
        };
        let present = |axes: DerivedAxes| (axes.alpha.is_some(), axes.silk.is_some());

        let tanzanite = built_in("Tanzanite");
        let sapphire = built_in("Sapphire");
        let silky = uniaxial_with_families();
        assert_eq!(present(derived_axes(Some(&tanzanite), &effects)), (true, false));
        assert_eq!(present(derived_axes(Some(&sapphire), &effects)), (false, true));
        assert_eq!(
            present(derived_axes(Some(&sapphire), &without_turn)),
            (false, false)
        );
        let both = derived_axes(Some(&silky), &effects);
        assert_eq!(present(both), (true, true));
        assert_eq!(both.alpha.map(|axis| axis.to_array()), both.silk);

        let diamond = built_in("Diamond");
        assert_eq!(derived_axes(Some(&diamond), &effects), DerivedAxes::default());
        assert_eq!(
            derived_axes(Some(&tanzanite), &StoneRenderEffects::default()),
            DerivedAxes::default()
        );
        assert_eq!(derived_axes(None, &effects), DerivedAxes::default());
    }

    #[test]
    fn following_the_axis_leaves_the_silk_alone_without_inclusions() {
        let mut ctx = RenderContext {
            material_override: Some(uniaxial_with_families()),
            ..RenderContext::default()
        };
        follow_crystal_axis(&mut ctx, &with_second_axis());
        assert!(ctx.alpha_axis_override.is_some());
        assert_eq!(ctx.scene_effects.inclusion_second_axis, None);

        ctx.scene_effects.inclusions = Some(pleochroma::optics::inclusions::spec::InclusionSpec {
            preset: "Fine Silk".to_owned(),
            density: 0.5,
            turn_deg: None,
            sheen: None,
            color: None,
        });
        follow_crystal_axis(&mut ctx, &with_second_axis());
        assert!(ctx.alpha_axis_override.is_some());
        assert!(ctx.scene_effects.inclusion_second_axis.is_some());

        follow_crystal_axis(&mut ctx, &StoneRenderEffects::default());
        assert_eq!(ctx.alpha_axis_override, None);
        assert_eq!(ctx.scene_effects.inclusion_second_axis, None);
    }
}
