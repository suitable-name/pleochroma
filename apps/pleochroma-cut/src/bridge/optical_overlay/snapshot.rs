//! Immutable resolved scene used by the local analytical pass for every beauty backend.
use crate::bridge::render_thread::{MaterialOverrides, RenderContext, apply_optics_overrides};
use pleochroma::{
    geometry::{
        facet_finishes_with_frosted,
        plane::GpuFacetPlane,
        tool::{StoneGeometry, ToolPrimitive},
    },
    optics::{
        materials::GemMaterial,
        raytracer::{
            Camera, CameraError, DEFAULT_FOV_DEG, EnvironmentSource, FacetFinish, LightingPreset,
        },
    },
    render_setup::find_material,
    renderer::env_map::{EnvRotation, EnvironmentMap},
};
use pleochroma_editor::optical_view::{
    patterns::NOTE_NO_STONE,
    text::{optical_limitations, optical_refusal},
};
use std::sync::Arc;
/// The stone in the window: what the map and the rock layers trace. Handles and one material,
/// nothing measured.
#[derive(Clone)]
pub struct StoneInputs {
    /// The facet planes.
    pub planes: Arc<Vec<GpuFacetPlane>>,
    /// The concave tools cut out of the planes.
    pub tools: Arc<Vec<ToolPrimitive>>,
    /// The authored frosted facets.
    pub frosted: Arc<Vec<u32>>,
    /// Whether the girdle is frosted.
    pub girdle_frosted: bool,
    /// The traced material, without a width scale.
    pub material: GemMaterial,
}
impl StoneInputs {
    /// Why there is no stone to look at, if there is none.
    #[must_use]
    pub fn refusal(ctx: &RenderContext) -> Option<String> {
        ctx.material_unresolved.clone().or_else(|| {
            ctx.active_planes
                .is_empty()
                .then(|| NOTE_NO_STONE.to_owned())
        })
    }
    /// Captures the stone of the window.
    ///
    /// # Errors
    ///
    /// The sentence of [`Self::refusal`], or that the material cannot be resolved.
    pub fn capture(ctx: &RenderContext) -> Result<Self, String> {
        if let Some(reason) = Self::refusal(ctx) {
            return Err(reason);
        }
        let base = ctx
            .tinted_material_override()
            .or_else(|| find_material(&ctx.custom_materials, &ctx.material_name).cloned())
            .ok_or_else(|| "Material cannot be resolved".to_owned())?;
        let material = apply_optics_overrides(
            base,
            &MaterialOverrides {
                inclusion_sigma_s: ctx.inclusion_sigma_s,
                c_axis_override: ctx.c_axis_override,
                alpha_axis_override: ctx.alpha_axis_override,
                edge_rounding_radius: ctx.edge_rounding_radius,
                stone_width_mm: ctx.stone_width_mm,
            },
        );
        Ok(Self {
            planes: Arc::clone(&ctx.active_planes),
            tools: Arc::clone(&ctx.active_tools),
            frosted: Arc::clone(&ctx.active_frosted),
            girdle_frosted: ctx.switches.girdle_frosted,
            material,
        })
    }
    /// Whether `other` is the same stone for a trace.
    #[must_use]
    pub fn same_stone(&self, other: &Self) -> bool {
        (Arc::ptr_eq(&self.planes, &other.planes) || self.planes == other.planes)
            && (Arc::ptr_eq(&self.tools, &other.tools) || self.tools == other.tools)
            && (Arc::ptr_eq(&self.frosted, &other.frosted) || self.frosted == other.frosted)
            && self.girdle_frosted == other.girdle_frosted
            && self.material == other.material
    }
    /// The finish of each facet. Call it on a worker: it classifies every facet.
    #[must_use]
    pub fn finishes(&self) -> Vec<FacetFinish> {
        facet_finishes_with_frosted(&self.planes, self.girdle_frosted, &self.frosted)
    }
    /// The planes and the tools.
    #[must_use]
    pub fn geometry(&self) -> StoneGeometry<'_> {
        StoneGeometry {
            planes: &self.planes,
            tools: &self.tools,
        }
    }
}
/// What the workers of the overlay read of a scene. A capture clones handles and one material;
/// it measures nothing.
#[derive(Clone)]
pub struct OpticalSnapshot {
    pub generation: u64,
    pub owner: crate::bridge::render_thread::PlanesOwner,
    pub labels: Option<Arc<Vec<String>>>,
    /// The stone that is traced.
    pub stone: Arc<StoneInputs>,
    pub pose: [f32; 3],
    pub camera_roll: f32,
    /// The live view's pan (`RenderContext::view_pan`: the cutter's pan and the app's framing
    /// shift), so the overlay lies on the panned picture.
    pub camera_pan: [f32; 2],
    pub lighting: LightingPreset,
    pub light_pose: [f32; 2],
    pub head_shadow: f32,
    pub hdr: Option<Arc<EnvironmentMap>>,
    /// The turn of [`Self::hdr`] at the captured camera yaw (the map's yaw, plus the camera's
    /// when the map follows it); the identity without a map.
    pub hdr_rotation: EnvRotation,
    pub limitations: String,
}
impl OpticalSnapshot {
    /// Why the diagnostic pass cannot run for this scene, if it cannot. Cheap: the
    /// controller asks every tick, before it decides whether a cached capture is reusable.
    pub fn refusal(ctx: &RenderContext) -> Option<String> {
        optical_refusal(
            ctx.material_unresolved.as_deref(),
            !ctx.active_planes.is_empty(),
            !ctx.effective_stone_pose().is_identity(),
            ctx.env_map.is_some(),
            ctx.lighting_preset,
        )
    }
    /// Captures the scene.
    ///
    /// # Errors
    ///
    /// The refusal of the map, or why there is no stone.
    #[cfg(test)]
    pub fn capture(ctx: &mut RenderContext) -> Result<Self, String> {
        if let Some(reason) = Self::refusal(ctx) {
            return Err(reason);
        }
        let stone = Arc::new(StoneInputs::capture(ctx)?);
        Ok(Self::of_stone(ctx, stone))
    }
    /// The scene around `stone`; the caller has asked [`Self::refusal`].
    pub fn of_stone(ctx: &mut RenderContext, stone: Arc<StoneInputs>) -> Self {
        let limitations = optical_limitations(
            &stone.material,
            ctx.env_map.is_some(),
            ctx.lighting_preset,
            ctx.active_fluorescence().is_some(),
        );
        Self {
            generation: ctx.scene_generation(),
            owner: ctx.planes_owner,
            labels: super::labels::captured_labels(ctx),
            stone,
            pose: [ctx.yaw, ctx.pitch, ctx.distance],
            camera_roll: ctx.camera_roll,
            camera_pan: ctx.view_pan(),
            lighting: ctx.lighting_preset,
            light_pose: [ctx.light_yaw, ctx.light_pitch],
            head_shadow: ctx.head_shadow_deg,
            hdr: ctx.env_map.clone(),
            hdr_rotation: ctx.env_map.as_ref().map_or(EnvRotation::IDENTITY, |_| {
                ctx.hdr_orientation().rotation_for(ctx.yaw)
            }),
            limitations,
        }
    }
    /// The camera of the snapshot's pose, roll and pan.
    ///
    /// # Errors
    ///
    /// [`CameraError`] when the pose does not make a camera.
    pub fn camera(&self) -> Result<Camera, CameraError> {
        Ok(
            Camera::new(self.pose[0], self.pose[1], self.pose[2], DEFAULT_FOV_DEG)?
                .with_roll(self.camera_roll)
                .with_pan(self.camera_pan),
        )
    }
    pub fn geometry(&self) -> StoneGeometry<'_> {
        self.stone.geometry()
    }
    /// Unit exposure: illumination qualification is relative to environment ambient.
    /// Backdrop and surface glare are left at their defaults: the metrics ignore both
    /// (`metric_sky`), so they are not part of the optical input either.
    pub fn environment(&self) -> EnvironmentSource<'_> {
        self.hdr.as_deref().map_or_else(
            || {
                self.lighting
                    .studio(1.0, self.light_pose[0], self.light_pose[1])
                    .with_head_shadow(self.head_shadow)
            },
            |map| EnvironmentSource::hdr(map).with_hdr_rotation(self.hdr_rotation),
        )
    }
    /// Optical identity excludes presentation, exposure, beauty sample and bounce targets.
    pub fn same_input(&self, other: &Self) -> bool {
        self.owner.same_stone(other.owner)
            && self.pose.map(f32::to_bits) == other.pose.map(f32::to_bits)
            && self.camera_roll.to_bits() == other.camera_roll.to_bits()
            && self.camera_pan.map(f32::to_bits) == other.camera_pan.map(f32::to_bits)
            && self.lighting == other.lighting
            && self.light_pose.map(f32::to_bits) == other.light_pose.map(f32::to_bits)
            && self.head_shadow.to_bits() == other.head_shadow.to_bits()
            && self.hdr_rotation == other.hdr_rotation
            && (Arc::ptr_eq(&self.stone, &other.stone) || self.stone.same_stone(&other.stone))
            && match (&self.hdr, &other.hdr) {
                (None, None) => true,
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                _ => false,
            }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::render_thread::PictureSwitches;
    fn capture(ctx: &mut RenderContext) -> OpticalSnapshot {
        OpticalSnapshot::capture(ctx).unwrap()
    }
    #[test]
    fn a_capture_shares_the_stone_and_measures_nothing() {
        let mut ctx = RenderContext {
            material_override: Some(
                GemMaterial::sapphire().with_body_color_bands(&[[550.0, 60.0, 0.3]], 1.0),
            ),
            ..RenderContext::default()
        };
        let first = capture(&mut ctx);
        ctx.stone_width_mm = 9.0;
        let wider = capture(&mut ctx);
        assert!(Arc::ptr_eq(&first.stone.planes, &ctx.active_planes));
        assert!(Arc::ptr_eq(&first.stone.tools, &ctx.active_tools));
        assert!(Arc::ptr_eq(&first.stone.frosted, &ctx.active_frosted));
        assert!(first.same_input(&wider));
        assert_eq!(
            first.stone.material.absorption_path_scale.to_bits(),
            wider.stone.material.absorption_path_scale.to_bits()
        );
    }
    #[test]
    fn a_stone_is_captured_under_contrast_light_and_in_a_stone_pose() {
        let mut ctx = RenderContext {
            lighting_preset: LightingPreset::Aset,
            ..RenderContext::default()
        };
        ctx.stone_pose.tilt_deg = 40.0;
        assert!(OpticalSnapshot::refusal(&ctx).is_some());
        assert_eq!(StoneInputs::refusal(&ctx), None);
        let stone = StoneInputs::capture(&ctx).expect("a stone");
        assert!(Arc::ptr_eq(&stone.planes, &ctx.active_planes));
        assert!(Arc::ptr_eq(&stone.tools, &ctx.active_tools));
        assert!(Arc::ptr_eq(&stone.frosted, &ctx.active_frosted));
        assert!(!stone.girdle_frosted);
    }
    #[test]
    fn a_stone_capture_says_why_there_is_no_stone() {
        let no_planes = RenderContext {
            active_planes: Arc::new(Vec::new()),
            ..RenderContext::default()
        };
        let unresolved = RenderContext {
            material_unresolved: Some("Citrine X is not in the library.".to_owned()),
            ..RenderContext::default()
        };
        let both = RenderContext {
            active_planes: Arc::new(Vec::new()),
            material_unresolved: Some("Citrine X is not in the library.".to_owned()),
            ..RenderContext::default()
        };
        let unknown = RenderContext {
            material_name: "No Such Stone".to_owned(),
            material_override: None,
            material_unresolved: None,
            ..RenderContext::default()
        };
        let no_stone = Some("There is no solved stone to look at. Solve the design first.");
        let citrine = Some("Citrine X is not in the library.");
        let rows = [
            (&no_planes, no_stone, no_stone),
            (&unresolved, citrine, citrine),
            (&both, citrine, citrine),
            (&unknown, Some("Material cannot be resolved"), None),
        ];
        for (ctx, capture, refusal) in rows {
            assert_eq!(StoneInputs::capture(ctx).err().as_deref(), capture);
            assert_eq!(StoneInputs::refusal(ctx).as_deref(), refusal);
        }
    }
    #[test]
    fn the_same_stone_is_told_by_planes_tools_frosting_and_material_and_not_by_its_width() {
        let base = || RenderContext {
            material_override: Some(
                GemMaterial::sapphire().with_body_color_bands(&[[550.0, 60.0, 0.3]], 1.0),
            ),
            ..RenderContext::default()
        };
        let first = StoneInputs::capture(&base()).expect("a stone");
        let next = |change: &dyn Fn(&mut RenderContext)| {
            let mut ctx = base();
            change(&mut ctx);
            first.same_stone(&StoneInputs::capture(&ctx).expect("a stone"))
        };
        assert!(next(&|ctx| {
            ctx.exposure *= 2.0;
            ctx.light_yaw += 0.5;
            ctx.yaw += 0.4;
            ctx.lighting_preset = LightingPreset::Aset;
            ctx.stone_pose.tilt_deg = 40.0;
        }));
        assert!(next(&|ctx| ctx.stone_width_mm = 9.0));
        assert!(next(&|ctx| {
            ctx.active_planes = Arc::new((*ctx.active_planes).clone());
        }));
        assert!(!next(&|ctx| ctx.material_override = Some(GemMaterial::sapphire())));
        assert!(!next(&|ctx| {
            ctx.active_tools = Arc::new(vec![ToolPrimitive::cylinder(
                glam::Vec3::ZERO,
                glam::Vec3::X,
                0.1,
                1.0,
            )]);
        }));
        assert!(!next(&|ctx| ctx.switches.girdle_frosted = true));
        assert!(!next(&|ctx| ctx.active_frosted = Arc::new(vec![1, 3])));
        let mut narrow = base();
        let mut wide = base();
        wide.stone_width_mm = 9.0;
        assert!(capture(&mut narrow).same_input(&capture(&mut wide)));
    }
    #[test]
    fn exposure_and_sample_targets_reuse_data_but_lighting_material_and_geometry_do_not() {
        let mut ctx = RenderContext::default();
        let a = capture(&mut ctx);
        ctx.exposure *= 2.0;
        ctx.target_samples += 1;
        let redisplay = capture(&mut ctx);
        assert!(a.same_input(&redisplay));
        assert_ne!(a.generation, redisplay.generation);
        ctx.head_shadow_deg = 32.0;
        let shadow = capture(&mut ctx);
        assert!(!a.same_input(&shadow));
        ctx.material_override = Some(GemMaterial::sapphire());
        let material = capture(&mut ctx);
        assert!(!shadow.same_input(&material));
        ctx.active_tools = Arc::new(vec![ToolPrimitive::cylinder(
            glam::Vec3::ZERO,
            glam::Vec3::X,
            0.1,
            1.0,
        )]);
        let tools = capture(&mut ctx);
        assert!(!material.same_input(&tools));
    }
    /// The overlay lies on the panned picture: the pan is captured, moves the camera's eye and
    /// is part of the optical input.
    #[test]
    fn a_pan_is_part_of_the_optical_input_and_the_camera() {
        let mut ctx = RenderContext::default();
        let centred = capture(&mut ctx);
        assert_eq!(centred.camera_pan, [0.0, 0.0]);
        ctx.camera_pan = [0.3, -0.2];
        let panned = capture(&mut ctx);
        assert_eq!(panned.camera_pan, [0.3, -0.2]);
        assert!(!centred.same_input(&panned));
        assert!(panned.same_input(&capture(&mut ctx)));
        let centred = centred.camera().expect("the test pose is a valid camera");
        let panned = panned.camera().expect("the test pose is a valid camera");
        assert_ne!(centred.origin, panned.origin);
        assert_eq!(centred.forward, panned.forward);
    }
    /// The overlay is scored under the turned map: another yaw is another optical input, and a
    /// map that follows the camera carries the camera's yaw in.
    #[test]
    fn a_turned_hdr_map_is_part_of_the_optical_input() {
        let mut ctx = RenderContext {
            env_map: Some(Arc::new(EnvironmentMap::uniform(2, 2, [1.0, 1.0, 1.0]))),
            ..RenderContext::default()
        };
        let plain = capture(&mut ctx);
        assert!(plain.hdr_rotation.is_identity());
        ctx.hdr_yaw = 0.7;
        let turned = capture(&mut ctx);
        assert!(!turned.hdr_rotation.is_identity());
        assert!(!plain.same_input(&turned));
        ctx.hdr_yaw = 0.0;
        ctx.follows.hdr_follows_camera = true;
        ctx.yaw = 0.7;
        let following = capture(&mut ctx);
        assert_eq!(following.hdr_rotation, turned.hdr_rotation);
    }
    #[test]
    fn a_capture_of_a_newer_edit_of_the_same_stone_is_the_same_input() {
        use crate::bridge::render_thread::PlanesOwner;
        let mut ctx = RenderContext {
            planes_owner: PlanesOwner::Editor { generation: 1 },
            ..RenderContext::default()
        };
        let a = capture(&mut ctx);
        ctx.restamp_editor_generation(2);
        let b = capture(&mut ctx);
        ctx.planes_owner = PlanesOwner::Catalogue { entry_id: 1 };
        let c = capture(&mut ctx);
        assert!(a.same_input(&b));
        assert_eq!(a.generation, b.generation);
        assert!(!a.same_input(&c));
    }
    #[test]
    fn the_snapshot_carries_the_finishes_the_viewport_draws() {
        let mut ctx = RenderContext::default();
        let polished = capture(&mut ctx);
        assert!(
            polished.stone.finishes().is_empty(),
            "no frosting, the all-polished form"
        );
        ctx.switches.girdle_frosted = true;
        let girdle = capture(&mut ctx);
        assert_eq!(
            girdle.stone.finishes(),
            facet_finishes_with_frosted(&ctx.active_planes, true, &[])
        );
        assert!(girdle.stone.finishes().contains(&FacetFinish::Frosted));
        ctx.switches.girdle_frosted = false;
        ctx.active_frosted = Arc::new(vec![1, 3]);
        let facets = capture(&mut ctx);
        assert_eq!(
            facets.stone.finishes(),
            facet_finishes_with_frosted(&ctx.active_planes, false, &[1, 3])
        );
        assert_eq!(facets.stone.finishes()[1], FacetFinish::Frosted);
        assert_eq!(facets.stone.finishes()[3], FacetFinish::Frosted);
        assert!(
            !polished.same_input(&girdle),
            "a frosted girdle is another stone"
        );
        assert!(!girdle.same_input(&facets));
        assert!(
            !polished.same_input(&facets),
            "frosted facets are another stone"
        );
    }
    #[test]
    fn frosting_is_scored_so_only_rounding_is_listed_as_not_included() {
        let mut ctx = RenderContext {
            switches: PictureSwitches {
                girdle_frosted: true,
                ..PictureSwitches::default()
            },
            active_frosted: Arc::new(vec![2]),
            ..RenderContext::default()
        };
        let text = capture(&mut ctx).limitations;
        assert!(!text.contains("frosting"), "{text}");
        assert!(!text.contains("rounding"), "{text}");
        ctx.edge_rounding_radius = 0.05;
        let rounded = capture(&mut ctx).limitations;
        assert!(rounded.contains("rounding is not included"), "{rounded}");
        assert!(!rounded.contains("frosting"), "{rounded}");
    }
    #[test]
    fn backdrop_and_glare_do_not_change_the_optical_input() {
        let mut ctx = RenderContext::default();
        let a = capture(&mut ctx);
        ctx.surface_glare = 0.25;
        ctx.backdrop = crate::settings::model::Backdrop::White;
        let b = capture(&mut ctx);
        assert_ne!(a.generation, b.generation, "the beauty scene did change");
        assert!(
            a.same_input(&b),
            "the metrics read neither backdrop nor glare"
        );
    }
    /// A posed stone has no overlay on either tab: the reason is the chip text, and standing the
    /// stone as designed again brings the overlay back.
    #[test]
    fn a_stone_pose_refuses_the_overlay_on_both_tabs() {
        let mut ctx = RenderContext::default();
        assert_eq!(OpticalSnapshot::refusal(&ctx), None);
        ctx.stone_pose.tilt_deg = 40.0;
        assert_eq!(
            OpticalSnapshot::refusal(&ctx).as_deref(),
            Some("Not with a Stone Pose")
        );
        assert!(
            OpticalSnapshot::capture(&mut ctx).is_err(),
            "the capture is refused as well, whichever tab asks"
        );
        ctx.stone_pose = pleochroma::render_setup::StonePose::IDENTITY;
        assert_eq!(OpticalSnapshot::refusal(&ctx), None);
    }
    #[test]
    fn the_limitations_text_uses_american_spelling() {
        let mut ctx = RenderContext::default();
        let banded = GemMaterial::sapphire().with_body_color_bands(&[[550.0, 60.0, 0.3]], 1.0);
        ctx.material_override = Some(banded);
        let text = capture(&mut ctx).limitations;
        assert!(text.contains("color zoning"), "{text}");
        assert!(!text.to_lowercase().contains("colour"), "{text}");
        ctx.lighting_preset = LightingPreset::Aset;
        let refusal = OpticalSnapshot::refusal(&ctx).expect("ASET is refused");
        assert!(refusal.contains("colors"), "{refusal}");
        assert!(!refusal.to_lowercase().contains("colour"), "{refusal}");
    }
}
