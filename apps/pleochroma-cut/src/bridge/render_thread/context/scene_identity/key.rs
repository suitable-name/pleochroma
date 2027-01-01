//! What the picture is made of, in four groups: the stone, the material, the view and the
//! light. Each scene value stands in exactly one group, and each group has one comparison.
//!
//! Floats are compared by bit pattern, so a `NaN` can never make a key unequal to itself; the
//! big shared buffers by `Arc` identity (a writer always replaces the `Arc` when their content
//! changes).

use super::super::{PlanesOwner, RenderContext, ViewColor, scene_queries::JobLight};
use crate::settings::model::Backdrop;
use glam::Vec3;
use pleochroma::{
    geometry::{plane::GpuFacetPlane, tool::ToolPrimitive},
    optics::{fluorescence::Fluorescence, materials::GemMaterial, raytracer::LightingPreset},
    renderer::{engine::EngineSpec, env_map::EnvironmentMap},
};
use pleochroma_cut_core::material::pattern::ColorPattern;
use pleochroma_net::scene::effects::SceneEffects;
use std::sync::{Arc, Weak};

/// Everything a remote `SceneState` (and the local tracer) is built from, captured for
/// comparison.
pub(super) struct SceneKey {
    stone: StoneKey,
    material: MaterialKey,
    view: ViewKey,
    light: LightKey,
}

/// The deepest group of the key that changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Moved {
    Nothing,
    Light,
    View,
    Material,
}

impl SceneKey {
    pub(super) fn of(ctx: &RenderContext) -> Self {
        Self {
            stone: StoneKey::of(ctx),
            material: MaterialKey::of(ctx),
            view: ViewKey::of(ctx),
            light: LightKey::of(ctx),
        }
    }

    /// Whether every group still matches `ctx`; nothing is taken over.
    pub(super) fn matches(&self, ctx: &RenderContext) -> bool {
        self.stone.matches(ctx)
            && self.material.matches(ctx)
            && self.view == ViewKey::of(ctx)
            && self.light.matches(ctx)
    }

    /// Takes over the groups of `ctx` that differ, and only those, and answers the deepest
    /// one. A changed stone counts as [`Moved::Material`].
    pub(super) fn follow(&mut self, ctx: &RenderContext) -> Moved {
        // Shallow to deep: the last group that differs is the answer.
        let mut moved = if self.light.matches(ctx) {
            Moved::Nothing
        } else {
            self.light = LightKey::of(ctx);
            Moved::Light
        };
        let view = ViewKey::of(ctx);
        if self.view != view {
            self.view = view;
            moved = Moved::View;
        }
        if !self.material.matches(ctx) {
            self.material = MaterialKey::of(ctx);
            moved = Moved::Material;
        }
        if !self.stone.matches(ctx) {
            self.stone = StoneKey::of(ctx);
            moved = Moved::Material;
        }
        moved
    }
}

/// The stone that is traced.
struct StoneKey {
    owner: PlanesOwner,
    planes: Arc<Vec<GpuFacetPlane>>,
    tools: Arc<Vec<ToolPrimitive>>,
    /// Compared by value: a claim that finds the list unchanged keeps the `Arc`, and a
    /// changed list is a changed scene either way.
    frosted: Arc<Vec<u32>>,
    /// Compared by value: the record is empty (no allocation) for every stone without render
    /// physics, and small otherwise.
    effects: SceneEffects,
    girdle_frosted: bool,
}

impl StoneKey {
    fn of(ctx: &RenderContext) -> Self {
        Self {
            owner: ctx.planes_owner,
            planes: Arc::clone(&ctx.active_planes),
            tools: Arc::clone(&ctx.active_tools),
            frosted: Arc::clone(&ctx.active_frosted),
            effects: ctx.scene_effects.clone(),
            girdle_frosted: ctx.switches.girdle_frosted,
        }
    }

    /// The owner counts without the editor's edit: which edit the planes come from is
    /// bookkeeping, not picture.
    fn matches(&self, ctx: &RenderContext) -> bool {
        let Self {
            owner,
            planes,
            tools,
            frosted,
            effects,
            girdle_frosted,
        } = self;
        owner.same_stone(ctx.planes_owner)
            && Arc::ptr_eq(planes, &ctx.active_planes)
            && Arc::ptr_eq(tools, &ctx.active_tools)
            && **frosted == *ctx.active_frosted
            && *effects == ctx.scene_effects
            && *girdle_frosted == ctx.switches.girdle_frosted
    }
}

/// What the stone is made of.
struct MaterialKey {
    /// The traced material by value ([`RenderContext::base_material`]): the name, the override
    /// and the custom list are not members, only what they resolve to.
    base: Option<GemMaterial>,
    /// The view-only body color that actually applies (`None` while it is dormant), see
    /// `RenderContext::effective_view_body_color`. Compared with [`ViewColor::renders_like`].
    view_color: Option<ViewColor>,
    view_pattern: Option<ColorPattern>,
    fluorescence: Option<Arc<Fluorescence>>,
    numbers: MaterialNumbers,
}

impl MaterialKey {
    fn of(ctx: &RenderContext) -> Self {
        Self {
            base: ctx.base_material().cloned(),
            view_color: ctx.effective_view_body_color().cloned(),
            view_pattern: ctx.current_view_color_pattern().cloned(),
            fluorescence: ctx.active_fluorescence(),
            numbers: MaterialNumbers::of(ctx),
        }
    }

    /// Compared in place, with nothing copied, since the render loop asks every frame.
    fn matches(&self, ctx: &RenderContext) -> bool {
        let Self {
            base,
            view_color,
            view_pattern,
            fluorescence,
            numbers,
        } = self;
        same_material(base.as_ref(), ctx.base_material())
            && match (view_color, ctx.effective_view_body_color()) {
                (None, None) => true,
                (Some(held), Some(shown)) => held.renders_like(shown),
                _ => false,
            }
            && view_pattern.as_ref() == ctx.current_view_color_pattern()
            && same_arc(fluorescence.as_ref(), ctx.active_fluorescence().as_ref())
            && *numbers == MaterialNumbers::of(ctx)
    }
}

/// Whether both are absent or the same stone.
///
/// A material holding a `NaN` is unequal to itself, so an unequal pair is compared once more by
/// its text, where a `NaN` reads as itself. Without this every question would count as a new
/// material.
fn same_material(held: Option<&GemMaterial>, now: Option<&GemMaterial>) -> bool {
    held == now
        || held
            .zip(now)
            .is_some_and(|(held, now)| format!("{held:?}") == format!("{now:?}"))
}

/// The numbers laid over the material, as bit patterns.
#[derive(Clone, Copy, PartialEq, Eq)]
struct MaterialNumbers {
    scattering: u32,
    edge_rounding: u32,
    stone_width: u32,
    crystal_axis: Option<[u32; 3]>,
    second_axis: Option<[u32; 3]>,
    /// [`RenderContext::frozen_absorption_scale`], the scale a job's material keeps.
    frozen_scale: Option<u32>,
}

impl MaterialNumbers {
    fn of(ctx: &RenderContext) -> Self {
        Self {
            scattering: ctx.inclusion_sigma_s.to_bits(),
            edge_rounding: ctx.edge_rounding_radius.to_bits(),
            stone_width: ctx.stone_width_mm.to_bits(),
            crystal_axis: ctx.c_axis_override.map(axis_bits),
            second_axis: ctx.alpha_axis_override.map(axis_bits),
            frozen_scale: ctx.frozen_absorption_scale().map(f32::to_bits),
        }
    }
}

/// Where the stone is seen from and how the picture is made.
#[derive(Clone, Copy, PartialEq, Eq)]
struct ViewKey {
    engine: EngineSpec,
    size: [u32; 2],
    bounces: u32,
    yaw: u32,
    pitch: u32,
    roll: u32,
    pan: [u32; 2],
    distance: u32,
    /// The clamped stone pose (tilt, turn, spin), which both tabs show.
    stone_pose: [u32; 3],
}

impl ViewKey {
    fn of(ctx: &RenderContext) -> Self {
        Self {
            engine: ctx.engine,
            size: [ctx.width, ctx.height],
            bounces: ctx.max_bounces,
            yaw: ctx.yaw.to_bits(),
            pitch: ctx.pitch.to_bits(),
            roll: ctx.camera_roll.to_bits(),
            pan: ctx.view_pan().map(f32::to_bits),
            distance: ctx.distance.to_bits(),
            stone_pose: ctx.effective_stone_pose().to_array().map(f32::to_bits),
        }
    }
}

/// How the stone is lit. A change of this group alone leaves the pose as it is.
///
/// The Tray Reflection belongs here: a mirror disables every pose-keyed accelerator (the
/// instant re-shade and the viewport path cache), so nothing cached for a pose holds a
/// mirrored picture.
///
/// The map is held weakly, so the key never keeps a map alive. Comparing addresses is safe
/// without a counter: a `Weak` keeps the address from being used again.
struct LightKey {
    env_map: Option<Weak<EnvironmentMap>>,
    numbers: LightNumbers,
}

impl LightKey {
    fn of(ctx: &RenderContext) -> Self {
        Self {
            env_map: ctx.env_map.as_ref().map(Arc::downgrade),
            numbers: LightNumbers::of(ctx),
        }
    }

    fn matches(&self, ctx: &RenderContext) -> bool {
        let Self { env_map, numbers } = self;
        let same_map = match (env_map, &ctx.env_map) {
            (None, None) => true,
            (Some(held), Some(map)) => std::ptr::eq(held.as_ptr(), Arc::as_ptr(map)),
            _ => false,
        };
        same_map && *numbers == LightNumbers::of(ctx)
    }
}

/// The lighting values, as bit patterns. The inputs of the effective exposure and tray value,
/// not the values themselves: those run the light meter.
#[derive(Clone, Copy, PartialEq, Eq)]
struct LightNumbers {
    preset: LightingPreset,
    yaw: u32,
    pitch: u32,
    exposure: u32,
    backdrop: Backdrop,
    glare: u32,
    head_shadow: u32,
    stone_shadow: bool,
    tray_reflection: u32,
    /// The HDR map's yaw bits and whether it follows the camera; zeros without a map, where
    /// they are not read.
    map_orientation: [u32; 2],
    /// The saved light of a job's view.
    frozen: Option<JobLight>,
}

impl LightNumbers {
    fn of(ctx: &RenderContext) -> Self {
        Self {
            preset: ctx.lighting_preset,
            yaw: ctx.light_yaw.to_bits(),
            pitch: ctx.light_pitch.to_bits(),
            exposure: ctx.exposure.to_bits(),
            backdrop: ctx.backdrop,
            glare: ctx.surface_glare.to_bits(),
            head_shadow: ctx.head_shadow_deg.to_bits(),
            stone_shadow: ctx.switches.stone_shadow,
            tray_reflection: ctx.tray_reflection.to_bits(),
            map_orientation: ctx.env_map.as_ref().map_or([0, 0], |_| {
                [
                    ctx.hdr_yaw.to_bits(),
                    u32::from(ctx.follows.hdr_follows_camera),
                ]
            }),
            frozen: ctx.job_light,
        }
    }
}

fn axis_bits(axis: Vec3) -> [u32; 3] {
    axis.to_array().map(f32::to_bits)
}

/// Whether both are absent, or both are the very same allocation.
fn same_arc<T>(a: Option<&Arc<T>>, b: Option<&Arc<T>>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        _ => false,
    }
}
