//! The switches of the context and the scene identity: which of them are scene members.

use super::{
    super::{
        Holds, PictureSwitches, PlanesOwner, PoseHolds, RemoteFlags, Suspension, ViewColor,
        ViewFollows, ViewOptions,
    },
    *,
};
use pleochroma::renderer::env_map::EnvironmentMap;

/// A context with a map, a view color and an editor-owned stone, so every scene switch is
/// readable in the identity: the map makes the HDR orientation count, the editor owner with
/// the default linked material makes the view color dormant.
fn switch_base() -> RenderContext {
    RenderContext {
        planes_owner: PlanesOwner::Editor { generation: 1 },
        view_body_color: Some(ViewColor::triple_only([0.2, 0.4, 2.8])),
        env_map: Some(Arc::new(EnvironmentMap::uniform(2, 2, [1.0, 1.0, 1.0]))),
        ..Default::default()
    }
}

/// A named edit of one switch of the context.
type SwitchEdit = (&'static str, fn(&mut RenderContext));

/// Pins the identity of every switch of the context, written from the field docs: the girdle
/// frosting, the Stone Shadow, the
/// HDR map following the camera (with a map) and the linked material (through the view color
/// it keeps dormant) are scene members; every other switch is not.
#[test]
fn each_scene_member_switch_restarts_the_scene() {
    let scene_members: [SwitchEdit; 4] = [
        ("girdle_frosted", |c| c.switches.girdle_frosted = true),
        ("stone_shadow", |c| c.switches.stone_shadow = true),
        ("hdr_follows_camera", |c| {
            c.follows.hdr_follows_camera = true;
        }),
        ("material_linked", |c| c.follows.material_linked = false),
    ];
    for (name, change) in scene_members {
        let mut ctx = switch_base();
        let before = ctx.scene_generation();
        assert_eq!(ctx.scene_generation(), before, "{name}: stable base");
        change(&mut ctx);
        assert!(ctx.scene_generation() > before, "{name} is a scene member");
    }
}

/// Every switch that is not a scene member, each away from its default on its own.
#[test]
fn no_other_switch_is_in_the_identity() {
    let others: [SwitchEdit; 17] = [
        ("denoise_enabled", |c| c.switches.denoise_enabled = false),
        ("paused", |c| c.suspend.paused = true),
        ("tab_visible", |c| c.suspend.tab_visible = false),
        ("remote.active", |c| c.remote.active = true),
        ("remote.display_only", |c| c.remote.display_only = true),
        ("remote.answered", |c| c.remote.answered = true),
        ("pose.drag_held", |c| c.holds.pose.drag_held = true),
        ("pose.slider_held", |c| c.holds.pose.slider_held = true),
        ("camera_moving", |c| c.holds.camera_moving = true),
        ("camera_drag_held", |c| c.holds.camera_drag_held = true),
        ("adaptive_viewport", |c| c.options.adaptive_viewport = true),
        ("path_cache_viewport", |c| {
            c.options.path_cache_viewport = true;
        }),
        ("instant_lighting", |c| c.options.instant_lighting = true),
        ("running", |c| c.running = false),
        ("dirty", |c| c.dirty = false),
        ("redisplay_requested", |c| c.redisplay_requested = true),
        ("whole option groups", |c| {
            c.options = ViewOptions {
                adaptive_viewport: true,
                path_cache_viewport: true,
                instant_lighting: true,
            };
            c.holds = Holds {
                pose: PoseHolds {
                    slider_held: true,
                    drag_held: true,
                },
                camera_moving: true,
                camera_drag_held: true,
            };
        }),
    ];
    for (name, change) in others {
        let mut ctx = switch_base();
        let before = ctx.scene_generation();
        change(&mut ctx);
        assert_eq!(ctx.scene_generation(), before, "{name} is not a member");
    }
}

/// All non-members away from their defaults at once, the members already set: the identity
/// taken before is unchanged, so no regrouping can have moved a switch into the identity.
#[test]
fn every_switch_set_at_once_changes_nothing_but_the_members() {
    let mut ctx = switch_base();
    ctx.switches.girdle_frosted = true;
    ctx.switches.stone_shadow = true;
    ctx.follows.hdr_follows_camera = true;
    ctx.follows.material_linked = false;
    let members_only = ctx.scene_generation();
    ctx.switches.denoise_enabled = false;
    ctx.suspend = Suspension {
        paused: true,
        tab_visible: false,
    };
    ctx.remote = RemoteFlags {
        active: true,
        display_only: true,
        answered: true,
    };
    ctx.holds = Holds {
        pose: PoseHolds {
            slider_held: true,
            drag_held: true,
        },
        camera_moving: true,
        camera_drag_held: true,
    };
    ctx.options = ViewOptions {
        adaptive_viewport: true,
        path_cache_viewport: true,
        instant_lighting: true,
    };
    ctx.running = false;
    ctx.dirty = false;
    ctx.redisplay_requested = true;
    assert_eq!(
        ctx.scene_generation(),
        members_only,
        "no switch outside the four members changes the identity"
    );
    assert_eq!(
        ctx.switches,
        PictureSwitches {
            stone_shadow: true,
            girdle_frosted: true,
            denoise_enabled: false,
        }
    );
    assert_eq!(
        ctx.follows,
        ViewFollows {
            material_linked: false,
            hdr_follows_camera: true,
        }
    );
}
