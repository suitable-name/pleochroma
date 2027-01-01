//! More compare tests: traced renders of concave and frosted sides, concave figures, the status
//! line with the Ray-Traced notes, and the stop check. They share the fixtures of the parent
//! test module.

use super::*;
use crate::bridge::preview_render::{PoseScene, PreviewOptics};

/// `stone` in `material` with no effects and no physics color data.
fn bare_scene<'a>(
    stone: &'a StoneGeometryBuf,
    material: &'a pleochroma::optics::materials::GemMaterial,
    girdle_frosted: bool,
) -> PoseScene<'a> {
    PoseScene {
        planes: &stone.planes,
        tools: &stone.tools,
        frosted: &stone.frosted,
        girdle_frosted,
        material,
        effects: None,
        physics_color: None,
    }
}

#[test]
fn the_traced_render_carries_the_tools() {
    let session = build_session(
        input(concave_design(), "concave"),
        input(concave_design_cleared(), "flat"),
        CompareOrigin::Snapshot,
        START_POSE,
    );
    let (before, after) = both(&session);
    let material = before.material.as_ref().expect("Diamond resolves");
    let pose = below(&session);
    let size = (32, 32);
    let traced = |stone| {
        let scene = bare_scene(stone, material, false);
        render_traced_rgba(&scene, pose, size, 4, PreviewOptics::current(), &|| false)
            .expect("the test pose is a valid camera")
            .0
    };
    let with_tools = traced(&before.stone);
    let without = traced(&after.stone);
    assert_eq!(with_tools.len(), 32 * 32 * 4);
    assert_ne!(with_tools, without, "the tracer subtracts the tools");
    // Same stone, same samples: deterministic.
    assert_eq!(with_tools, traced(&before.stone));
}

/// A design's frosted girdle reaches both traced renders and is carried by the side the
/// workers clone. The flag comes from the design, and tracing the same stone with and without
/// it gives different pictures.
#[test]
fn a_frosted_girdle_reaches_the_traced_compare_renders() {
    let mut frosted = round_brilliant();
    frosted.render_effects.girdle_frosted = true;
    let session = build_session(
        input(frosted, "frosted"),
        input(round_brilliant(), "polished"),
        CompareOrigin::Snapshot,
        START_POSE,
    );
    let (before, after) = both(&session);
    assert!(super::super::render::SideGeometry::from_side(before).girdle_frosted);
    assert!(!super::super::render::SideGeometry::from_side(after).girdle_frosted);
    let material = before.material.as_ref().expect("Diamond resolves");
    let pose = below(&session);
    let size = (32, 32);
    let stone = &before.stone;
    let traced = |girdle| {
        let scene = bare_scene(stone, material, girdle);
        render_traced_rgba(&scene, pose, size, 4, PreviewOptics::current(), &|| false)
            .expect("the test pose is a valid camera")
            .0
    };
    assert_ne!(
        traced(true),
        traced(false),
        "the frosted girdle scatters the light"
    );
    let ray = |girdle| {
        crate::bridge::preview_render::render_rgba_at_pose_ray(
            &bare_scene(stone, material, girdle),
            (pose.yaw, pose.pitch, pose.distance, pose.roll),
            size,
            (pleochroma::renderer::engine::RayOptions::default(), 16),
            PreviewOptics::current(),
            (1, &|| false),
        )
        .expect("Ray-Traced supports Diamond")
    };
    assert_ne!(
        ray(true),
        ray(false),
        "the Ray-Traced render frosts the girdle too"
    );
}

#[test]
fn the_figures_of_a_concave_stone_differ_from_its_flat_twin() {
    let session = build_session(
        input(concave_design(), "concave"),
        input(concave_design_cleared(), "flat"),
        CompareOrigin::Snapshot,
        START_POSE,
    );
    let strip = SessionMetrics::measure(&session).strip(90);
    assert_eq!(
        strip.rows.len(),
        6,
        "both sides are measured: the five table-up figures and Contrast"
    );
    assert_eq!(strip.rows[5].label, "Contrast");
    assert!(
        strip.rows.iter().any(|row| row.before != row.after),
        "the tools change at least one figure: {:?}",
        strip.rows
    );
}

#[test]
fn a_side_whose_concave_tiers_could_not_be_placed_says_so() {
    let mut session = build_session(
        input(concave_design(), "a"),
        input(round_brilliant(), "b"),
        CompareOrigin::Snapshot,
        START_POSE,
    );
    assert_eq!(
        status_text(Some(&session), Renderer::Solid, TracedProgress::Done, 48),
        "Solid View",
        "a placed concave side needs no extra text"
    );
    session.before.as_mut().expect("built").tools_dropped = true;
    let status = status_text(Some(&session), Renderer::Solid, TracedProgress::Done, 48);
    assert!(
        status
            .contains("Before: its concave tiers could not be placed, so the flat stone is shown"),
        "{status}"
    );
    assert!(!status.contains("After:"), "{status}");
}

#[test]
fn ray_status_reports_taps_and_retains_unresolved_material_reasons() {
    let mut session = build_session(
        input(round_brilliant(), "before"),
        input(round_brilliant(), "after"),
        CompareOrigin::Snapshot,
        START_POSE,
    );
    let status = status_text(Some(&session), Renderer::Ray, TracedProgress::Done, 48);
    assert_eq!(status, "Ray-Traced (8 taps)");
    session.before.as_mut().expect("built").material = Err("recipe unavailable".to_string());
    assert!(
        status_text(Some(&session), Renderer::Ray, TracedProgress::Done, 48)
            .contains("Before: recipe unavailable"),
        "the status names the refusal's own sentence, not a generic line"
    );
}

#[test]
fn ray_compare_uses_the_shared_deterministic_renderer() {
    let session = build_session(
        input(round_brilliant(), "before"),
        input(round_brilliant(), "after"),
        CompareOrigin::Snapshot,
        START_POSE,
    );
    let (side, _) = both(&session);
    let material = side.material.as_ref().expect("Diamond resolves");
    let pose = session.pose;
    let render = || {
        crate::bridge::preview_render::render_rgba_at_pose_ray(
            &bare_scene(&side.stone, material, side.girdle_frosted),
            (pose.yaw, pose.pitch, pose.distance, pose.roll),
            (16, 16),
            (pleochroma::renderer::engine::RayOptions::default(), 16),
            PreviewOptics::current(),
            (1, &|| false),
        )
        .expect("Ray-Traced supports Diamond")
    };
    let pixels = render();
    assert_eq!(pixels.len(), 16 * 16 * 4);
    assert_eq!(pixels, render());
}

/// A superseded comparison trace ends as cancelled in both engines, with no picture. Fails when
/// an engine does not ask the stop check and returns a picture.
#[test]
fn a_superseded_compare_trace_returns_no_picture() {
    use crate::bridge::preview_render::{PoseRenderError, render_rgba_at_pose_ray};
    let session = build_session(
        input(round_brilliant(), "before"),
        input(round_brilliant(), "after"),
        CompareOrigin::Snapshot,
        START_POSE,
    );
    let (side, _) = both(&session);
    let material = side.material.as_ref().expect("Diamond resolves");
    let pose = session.pose;
    let scene = bare_scene(&side.stone, material, side.girdle_frosted);
    assert!(matches!(
        render_traced_rgba(&scene, pose, (16, 16), 4, PreviewOptics::current(), &|| true),
        Err(PoseRenderError::Cancelled)
    ));
    let ray = render_rgba_at_pose_ray(
        &scene,
        (pose.yaw, pose.pitch, pose.distance, pose.roll),
        (16, 16),
        (pleochroma::renderer::engine::RayOptions::default(), 16),
        PreviewOptics::current(),
        (1, &|| true),
    );
    assert_eq!(
        ray.map_err(|error| error.to_string()),
        Err("the render was cancelled".to_owned())
    );
    let optics = PreviewOptics::current();
    assert!(render_traced_rgba(&scene, pose, (16, 16), 4, optics, &|| false).is_ok());
}
