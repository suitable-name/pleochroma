//! What a traced frame shows is the arrangement of its own scene generation, taken from
//! its submission, never the live `active_planes` of the moment it is delivered.

use super::*;
use glam::Vec3;

fn arrangement(offset: f32) -> Arc<Vec<GpuFacetPlane>> {
    Arc::new(vec![
        GpuFacetPlane::try_new(Vec3::X, -offset).expect("a valid plane"),
    ])
}

/// A frame traced before an edit and delivered after it is the old arrangement, so it does not
/// match the solid frame of the edited stone, although the live `active_planes` already are the
/// edited ones. Fails when the traced record is read from the live planes at delivery.
#[test]
fn a_delayed_traced_frame_keeps_the_arrangement_it_was_submitted_with() {
    let mut ctx = RenderContext::default();
    let before = arrangement(1.0);
    ctx.active_planes = Arc::clone(&before);
    let old_scene = ctx.scene_generation();

    let after = arrangement(0.8);
    ctx.active_planes = Arc::clone(&after);
    let new_scene = ctx.scene_generation();
    assert_ne!(old_scene, new_scene, "the premise: the edit is a new scene");
    ctx.note_solid_planes(Some(Arc::clone(&after)));

    ctx.note_traced_scene(old_scene);
    assert!(
        !ctx.traced_matches_solid(),
        "the old frame is not the edited stone's"
    );
    ctx.note_traced_scene(new_scene);
    assert!(ctx.traced_matches_solid(), "the new frame is");
}

/// A scene generation the context no longer remembers is an arrangement of its own: it agrees
/// with no solid frame, and nothing is relabelled with the live geometry.
#[test]
fn an_unknown_traced_scene_matches_no_solid_frame() {
    let mut ctx = RenderContext::default();
    ctx.note_solid_planes(Some(Arc::clone(&ctx.active_planes)));
    ctx.scene_generation();
    ctx.note_traced_scene(u64::MAX);
    assert!(!ctx.traced_matches_solid());
    assert!(ctx.planes_of_scene(u64::MAX).is_none());
}

/// A change the render loop has not asked about yet already leaves the picture on screen
/// behind. Fails when the picture is compared with the generation given out last.
#[cfg(feature = "ui-harness")]
#[test]
fn a_change_not_yet_asked_about_leaves_the_traced_picture_behind() {
    let mut ctx = RenderContext::default();
    let scene = ctx.scene_generation();
    assert!(ctx.admit_traced_scene(scene));
    assert!(ctx.traced_picture_is_current(), "the premise");
    ctx.exposure += 0.2;
    assert!(!ctx.traced_picture_is_current());
    let (current, traced) = ctx.picture_scenes();
    assert_ne!(current, traced);
}

/// With no frame on one side the answer stays the default, `true`.
#[test]
fn without_a_traced_or_a_solid_frame_the_two_agree() {
    let mut ctx = RenderContext::default();
    assert!(ctx.traced_matches_solid());
    ctx.note_solid_planes(Some(arrangement(1.0)));
    assert!(ctx.traced_matches_solid());
    ctx.note_solid_planes(None);
    ctx.note_traced_scene(0);
    assert!(ctx.traced_matches_solid());
}
