//! Tests of the light stamp and of the report of a changed light.

use super::super::RenderContext;
use crate::settings::model::Backdrop;
use pleochroma::{
    optics::raytracer::{LightingPreset, surface::FacetingMachine},
    renderer::env_map::EnvironmentMap,
};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};

/// A named edit of the context.
type Edit = (&'static str, fn(&mut RenderContext));

/// A default context that shares `base`'s physics color lists, which are compared by address.
fn like(base: &RenderContext) -> RenderContext {
    RenderContext {
        custom_material_physics: Arc::clone(&base.custom_material_physics),
        custom_material_fluorescence: Arc::clone(&base.custom_material_fluorescence),
        ..RenderContext::default()
    }
}

/// A machine other than the default.
fn other_machine() -> FacetingMachine {
    FacetingMachine {
        arm_offset_deg: 7.0,
        ..FacetingMachine::DEFAULT
    }
}

fn white_map() -> Arc<EnvironmentMap> {
    Arc::new(EnvironmentMap::uniform(2, 2, [1.0, 1.0, 1.0]))
}

#[test]
fn the_stamp_changes_with_the_light_and_with_nothing_else() {
    let base = RenderContext::default();
    let different: [Edit; 12] = [
        ("light_yaw", |c| c.light_yaw += 0.3),
        ("light_pitch", |c| c.light_pitch += 0.2),
        ("exposure", |c| c.exposure = 1.7),
        ("backdrop", |c| c.backdrop = Backdrop::Black),
        ("surface_glare", |c| c.surface_glare = 0.4),
        ("head_shadow_deg", |c| c.head_shadow_deg = 32.0),
        ("tray_reflection", |c| c.tray_reflection = 0.04),
        ("stone_shadow", |c| c.switches.stone_shadow = true),
        ("lighting_preset", |c| {
            c.lighting_preset = LightingPreset::Daylight;
        }),
        ("env_map", |c| c.env_map = Some(white_map())),
        ("faceting_machine", |c| c.faceting_machine = other_machine()),
        ("custom_material_physics", |c| {
            c.custom_material_physics = Arc::new(Vec::new());
        }),
    ];
    let equal: [Edit; 6] = [
        ("nothing", |_| {}),
        ("yaw", |c| c.yaw += 0.4),
        ("distance", |c| c.distance *= 2.0),
        ("material_name", |c| c.material_name = "Quartz".to_owned()),
        ("hdr_yaw without a map", |c| c.hdr_yaw = 0.7),
        ("follows without a map", |c| {
            c.follows.hdr_follows_camera = true;
        }),
    ];
    for (edits, same) in [(&different[..], false), (&equal[..], true)] {
        for &(name, edit) in edits {
            let mut changed = like(&base);
            edit(&mut changed);
            assert_eq!(changed.light_stamp() == base.light_stamp(), same, "{name}");
        }
    }

    let map = white_map();
    let mapped = || {
        let mut ctx = like(&base);
        ctx.env_map = Some(Arc::clone(&map));
        ctx
    };
    let with_map: [(Edit, bool); 4] = [
        (("hdr_yaw", |c| c.hdr_yaw = 0.7), false),
        (
            ("follows", |c| c.follows.hdr_follows_camera = true),
            false,
        ),
        (("yaw", |c| c.yaw += 0.4), true),
        (("another map", |c| c.env_map = Some(white_map())), false),
    ];
    for ((name, edit), same) in with_map {
        let before = mapped();
        let mut changed = mapped();
        edit(&mut changed);
        assert_eq!(changed.light_stamp() == before.light_stamp(), same, "{name}");
    }
}

#[test]
fn an_edit_of_the_light_is_reported_once_and_nothing_else_is() {
    let ctx = Mutex::new(RenderContext::default());
    let told = Arc::new(AtomicUsize::new(0));
    RenderContext::lock(&ctx).exposure = 1.3;

    let heard = Arc::clone(&told);
    RenderContext::lock(&ctx).light_watch.set(move || {
        heard.fetch_add(1, Ordering::Relaxed);
    });
    let reports = || told.swap(0, Ordering::Relaxed);
    assert_eq!(reports(), 0, "setting the listener changes no light");

    {
        let mut edit = RenderContext::lock(&ctx);
        edit.exposure = 1.7;
        edit.surface_glare = 0.4;
    }
    assert_eq!(reports(), 1, "two numbers in one edit");
    RenderContext::lock(&ctx).set_faceting_machine(other_machine());
    assert_eq!(reports(), 1, "another machine");
    RenderContext::lock(&ctx).yaw += 0.4;
    assert_eq!(reports(), 0, "the camera");
    let _width = RenderContext::lock(&ctx).width;
    assert_eq!(reports(), 0, "a read");
    {
        let mut edit = RenderContext::lock(&ctx);
        let held = edit.exposure;
        edit.exposure = 2.5;
        edit.exposure = held;
    }
    assert_eq!(reports(), 0, "changed and put back");
    RenderContext::lock(&ctx).set_env_map(white_map(), "white");
    assert_eq!(reports(), 1, "a map");
    ctx.lock()
        .expect("not poisoned")
        .follows
        .hdr_follows_camera = true;
    RenderContext::lock(&ctx).yaw += 0.4;
    assert_eq!(reports(), 0, "a map that follows the camera");
}
