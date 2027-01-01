//! What a metrics or tilt job measures: the scene built from the app state, and the cheap
//! key that says whether a stored result still describes it.
//!
//! The key is compared on every refresh of the Checks tab, so it is built from plain
//! fields only (no plane copies, no material cloning).

use std::sync::Arc;

use pleochroma::{
    color::metrics::figure_head_deg,
    optics::raytracer::{LightingPreset, camera::FACE_UP_PITCH},
    renderer::env_map::EnvironmentMap,
};
use pleochroma_web_core::{
    scene::{LightingSpec, SceneSpec},
    settings::{SceneInputs, render_material, scene_spec_with_frosting},
};

use super::Kind;
use crate::{
    app_state::AppState,
    design_props::{narrow, render_settings},
};

/// Every custom material of the session: those opened files brought, then those made in
/// the Stone tab (a name in both lists counts once).
fn custom_materials(state: &AppState) -> Vec<pleochroma::optics::materials::GemMaterial> {
    crate::document::custom_catalogue(state)
}

/// The id the held HDR map is given in a metrics request (there is only ever one).
pub(super) const HDR_ID: u64 = 1;

/// The scene to measure and the map it is lit by.
pub(super) struct Inputs {
    pub(super) tools: Vec<pleochroma::geometry::tool::ToolPrimitive>,
    /// The stone, material and light (frame size and exposure are irrelevant here).
    pub(super) spec: SceneSpec,
    /// The HDR map when it is the chosen lighting.
    pub(super) hdr: Option<Arc<EnvironmentMap>>,
}

/// The scene the Checks tab measures, from the current solve, material and lighting.
///
/// The pose is that of the ratings, table up (yaw 0, [`FACE_UP_PITCH`]), whatever the
/// picture's camera shows: the numbers describe the stone and are the rated figures under
/// the Grading tray. The tilt sweep moves the camera itself and ignores this pose.
///
/// Under an HDR map that turns with the camera, the reading takes the turn of its own
/// camera, the one at yaw 0: the map's own turn and no more. So orbiting the picture moves
/// no figure, and the Turns with the Camera switch moves them only through the map turn it
/// rewrites to keep the picture.
///
/// # Errors
///
/// A sentence when there is nothing to measure: no current solve, no facets, or a linked
/// material that resolves to nothing.
pub(super) fn scene_inputs(state: &AppState) -> Result<Inputs, String> {
    let generation = state.session.current_generation();
    let planes = state
        .solve
        .current_planes(generation)
        .ok_or_else(|| "Solve the design to measure it.".to_owned())?;
    if planes.is_empty() {
        return Err("The design has no facets to measure yet.".to_owned());
    }
    let tiers = state
        .solve
        .current_tiers(generation)
        .ok_or_else(|| "Solve the design to measure it.".to_owned())?;
    let settings = render_settings(state, true);
    let customs = custom_materials(state);
    let material = render_material(&settings, Some(&state.session.design), &customs)?;
    let hdr = state.hdr.active();
    // The finishes travel with the scene: the metrics pass and the tilt sweep both score the
    // frosted facets.
    let mut spec = scene_spec_with_frosting(
        &settings,
        &SceneInputs {
            library: &[],
            planes,
            material: &material,
            custom_materials: &customs,
            width: 64,
            height: 64,
            hdr_id: hdr.as_ref().map(|_| HDR_ID),
        },
        &state.session.design.frosted_planes_from_solved(tiers),
    );
    spec.camera.yaw = 0.0;
    spec.camera.pitch = FACE_UP_PITCH;
    let (tools, _) = state
        .session
        .design
        .concave_tools_from_solved(tiers)
        .map_err(|error| error.to_string())?;
    Ok(Inputs { tools, spec, hdr })
}

/// Everything a stored result depends on. Two equal keys mean the same numbers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Key {
    document: u64,
    generation: u64,
    material: String,
    linked: bool,
    stone_width: u32,
    /// Inclusions and edge rounding (metrics only).
    effects: [u32; 2],
    /// The Crystal Axis: tilt, azimuth and the Second Axis turn (`u32::MAX` when not set);
    /// zero while the override is off. Both measurements use it: the tilt sweep scores the
    /// stone as oriented.
    axis: [u32; 3],
    c_axis_on: bool,
    /// What lights the view and where its head is (metrics only: the tilt sweep is scored
    /// under the tilt standard).
    light: LightKey,
    /// The frosted-girdle toggle and the design's frosted planes (both measurements score the
    /// frosted stone, so both keys carry them).
    frosting: (bool, Vec<u32>),
    customs: crate::operations::InputFingerprint,
}

/// The parts of the lighting that move the figures of the view; all empty for the tilt
/// sweep.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct LightKey {
    /// The preset (`LightingPreset::index`); `None` under a loaded HDR map. The Contrast
    /// view counts as the Grading tray, whose figures it has.
    preset: Option<i32>,
    /// The light position of a rig that the light moves: zero under the Grading tray (and the
    /// Contrast view), whose standard sky stays with the viewer, and under a map.
    pose: [u32; 2],
    /// The head shadow the figures are scored with ([`figure_head_deg`]); zero for a
    /// lighting whose figures have none.
    head: u32,
    /// [`crate::hdr::HdrState::identity`].
    map: usize,
    /// The turn of the chosen map in degrees (as bits); zero without one. A map that follows
    /// the camera adds nothing: the figures are those of the camera at yaw 0.
    turn: u32,
    /// The file name of the loaded map, for the caption of the reading stored under this key.
    map_name: Option<Arc<str>>,
}

impl LightKey {
    /// The key of the lighting `spec` for the map `identity`, its turn `turn_deg` and its
    /// file name `map_name`.
    fn new(
        spec: &LightingSpec,
        identity: usize,
        turn_deg: f32,
        map_name: Option<Arc<str>>,
    ) -> Self {
        let turn = if identity == 0 { 0 } else { turn_deg.to_bits() };
        // An identity above 1 is a loaded map, which lights the view alone. At 1 the map is
        // chosen but not loaded, and the preset still counts.
        if identity > 1 {
            return Self {
                map: identity,
                turn,
                map_name,
                ..Self::default()
            };
        }
        let preset = LightingPreset::from_index(spec.preset_index);
        let head = figure_head_deg(
            &preset
                .studio(1.0, spec.light_yaw, spec.light_pitch)
                .with_head_shadow(spec.head_shadow_deg),
        )
        .map_or(0, f32::to_bits);
        let (preset, pose) = if preset.stays_with_viewer() {
            (LightingPreset::IsoHemisphere, [0, 0])
        } else {
            (
                preset,
                [spec.light_yaw.to_bits(), spec.light_pitch.to_bits()],
            )
        };
        Self {
            preset: Some(preset.index()),
            pose,
            head,
            map: identity,
            turn,
            // The preset lights this reading, whatever map is chosen.
            map_name: None,
        }
    }
}

impl Key {
    /// The file name of the map in this key, `None` for a preset or a map without a name.
    pub(super) fn map_name(&self) -> Option<&str> {
        self.light.map_name.as_deref()
    }

    /// The key of `kind` for the app as it stands, `None` while no solve is current.
    ///
    /// The tilt sweep ignores inclusions, edge rounding, the lighting rig, the light
    /// position, the head shadow, the HDR map and its turn (it is scored under the tilt
    /// standard), so those parts of its key stay empty and changing them does not stale its
    /// curves. Of the lighting the metrics key holds what moves the figures of the view and
    /// no more. The crystal orientation (the axis and the Second Axis) and the frosting are
    /// part of both keys. A design edit moves the generation, which is part of both.
    pub(super) fn new(state: &AppState, kind: Kind) -> Option<Self> {
        let generation = state.session.current_generation();
        state.solve.current_planes(generation)?;
        let tiers = state.solve.current_tiers(generation)?;
        let settings = render_settings(state, true);
        // The inclusion haze, edge rounding and frosted girdle belong to the design.
        let effects = state.session.design.render_effects;
        let metrics = kind == Kind::Metrics;
        let effect = |on: bool, value: f32| if on { value.to_bits() } else { 0 };
        let light = if metrics {
            LightKey::new(
                &settings.lighting_spec(),
                state.hdr.identity(),
                settings.hdr_yaw_deg,
                state.hdr.name(),
            )
        } else {
            LightKey::default()
        };
        Some(Self {
            document: state.operations.document_id(),
            generation,
            material: settings.material,
            linked: settings.link_material,
            stone_width: settings.stone_width_mm.to_bits(),
            effects: [
                effect(metrics, narrow(effects.inclusion_sigma_s)),
                effect(metrics, narrow(effects.edge_rounding_radius)),
            ],
            axis: [
                effect(settings.axis.c_axis_override, settings.c_axis_tilt_deg),
                effect(settings.axis.c_axis_override, settings.c_axis_azimuth_deg),
                if settings.axis.c_axis_override && settings.axis.c_axis_second_on {
                    settings.c_axis_second_deg.to_bits()
                } else {
                    u32::MAX
                },
            ],
            c_axis_on: settings.axis.c_axis_override,
            light,
            frosting: (
                effects.girdle_frosted,
                state.session.design.frosted_planes_from_solved(tiers),
            ),
            customs: crate::operations::InputFingerprint::from_parts([serde_json::to_vec(
                &crate::document::custom_catalogue(state),
            )
            .ok()?
            .as_slice()]),
        })
    }
}
