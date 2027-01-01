//! The scene and pose counters: what restarts the picture and what leaves it alone.

use super::{
    super::{PlanesOwner, ViewColor, ViewFollows},
    *,
};
use glam::Vec3;
use pleochroma::{
    optics::{materials::GemMaterial, raytracer::LightingPreset},
    render_setup::StonePose,
    renderer::env_map::EnvironmentMap,
};
use pleochroma_net::scene::effects::SceneEffects;
use std::sync::Arc;

mod groups;

#[test]
fn a_scene_without_a_key_has_not_moved() {
    let mut ctx = RenderContext::default();
    assert_eq!(ctx.last_generation(), 0);
    assert!(!ctx.scene_moved_since(0));
    ctx.exposure = 1.7;
    assert!(!ctx.scene_moved_since(0), "no key");
    let seen = ctx.scene_generation();
    assert!(!ctx.scene_moved_since(seen));
    ctx.exposure = 1.9;
    assert!(ctx.scene_moved_since(seen), "the key does not match");
    ctx.scene_generation();
    assert!(ctx.scene_moved_since(seen), "another generation");
}

#[test]
fn changing_the_image_engine_or_its_taps_restarts_the_scene() {
    let mut ctx = RenderContext::default();
    let spectral = ctx.scene_generation();
    ctx.engine.engine = pleochroma::renderer::engine::RenderEngine::RayTraced;
    let ray = ctx.scene_generation();
    assert!(ray > spectral);
    ctx.engine.ray.aa_taps = 16;
    assert!(ctx.scene_generation() > ray);
}

#[test]
fn changing_only_the_view_color_band_rows_restarts_the_scene() {
    let triple = [0.2f32, 0.4, 2.8];
    let banded = |amplitude: f32| ViewColor {
        triple,
        bands: Some(vec![[460.0, 45.0, amplitude]]),
        variant: None,
    };
    let mut ctx = RenderContext {
        follows: ViewFollows {
            material_linked: false,
            ..ViewFollows::default()
        },
        ..Default::default()
    };
    ctx.view_body_color = Some(ViewColor::triple_only(triple));
    let first = ctx.scene_generation();
    assert_eq!(ctx.scene_generation(), first, "nothing changed since");

    ctx.view_body_color = Some(banded(0.25));
    let second = ctx.scene_generation();
    assert!(
        second > first,
        "adding the rows to the same triple restarts"
    );
    assert_eq!(ctx.scene_generation(), second);

    ctx.view_body_color = Some(banded(0.30));
    let third = ctx.scene_generation();
    assert!(third > second, "changing only the rows restarts");
    assert_eq!(ctx.scene_generation(), third);
}

/// The picture's view color can be a variant: picking one restarts the scene, repeating it
/// does not, and moving one peak of the same variant restarts it again.
#[test]
fn a_view_color_variant_restarts_the_scene_and_so_does_a_changed_peak() {
    use pleochroma::optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        materials::AbsorptionUnit,
    };
    use pleochroma_cut_core::material::VariantChoice;

    let variant = |peak: f32| {
        ViewColor::from_variant(
            "Sapphire",
            VariantChoice {
                key: "sapphire.test".to_string(),
                label: "Test".to_string(),
                absorption: AbsorptionTensor::uniaxial(
                    vec![AbsorptionBand::new(550.0, 40.0, peak)],
                    vec![AbsorptionBand::new(430.0, 40.0, 0.12)],
                ),
                unit: AbsorptionUnit::PerMm,
                reference_path_mm: 7.0,
            },
        )
    };
    let mut ctx = RenderContext {
        follows: ViewFollows {
            material_linked: false,
            ..ViewFollows::default()
        },
        ..Default::default()
    };
    ctx.view_body_color = Some(ViewColor::triple_only([0.2, 0.4, 2.8]));
    let first = ctx.scene_generation();

    ctx.view_body_color = Some(variant(0.2));
    let second = ctx.scene_generation();
    assert!(second > first, "a variant view color restarts");
    assert_eq!(ctx.scene_generation(), second, "nothing changed since");

    ctx.view_body_color = Some(variant(0.25));
    let third = ctx.scene_generation();
    assert!(
        third > second,
        "a changed peak of the same variant restarts"
    );
    assert_eq!(ctx.scene_generation(), third);
}

/// A design's color variant reaches the context inside the resolved `material_override`
/// (`MaterialSelection::apply_overrides` recolors the absorption tensor, the name stays), so
/// the scene key sees it through the material it compares by value: picking a variant, and
/// moving one band of the same variant, each start a new scene; repeating one does not.
#[test]
fn a_color_variant_on_the_material_override_restarts_the_scene() {
    use pleochroma::optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        materials::AbsorptionUnit,
    };

    let recolored = |peak: f32| {
        GemMaterial::sapphire().with_color_variant_tensor(
            AbsorptionTensor::uniaxial(
                vec![AbsorptionBand::new(550.0, 40.0, peak)],
                vec![AbsorptionBand::new(430.0, 40.0, 0.12)],
            ),
            AbsorptionUnit::PerMm,
        )
    };
    let mut ctx = RenderContext {
        material_name: "Sapphire".to_string(),
        material_override: Some(GemMaterial::sapphire()),
        ..Default::default()
    };
    let plain = ctx.scene_generation();
    assert_eq!(ctx.scene_generation(), plain, "nothing changed since");

    ctx.material_override = Some(recolored(0.35));
    let picked = ctx.scene_generation();
    assert!(picked > plain, "picking a variant restarts the scene");
    ctx.material_override = Some(recolored(0.35));
    assert_eq!(
        ctx.scene_generation(),
        picked,
        "the same variant again is no change"
    );

    ctx.material_override = Some(recolored(0.36));
    assert!(
        ctx.scene_generation() > picked,
        "another amplitude of the same band is another scene"
    );
}

#[test]
fn a_new_second_axis_restarts_the_scene() {
    let mut ctx = RenderContext::default();
    let first = ctx.scene_generation();
    ctx.alpha_axis_override = Some(Vec3::X);
    let second = ctx.scene_generation();
    assert!(
        second > first,
        "a Second Axis change must bump the generation"
    );
    assert_eq!(ctx.scene_generation(), second);
    ctx.alpha_axis_override = None;
    assert!(ctx.scene_generation() > second);
}

/// The stone pose is part of the camera pose: each of its three angles on its own restarts the
/// scene and the pose, and writing the same pose again does not.
#[test]
fn a_stone_pose_restarts_the_scene_and_the_pose() {
    let mut ctx = RenderContext::default();
    let scene = ctx.scene_generation();
    let pose = ctx.pose_generation();
    ctx.stone_pose = StonePose {
        tilt_deg: 40.0,
        turn_deg: 0.0,
        spin_deg: 0.0,
    };
    let tilted = ctx.scene_generation();
    assert!(tilted > scene, "a tilt is a scene change");
    assert!(ctx.pose_generation() > pose, "and a pose change");
    ctx.stone_pose = StonePose {
        tilt_deg: 40.0,
        turn_deg: 0.0,
        spin_deg: 0.0,
    };
    assert_eq!(ctx.scene_generation(), tilted, "the same pose is no change");
    ctx.stone_pose.spin_deg = 90.0;
    assert!(ctx.scene_generation() > tilted, "the spin counts too");
}

/// Both tabs show the stone posed, so no tab is a scene field: the scene follows the clamped
/// pose alone, and a raw pose that clamps to the pose already traced is no change.
#[test]
fn the_scene_follows_the_clamped_stone_pose_on_every_tab() {
    let mut ctx = RenderContext::default();
    let first = ctx.scene_generation();
    ctx.stone_pose.tilt_deg = 60.0;
    let tilted = ctx.scene_generation();
    assert!(tilted > first, "a pose edit is a scene change");
    assert_eq!(
        ctx.effective_stone_pose().tilt_deg.to_bits(),
        60.0f32.to_bits()
    );
    ctx.stone_pose.tilt_deg = 500.0;
    let clamped = ctx.scene_generation();
    assert!(clamped > tilted, "the clamped tilt is a new pose");
    assert_eq!(
        ctx.effective_stone_pose().tilt_deg.to_bits(),
        180.0f32.to_bits()
    );
    ctx.stone_pose.tilt_deg = 900.0;
    assert_eq!(
        ctx.scene_generation(),
        clamped,
        "a raw tilt that clamps to the traced one changes nothing"
    );
}

/// Holding a pose drag stops the shadow builds; it is not a scene field.
#[test]
fn a_held_pose_drag_is_not_a_scene_change() {
    let mut ctx = RenderContext::default();
    let first = ctx.scene_generation();
    ctx.holds.pose.drag_held = true;
    assert_eq!(ctx.scene_generation(), first);
}

/// Panning alone moves the picture: a new scene and a new pose, each component on its own.
#[test]
fn a_pan_alone_restarts_the_scene_and_the_pose() {
    let mut ctx = RenderContext::default();
    let scene = ctx.scene_generation();
    let pose = ctx.pose_generation();
    ctx.camera_pan = [0.25, 0.0];
    let panned = ctx.scene_generation();
    assert!(panned > scene, "a pan is a scene change");
    assert!(ctx.pose_generation() > pose, "and a pose change");
    assert_eq!(ctx.scene_generation(), panned, "nothing changed since");
    ctx.camera_pan = [0.25, -0.5];
    assert!(
        ctx.scene_generation() > panned,
        "the vertical component counts too"
    );
}

/// The map's yaw and its camera switch are scene members only while a map is loaded.
#[test]
fn the_hdr_orientation_counts_only_with_a_map() {
    let mut ctx = RenderContext::default();
    let first = ctx.scene_generation();
    ctx.hdr_yaw = 1.2;
    ctx.follows.hdr_follows_camera = true;
    assert_eq!(ctx.scene_generation(), first, "no map, no scene change");
    ctx.env_map = Some(Arc::new(EnvironmentMap::uniform(2, 2, [1.0, 1.0, 1.0])));
    let loaded = ctx.scene_generation();
    assert!(loaded > first);
    ctx.hdr_yaw = 1.3;
    assert!(
        ctx.scene_generation() > loaded,
        "turning the map is a change"
    );
}

#[test]
fn the_scene_key_does_not_own_the_map() {
    let map = Arc::new(EnvironmentMap::uniform(2, 2, [1.0; 3]));
    let mut ctx = RenderContext {
        env_map: Some(Arc::clone(&map)),
        ..RenderContext::default()
    };
    let first = ctx.scene_generation();
    assert_eq!(Arc::strong_count(&map), 2, "the test and the context");
    assert_eq!(ctx.scene_generation(), first);
    ctx.env_map = Some(Arc::new(EnvironmentMap::uniform(2, 2, [1.0; 3])));
    let other = ctx.scene_generation();
    assert!(other > first, "an equal map in another Arc is a new scene");
    ctx.env_map = None;
    assert!(ctx.scene_generation() > other, "so is no map");
}

#[test]
fn an_unchanged_scene_keeps_its_generation() {
    let mut ctx = RenderContext::default();
    let first = ctx.scene_generation();
    assert_eq!(ctx.scene_generation(), first);
    // Non-scene fields (visibility, pause, compute targets) never bump it.
    ctx.suspend.tab_visible = false;
    ctx.suspend.paused = true;
    ctx.dirty = true;
    ctx.holds.camera_drag_held = true;
    assert_eq!(ctx.scene_generation(), first);
}

#[test]
fn surface_glare_restarts_like_a_lighting_change_and_one_is_the_default() {
    let mut ctx = RenderContext::default();
    assert_eq!(ctx.surface_glare.to_bits(), 1.0f32.to_bits());
    let first = ctx.scene_generation();
    // Writing the default value back is not a scene change.
    ctx.surface_glare = 1.0;
    assert_eq!(ctx.scene_generation(), first);
    ctx.surface_glare = 0.0;
    let second = ctx.scene_generation();
    assert!(second > first, "a glare change must bump the generation");
    ctx.lighting_preset = LightingPreset::Daylight;
    assert!(
        ctx.scene_generation() > second,
        "a lighting change bumps it the same way"
    );
}

/// The editor's edit counter is no part of the scene; the library row is.
#[test]
fn carrying_the_claim_to_a_newer_edit_leaves_the_picture_alone() {
    let mut ctx = RenderContext {
        planes_owner: PlanesOwner::Editor { generation: 1 },
        ..RenderContext::default()
    };
    let scene = ctx.scene_generation();
    let pose = ctx.pose_generation();
    ctx.dirty = false;
    assert!(ctx.restamp_editor_generation(2));
    assert_eq!(ctx.planes_owner, PlanesOwner::Editor { generation: 2 });
    assert_eq!(ctx.scene_generation(), scene);
    assert_eq!(ctx.pose_generation(), pose);
    assert!(!ctx.dirty);

    for (step, entry_id) in [(1, 3), (2, 4)] {
        ctx.planes_owner = PlanesOwner::Catalogue { entry_id };
        assert_eq!(ctx.scene_generation(), scene + step);
        assert_eq!(ctx.pose_generation(), pose + step);
    }
}

/// The scene follows the one material that is traced, not the custom list.
#[test]
fn saving_another_custom_material_keeps_the_picture() {
    let gem = |name: &str, ri: f32| GemMaterial::new_custom(name, ri, 0.013, 0.0, [0.0; 3]);
    let mut ctx = RenderContext {
        custom_materials: Arc::new(vec![gem("A", 1.6), gem("B", 1.7)]),
        material_name: "A".to_string(),
        ..RenderContext::default()
    };
    let mut expected = (ctx.scene_generation(), ctx.pose_generation());
    let mut step = |ctx: &mut RenderContext, moves: u64, name: &str| {
        expected = (expected.0 + moves, expected.1 + moves);
        let got = (ctx.scene_generation(), ctx.pose_generation());
        assert_eq!(got, expected, "{name}");
    };
    Arc::make_mut(&mut ctx.custom_materials)[1] = gem("B", 1.8);
    step(&mut ctx, 0, "another material saved");
    Arc::make_mut(&mut ctx.custom_materials).push(gem("C", 1.5));
    step(&mut ctx, 0, "a material added");
    ctx.material_name = "a".to_string();
    step(&mut ctx, 0, "the name in another case");
    Arc::make_mut(&mut ctx.custom_materials)[0] = gem("A", 1.65);
    step(&mut ctx, 1, "the traced material saved");
    ctx.material_override = Some(gem("A", 1.65));
    step(&mut ctx, 0, "an equal override");
    Arc::make_mut(&mut ctx.custom_materials)[0] = gem("A", 1.9);
    step(&mut ctx, 0, "the override is traced");
    ctx.material_override = None;
    ctx.material_name = "No Such Stone".to_string();
    step(&mut ctx, 1, "nothing resolves");
    ctx.material_name = "Nor This One".to_string();
    step(&mut ctx, 0, "still nothing resolves");
}

#[test]
fn a_changed_frosted_set_bumps_the_generation_and_an_unchanged_one_does_not() {
    let mut ctx = RenderContext::default();
    let first = ctx.scene_generation();
    ctx.claim_active_frosted(Vec::new());
    assert_eq!(
        ctx.scene_generation(),
        first,
        "no frosting claimed over no frosting is no change"
    );
    ctx.claim_active_frosted(vec![3, 4]);
    let second = ctx.scene_generation();
    assert!(second > first, "frosting a plane is a scene change");
    ctx.claim_active_frosted(vec![3, 4]);
    assert_eq!(
        ctx.scene_generation(),
        second,
        "the same frosted planes again is no change"
    );
    ctx.claim_active_frosted(vec![3]);
    assert!(ctx.scene_generation() > second, "so is a changed set");
}

#[test]
fn a_changed_render_physics_record_bumps_the_generation() {
    let mut ctx = RenderContext::default();
    let first = ctx.scene_generation();
    ctx.scene_effects = SceneEffects::default();
    assert_eq!(
        ctx.scene_generation(),
        first,
        "the default record again is no change"
    );
    ctx.scene_effects.facet_surfaces = vec![5];
    let second = ctx.scene_generation();
    assert!(second > first, "a surface finish is a scene change");
    ctx.scene_effects.facet_surfaces = vec![6];
    assert!(ctx.scene_generation() > second, "so is another one");
}
