//! The Crystal Axis of a render, from the two places it can come from: the design (while the
//! render is linked to it) or the per-user setting of the Render panel.
//!
//! While linked, the design's own `[render_effects]` win, as its stone width and material do:
//! the stone the page shows is the stone the design describes, so a design saved with an axis
//! (or with none) renders the same on every surface. The per-user setting applies only to an
//! unlinked render (a header material with no design behind it).
//!
//! The same rules answer what the picture shows: [`shown_material`], [`traced_effects`] and
//! [`shown_axes`] are the material, effects and axes the render traces (the Crystal Axis
//! overlay and the silk directions ask for them), and [`axis_angle_text`] and
//! [`doubling_shown`] are the HUD's Axis and Doubling figures.

use pleochroma::{cast::f64_to_f32, optics::materials::GemMaterial};
use pleochroma_cut_core::{CrystalOrientation, Design, StoneRenderEffects};
use pleochroma_editor::crystal_axis::{
    EffectiveAxes, angle_to_table_normal_deg, effective_axes, has_crystal_axis,
};

use super::{RenderSettings, c_axis_from_angles, render_material};
use crate::stone_tab::stone_material;

/// Whether the material a render traces is biaxial, so the Render panel offers a Second Axis
/// (a uniaxial or isotropic stone has none). `false` when the linked design's material
/// resolves to nothing.
#[must_use]
pub fn render_material_is_biaxial(
    settings: &RenderSettings,
    design: Option<&Design>,
    custom_materials: &[GemMaterial],
) -> bool {
    render_gem(settings, design, custom_materials)
        .is_some_and(|gem| gem.biaxial_delta_beta_alpha.is_some())
}

/// The Render panel's line for a biaxial material ([`pleochroma_cut_core::biaxial_axes_text`]:
/// which direction each axis sets, and 2V); empty for any other material.
#[must_use]
pub fn render_material_biaxial_text(
    settings: &RenderSettings,
    design: Option<&Design>,
    custom_materials: &[GemMaterial],
) -> String {
    render_gem(settings, design, custom_materials)
        .and_then(|gem| pleochroma_cut_core::biaxial_axes_text(&gem))
        .unwrap_or_default()
}

/// The material the picture traces on `design` for `settings`.
///
/// While Linked to Design is on it is the linked design's own [`stone_material`]; otherwise
/// the Render Settings' own material (a custom material of that name first, then the
/// built-in one). `None` when nothing resolves.
///
/// The Crystal Axis overlay and the silk directions ask for it: the axes, the overlay's
/// markers and the silk all belong to the stone the render actually traces.
#[must_use]
pub fn shown_material(
    settings: &RenderSettings,
    design: Option<&Design>,
    custom_materials: &[GemMaterial],
) -> Option<GemMaterial> {
    match design {
        Some(design) if settings.link_material => stone_material(design, custom_materials),
        _ => render_gem(settings, None, custom_materials),
    }
}

/// The stone effects the render traces for `settings` on `design`.
///
/// While Linked to Design is on they are the design's own [`StoneRenderEffects`]; otherwise
/// the design's effects (its inclusions) with the Render Settings' Crystal Axis and Second
/// Axis, as [`RenderSettings::material_overrides_for`] applies them.
#[must_use]
pub fn traced_effects(settings: &RenderSettings, design: &Design) -> StoneRenderEffects {
    if settings.link_material {
        return design.render_effects;
    }
    StoneRenderEffects {
        c_axis_override_enabled: settings.axis.c_axis_override,
        c_axis_tilt_deg: f64::from(settings.c_axis_tilt_deg),
        c_axis_azimuth_deg: f64::from(settings.c_axis_azimuth_deg),
        c_axis_second_azimuth_deg: settings
            .axis
            .c_axis_second_on
            .then_some(f64::from(settings.c_axis_second_deg)),
        ..design.render_effects
    }
}

/// The axes the picture traces for `settings` on `design`, or `None` for an isotropic or
/// unresolved material: the shared [`effective_axes`] over [`traced_effects`] and
/// [`shown_material`].
///
/// A linked render follows the design's own `[render_effects]`; an unlinked one follows the
/// Render Settings' material with its own Crystal Axis override.
#[must_use]
pub fn shown_axes(
    settings: &RenderSettings,
    design: &Design,
    custom_materials: &[GemMaterial],
) -> Option<EffectiveAxes> {
    let material = shown_material(settings, Some(design), custom_materials)?;
    effective_axes(&traced_effects(settings, design), &material)
}

/// Which stone a view's axis lines belong to.
///
/// The Render picture traces what the Render Settings say ([`shown_material`],
/// [`traced_effects`]); the Solid and Diagram views draw the design itself, whose handle
/// edits it, so an unlinked render never decides their axes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AxisOwner {
    /// The Render view's picture.
    Picture,
    /// The design, as the Solid and Diagram views show it.
    Design,
}

impl AxisOwner {
    /// The material whose axes and silk the view draws; `None` when nothing resolves.
    #[must_use]
    pub fn material(
        self,
        settings: &RenderSettings,
        design: &Design,
        custom_materials: &[GemMaterial],
    ) -> Option<GemMaterial> {
        match self {
            Self::Picture => shown_material(settings, Some(design), custom_materials),
            Self::Design => stone_material(design, custom_materials),
        }
    }

    /// The stone effects the view's axes and silk come from.
    #[must_use]
    pub fn effects(self, settings: &RenderSettings, design: &Design) -> StoneRenderEffects {
        match self {
            Self::Picture => traced_effects(settings, design),
            Self::Design => design.render_effects,
        }
    }

    /// The axes the view draws, or `None` for an isotropic or unresolved material.
    #[must_use]
    pub fn axes(
        self,
        settings: &RenderSettings,
        design: &Design,
        custom_materials: &[GemMaterial],
    ) -> Option<EffectiveAxes> {
        let material = self.material(settings, design, custom_materials)?;
        effective_axes(&self.effects(settings, design), &material)
    }
}

/// The HUD's Axis figure for the axes [`shown_axes`] gave: the angle between the shown Crystal
/// Axis and the table normal, rounded to whole degrees ("12°"); empty without an axis.
#[must_use]
pub fn axis_angle_text(axes: Option<&EffectiveAxes>) -> String {
    axes.map_or_else(String::new, |axes| {
        let deg = angle_to_table_normal_deg(axes.gamma);
        format!("{deg:.0}\u{b0}")
    })
}

/// Whether the HUD shows a Doubling figure: the material the render traces on `design` for
/// `settings` is anisotropic (a uniaxial or biaxial stone doubles; an isotropic one never
/// does).
///
/// `false` when no material resolves.
#[must_use]
pub fn doubling_shown(
    settings: &RenderSettings,
    design: Option<&Design>,
    custom_materials: &[GemMaterial],
) -> bool {
    shown_material(settings, design, custom_materials)
        .is_some_and(|material| has_crystal_axis(&material))
}

/// The gem a render traces: a custom material of that name first, else the built-in one.
fn render_gem(
    settings: &RenderSettings,
    design: Option<&Design>,
    custom_materials: &[GemMaterial],
) -> Option<GemMaterial> {
    let material = render_material(settings, design, custom_materials).ok()?;
    custom_materials
        .iter()
        .find(|custom| custom.name.eq_ignore_ascii_case(&material.name))
        .cloned()
        .or_else(|| GemMaterial::by_name(&material.name))
}

/// The `(Crystal Axis, Second Axis)` override pair of a render: the axis when `on`, else none;
/// the Second Axis (alpha) only with an axis and a turn.
///
/// The axis is the vector of the angle sliders ([`c_axis_from_angles`]), so a render without a
/// Second Axis uses that axis alone. The Second Axis turns about the CANONICAL axis line
/// (`CrystalOrientation::alpha`, the one the planner rows, the hand-off and the sheet use), so a
/// turn means the same direction whichever end of the axis line the slider vector points to.
#[must_use]
pub(super) fn axis_pair(
    on: bool,
    tilt_deg: f32,
    azimuth_deg: f32,
    second_turn_deg: Option<f32>,
) -> (Option<[f32; 3]>, Option<[f32; 3]>) {
    if !on {
        return (None, None);
    }
    let gamma = c_axis_from_angles(tilt_deg, azimuth_deg);
    let alpha = second_turn_deg.and_then(|turn| {
        CrystalOrientation::from_angles(
            f64::from(tilt_deg),
            f64::from(azimuth_deg),
            Some(f64::from(turn)),
        )
        .alpha()
        .map(|alpha| alpha.to_array())
    });
    (Some(gamma.to_array()), alpha)
}

/// A design's stone effects as the render's overrides hold them, in `f32`.
///
/// They are the `(Crystal Axis, Second Axis)` override pair ([`axis_pair`]), the inclusion
/// haze `sigma_s` and the facet-edge rounding radius.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DesignValues {
    /// The Crystal Axis override; `None` when the design's override is off.
    pub c_axis_override: Option<[f32; 3]>,
    /// The Second Axis (alpha); `None` without an axis or a turn.
    pub c_axis_second: Option<[f32; 3]>,
    /// Inclusion scattering `sigma_s` per model unit; `0.0` is off.
    pub inclusion_sigma_s: f32,
    /// Facet-edge rounding radius in model units; `0.0` is off.
    pub edge_rounding_radius: f32,
}

/// [`axis_pair`] and the haze and rounding of a design's stone effects.
#[must_use]
pub fn design_values(effects: &StoneRenderEffects) -> DesignValues {
    // f32 is the render overrides' storage precision: the slider angles are degrees in
    // 0..=360 and the haze and rounding coefficients are small.
    let (c_axis_override, c_axis_second) = axis_pair(
        effects.c_axis_override_enabled,
        f64_to_f32(effects.c_axis_tilt_deg),
        f64_to_f32(effects.c_axis_azimuth_deg),
        effects.c_axis_second_azimuth_deg.map(f64_to_f32),
    );
    DesignValues {
        c_axis_override,
        c_axis_second,
        inclusion_sigma_s: f64_to_f32(effects.inclusion_sigma_s),
        edge_rounding_radius: f64_to_f32(effects.edge_rounding_radius),
    }
}
