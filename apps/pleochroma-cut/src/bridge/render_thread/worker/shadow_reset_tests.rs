//! The key of the stone shadow map is the one signal that restarts the picture, and the frame
//! says whether its map is the one of this light.

use super::{
    super::{RenderContext, context::snapshot_frame_inputs, tray_shadow_worker::TrayShadowWorker},
    material_memo_tests::caches,
};
use crate::settings::model::{Backdrop, LiveComputeTarget};
use pleochroma::{
    geometry::{cuts::StandardGemCuts, plane::GpuFacetPlane, tool::StoneGeometry},
    optics::{
        materials::GemMaterial,
        raytracer::{
            LightingPreset,
            environment::tray_shadow::{
                TrayShadowInput, TrayShadowMap, TrayShadowQuality, build_tray_shadow,
            },
        },
    },
    render_setup::StonePose,
};
use std::sync::{Arc, Mutex, atomic::AtomicBool};

/// A shadow map of `planes` under the light tent.
fn tent_map(planes: &[GpuFacetPlane]) -> TrayShadowMap {
    build_tray_shadow(
        &TrayShadowInput {
            geom: StoneGeometry { planes, tools: &[] },
            material: &GemMaterial::diamond(),
            preset: LightingPreset::LightTent,
            yaw: 0.3,
            pitch: 0.8,
            max_bounces: 1,
        },
        TrayShadowQuality::Preview,
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .expect("a closed round brilliant under the light tent carries a shadow")
}

/// `planes` on a grey tray under the light tent, with the Stone Shadow on.
fn lit_context(planes: Vec<GpuFacetPlane>) -> Arc<Mutex<RenderContext>> {
    let mut context = RenderContext {
        active_planes: Arc::new(planes),
        lighting_preset: LightingPreset::LightTent,
        backdrop: Backdrop::Grey,
        ..RenderContext::default()
    };
    context.switches.stone_shadow = true;
    Arc::new(Mutex::new(context))
}

/// A map that comes restarts the picture once, and one that goes restarts it once.
#[test]
fn a_map_that_arrives_restarts_the_picture_once() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let map = tent_map(&planes);
    let ctx = lit_context(planes);
    let (worker, delivery) = TrayShadowWorker::without_builder(Arc::default());
    let mut scene = caches();
    scene.shadow_worker = worker;
    // (a map lights the paper, the picture restarts, a shadow is allowed)
    let mut frame = || {
        let shadow = scene.shadow(&snapshot_frame_inputs(&ctx));
        (shadow.map.is_some(), shadow.reset, shadow.eligible)
    };

    assert_eq!(frame(), (false, false, true), "the build is asked for");
    assert!(delivery.deliver_pending(Arc::new(map)));
    assert_eq!(frame(), (true, true, true), "the map arrives");
    assert_eq!(frame(), (true, false, true), "the same map again");
    RenderContext::lock(&ctx).switches.stone_shadow = false;
    assert_eq!(frame(), (false, true, false), "the map goes");
    assert_eq!(frame(), (false, false, false), "still no map");
}

/// The frame hands out the map there is, also under Remote Only, and says whether it is the one
/// of this light.
#[test]
fn the_frame_says_whether_its_shadow_is_the_exact_one() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let map = tent_map(&planes);
    let ctx = lit_context(planes);
    RenderContext::lock(&ctx).live_compute_target = LiveComputeTarget::RemoteOnly;
    let (worker, delivery) = TrayShadowWorker::without_builder(Arc::default());
    let mut scene = caches();
    scene.shadow_worker = worker;
    // (a map lights the paper, it is the exact one, a shadow is allowed, remote is involved)
    let mut frame = || {
        let shadow = scene.shadow(&snapshot_frame_inputs(&ctx));
        (
            shadow.map.is_some(),
            shadow.final_map.exact,
            shadow.eligible,
            shadow.final_map.needed,
        )
    };

    assert_eq!(frame(), (false, false, true, true), "the build is asked for");
    assert!(delivery.deliver_pending(Arc::new(map)));
    assert_eq!(frame(), (true, true, true, true), "the map of this light");
    RenderContext::lock(&ctx).light_yaw += 0.2;
    assert_eq!(frame(), (true, false, true, true), "the map of the last light");
    RenderContext::lock(&ctx).live_compute_target = LiveComputeTarget::LocalOnly;
    assert_eq!(frame(), (true, false, true, false), "no remote render");
    RenderContext::lock(&ctx).stone_pose = StonePose {
        tilt_deg: 10.0,
        turn_deg: 0.0,
        spin_deg: 0.0,
    };
    assert_eq!(frame(), (false, false, true, false), "another stone");
    RenderContext::lock(&ctx).switches.stone_shadow = false;
    assert_eq!(frame(), (false, false, false, false), "the shadow is off");
}
