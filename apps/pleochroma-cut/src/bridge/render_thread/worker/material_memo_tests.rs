//! The resolved frame material is memoised per material generation.

use super::{
    super::{RenderContext, context::snapshot_frame_inputs, posed_stone, tray_shadow_worker},
    state::SceneCaches,
};
use crate::bridge::frame_cache::{girdle_finish::GirdleFinishCache, stone_width::StoneWidthCache};
use pleochroma::optics::materials::GemMaterial;
use std::sync::{Arc, Mutex};

pub(super) fn caches() -> SceneCaches {
    SceneCaches {
        stone_width_cache: StoneWidthCache::new(),
        girdle_cache: GirdleFinishCache::new(),
        pose_hold: posed_stone::PoseDragHold::default(),
        traced_pose: posed_stone::PosedFrameCache::default(),
        shadow_worker: tray_shadow_worker::TrayShadowWorker::spawn(Arc::default()),
        last_shadow_key: None,
        shadow_plan: None,
        mirror_plan: None,
        material_memo: None,
        material_resolves: 0,
    }
}

/// The steps of one pass and the idle frames after it ask for the frame material again and
/// again. An unchanged material generation resolves it once; a changed stone or material, the
/// frozen absorption scale of a job included, resolves it anew.
#[test]
fn an_unchanged_scene_resolves_the_frame_material_once() {
    let ctx = Arc::new(Mutex::new(RenderContext {
        material_name: "Emerald".to_string(),
        ..RenderContext::default()
    }));
    let mut scene = caches();
    let inp = snapshot_frame_inputs(&ctx);
    let emerald = scene.material(&inp);
    assert_eq!(scene.material(&inp), emerald);
    assert_eq!(scene.material(&snapshot_frame_inputs(&ctx)), emerald);
    assert_eq!(scene.material_resolves, 1, "idle frames resolve nothing");

    RenderContext::lock(&ctx).material_name = "Spinel".to_string();
    let spinel = scene.material(&snapshot_frame_inputs(&ctx));
    assert_ne!(spinel, emerald, "a changed scene is resolved anew");
    assert_eq!(scene.material_resolves, 2);

    {
        let mut held = RenderContext::lock(&ctx);
        held.material_override = Some(GemMaterial::sapphire().with_absorption_path_scale(2.0));
        held.stone_width_mm = 7.0;
    }
    scene.material(&snapshot_frame_inputs(&ctx));
    assert_eq!(scene.material_resolves, 3);

    RenderContext::lock(&ctx).job_material_width = Some(7.0);
    scene.material(&snapshot_frame_inputs(&ctx));
    let frozen = scene.material(&snapshot_frame_inputs(&ctx));
    assert_eq!(
        scene.material_resolves, 4,
        "the frozen scale is another scene, resolved once"
    );
    let frozen = frozen.expect("the scene has a material");
    assert_eq!(
        frozen.absorption_path_scale.to_bits(),
        2.0_f32.to_bits()
    );
}

/// The finished frame material is kept per stone and material: the camera resolves nothing.
#[test]
fn an_orbit_resolves_the_frame_material_once() {
    let ctx = Arc::new(Mutex::new(RenderContext {
        material_name: "Emerald".to_string(),
        ..RenderContext::default()
    }));
    let mut scene = caches();
    let resolve = |scene: &mut SceneCaches| {
        let inp = snapshot_frame_inputs(&ctx);
        scene.material(&inp).expect("the scene has a material")
    };

    let mut orbit = Vec::new();
    for _ in 0..5 {
        RenderContext::lock(&ctx).yaw += 0.1;
        orbit.push(resolve(&mut scene));
    }
    assert_eq!(scene.material_resolves, 1);
    assert!(orbit.iter().all(|next| Arc::ptr_eq(next, &orbit[0])));

    RenderContext::lock(&ctx).edge_rounding_radius = 0.02;
    resolve(&mut scene);
    assert_eq!(scene.material_resolves, 2);

    {
        let mut held = RenderContext::lock(&ctx);
        held.active_planes = Arc::new(held.active_planes.as_ref().clone());
    }
    resolve(&mut scene);
    assert_eq!(scene.material_resolves, 3);
}

/// The worker has no stand-in for a missing material: no shadow is planned and nothing is
/// resolved.
#[test]
fn a_frame_without_a_material_plans_no_shadow_and_resolves_nothing() {
    let ctx = Arc::new(Mutex::new(RenderContext::default()));
    RenderContext::lock(&ctx).switches.stone_shadow = true;
    let mut scene = caches();
    let mut inp = snapshot_frame_inputs(&ctx);
    inp.material = None;
    assert_eq!(scene.material(&inp), None);
    scene.shadow(&inp);
    assert_eq!(scene.material_resolves, 0);
    assert!(matches!(
        scene.shadow_plan,
        Some((generation, None)) if generation == inp.scene_generation
    ));

    // The control: the same scene with its material plans a shadow.
    let mut scene = caches();
    scene.shadow(&snapshot_frame_inputs(&ctx));
    assert!(matches!(scene.shadow_plan, Some((_, Some(_)))));
}
