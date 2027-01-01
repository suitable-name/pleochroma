//! Every value the picture is made of is in the key, and in the group that says what has to
//! be thrown away when it changes.

use super::super::{
    super::{PlanesOwner, RenderContext, ViewColor, ViewFollows},
    key::Moved,
};
use crate::settings::model::Backdrop;
use glam::Vec3;
use pleochroma::{
    geometry::tool::ToolPrimitive,
    optics::{
        absorption::AbsorptionBand,
        fluorescence::{EmissionBand, Fluorescence, FluorescentEmitter},
        materials::GemMaterial,
        raytracer::LightingPreset,
    },
    renderer::{engine::RenderEngine, env_map::EnvironmentMap},
};
use std::sync::Arc;

/// A named edit of the context.
type Edit = (&'static str, fn(&mut RenderContext));

fn base() -> RenderContext {
    RenderContext {
        follows: ViewFollows {
            material_linked: false,
            ..ViewFollows::default()
        },
        ..RenderContext::default()
    }
}

fn map() -> Arc<EnvironmentMap> {
    Arc::new(EnvironmentMap::uniform(2, 2, [1.0; 3]))
}

fn with_map() -> RenderContext {
    RenderContext {
        env_map: Some(map()),
        ..base()
    }
}

fn one_emitter() -> Arc<Fluorescence> {
    Arc::new(Fluorescence::new(vec![FluorescentEmitter {
        excitation: vec![AbsorptionBand::new(420.0, 40.0, 0.3)],
        emission: vec![EmissionBand::new(615.0, 25.0, 1.0)],
        quantum_yield: 0.45,
    }]))
}

/// Each edit on a context of its own: the counters move as `moved` says.
fn check(start: fn() -> RenderContext, edits: &[Edit], moved: Moved) {
    let (scene_step, pose_step) = match moved {
        Moved::Nothing => (0, 0),
        Moved::Light => (1, 0),
        Moved::View | Moved::Material => (1, 1),
    };
    for (name, edit) in edits {
        let mut ctx = start();
        let scene = ctx.scene_generation();
        let pose = ctx.pose_generation();
        assert_eq!((scene, pose), (1, 1), "{name}: first question");
        assert_eq!(ctx.scene_generation(), scene, "{name}: stable");
        let material = ctx.material_generation();
        edit(&mut ctx);
        assert_eq!(ctx.scene_generation(), scene + scene_step, "{name}: scene");
        assert_eq!(ctx.pose_generation(), pose + pose_step, "{name}: pose");
        assert_eq!(
            ctx.material_generation(),
            material + u64::from(moved == Moved::Material),
            "{name}: material"
        );
    }
}

fn stone_edits() -> [Edit; 6] {
    [
        ("planes_owner", |c| {
            c.planes_owner = PlanesOwner::Catalogue { entry_id: 3 };
        }),
        ("active_planes", |c| {
            c.active_planes = Arc::new(c.active_planes.as_ref().clone());
        }),
        ("active_tools", |c| {
            let ball = ToolPrimitive::ball(Vec3::new(0.0, 0.3, 0.0), 0.1);
            c.active_tools = Arc::new(vec![ball]);
        }),
        ("active_frosted", |c| c.claim_active_frosted(vec![3])),
        ("facet_surfaces", |c| c.scene_effects.facet_surfaces = vec![5]),
        ("girdle_frosted", |c| c.switches.girdle_frosted = true),
    ]
}

fn material_edits() -> [Edit; 9] {
    [
        ("material_name", |c| c.material_name = "Spinel".to_string()),
        ("material_override", |c| {
            c.material_override = Some(GemMaterial::sapphire());
        }),
        ("view_body_color", |c| {
            c.view_body_color = Some(ViewColor::triple_only([0.2, 0.4, 2.8]));
        }),
        ("inclusion_sigma_s", |c| c.inclusion_sigma_s = 0.5),
        ("edge_rounding_radius", |c| c.edge_rounding_radius = 0.02),
        ("stone_width_mm", |c| c.stone_width_mm = 7.0),
        ("c_axis_override", |c| c.c_axis_override = Some(Vec3::X)),
        ("alpha_axis_override", |c| c.alpha_axis_override = Some(Vec3::X)),
        ("job_fluorescence", |c| c.job_fluorescence = Some(one_emitter())),
    ]
}

fn view_edits() -> [Edit; 14] {
    [
        ("yaw", |c| c.yaw += 0.1),
        ("pitch", |c| c.pitch += 0.1),
        ("camera_roll", |c| c.camera_roll = 0.5),
        ("pan x", |c| c.camera_pan = [0.3, 0.0]),
        ("pan y", |c| c.camera_pan = [0.0, 0.3]),
        ("frame_shift", |c| c.frame_shift = 0.1),
        ("distance", |c| c.distance += 1.0),
        ("tilt", |c| c.stone_pose.tilt_deg = 35.0),
        ("turn", |c| c.stone_pose.turn_deg = 120.0),
        ("spin", |c| c.stone_pose.spin_deg = 15.0),
        ("width", |c| c.width = 640),
        ("height", |c| c.height = 480),
        ("max_bounces", |c| c.max_bounces += 1),
        ("engine", |c| c.engine.engine = RenderEngine::RayTraced),
    ]
}

fn light_edits() -> [Edit; 10] {
    [
        ("lighting_preset", |c| c.lighting_preset = LightingPreset::Daylight),
        ("light_yaw", |c| c.light_yaw += 0.3),
        ("light_pitch", |c| c.light_pitch += 0.2),
        ("exposure", |c| c.exposure = 1.7),
        ("backdrop", |c| c.backdrop = Backdrop::Black),
        ("surface_glare", |c| c.surface_glare = 0.4),
        ("head_shadow_deg", |c| c.head_shadow_deg = 0.0),
        ("stone_shadow", |c| c.switches.stone_shadow = true),
        ("tray_reflection", |c| c.tray_reflection = 0.04),
        ("map set", |c| c.env_map = Some(map())),
    ]
}

fn map_edits() -> [Edit; 4] {
    [
        ("hdr_yaw", |c| c.hdr_yaw = 0.7),
        ("hdr_follows_camera", |c| c.follows.hdr_follows_camera = true),
        ("map cleared", |c| c.env_map = None),
        ("another map of equal pixels", |c| c.env_map = Some(map())),
    ]
}

fn idle_edits() -> [Edit; 5] {
    [
        ("the default exposure", |c| c.exposure = 1.0),
        ("hdr_yaw without a map", |c| c.hdr_yaw = 0.7),
        ("a tilt that clamps to zero", |c| c.stone_pose.tilt_deg = -5.0),
        ("camera_moving", |c| c.holds.camera_moving = true),
        ("target_samples", |c| c.target_samples = 8),
    ]
}

#[test]
fn each_input_of_the_picture_moves_its_own_group() {
    check(base, &stone_edits(), Moved::Material);
    check(base, &material_edits(), Moved::Material);
    check(base, &view_edits(), Moved::View);
    check(base, &light_edits(), Moved::Light);
    check(with_map, &map_edits(), Moved::Light);
    check(base, &idle_edits(), Moved::Nothing);
    // Two groups at once are one new scene and one new pose.
    let both: [Edit; 1] = [("exposure and yaw", |c| {
        c.exposure = 1.7;
        c.yaw += 0.1;
    })];
    check(base, &both, Moved::View);
}

#[test]
fn the_frozen_light_and_scale_of_a_job_are_part_of_the_scene() {
    let mut ctx = base();
    let scene = ctx.scene_generation();
    let pose = ctx.pose_generation();
    ctx.freeze_job_light(1.3, 0.5, false);
    assert_eq!(ctx.scene_generation(), scene + 1);
    assert_eq!(ctx.pose_generation(), pose);

    let mut ctx = RenderContext {
        material_override: Some(GemMaterial::sapphire().with_absorption_path_scale(2.0)),
        stone_width_mm: 7.0,
        ..base()
    };
    let scene = ctx.scene_generation();
    let pose = ctx.pose_generation();
    ctx.job_material_width = Some(6.0);
    assert_eq!(ctx.scene_generation(), scene, "frozen for another width");
    ctx.job_material_width = Some(7.0);
    assert_eq!(ctx.scene_generation(), scene + 1);
    assert_eq!(ctx.pose_generation(), pose + 1);
}
