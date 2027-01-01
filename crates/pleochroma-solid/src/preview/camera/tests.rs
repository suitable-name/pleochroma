//! The Fit pose against real stones: every projected vertex lands inside the image, with
//! a margin, for wide, square and tall images and from any orbit angle.

use super::{
    NARROWEST_FIT_ASPECT, RESET_POSE, StandardView, fit_distance_for_radius, fit_distance_for_view,
    orbit_distance_bounds, planar_bounding_radius, planar_bounding_radius_cached, standard_view,
};
use crate::{
    mesh_cache::MeshCache,
    preview::{
        StoneGeometryBuf,
        view::{SOLID_MIN_ASPECT, with_min_aspect},
    },
    raster::project_point,
};
use glam::{DVec3, Vec3};
use pleochroma::{
    geometry::{
        ToolPrimitive,
        cuts::StandardGemCuts,
        stone_metrics::{SolidStatus, build_solid_mesh},
    },
    optics::raytracer::{Camera, DEFAULT_FOV_DEG},
};

/// Image height in pixels; the width follows from the aspect.
const HEIGHT: u32 = 600;
/// Wide (the Live view's 16:9 render), square and tall (a narrow docked viewport).
const ASPECTS: [f32; 3] = [16.0 / 9.0, 1.0, 0.5];
/// Orbit angles, including views from below (-1.2 rad) and from almost straight above (1.5
/// rad, just short of the pole at pi / 2).
const YAWS: [f32; 4] = [0.0, 0.6, 1.3, 2.5];
const PITCHES: [f32; 4] = [-1.2, 0.0, 0.45, 1.5];

fn mesh_positions(stone: &StoneGeometryBuf) -> Vec<DVec3> {
    let planes: Vec<_> = stone
        .planes
        .iter()
        .map(|plane| plane.to_halfspace_f64())
        .collect();
    match build_solid_mesh(&planes) {
        SolidStatus::Closed(mesh) => mesh.positions,
        other => panic!("the fixture must close: {other:?}"),
    }
}

fn image_size(aspect: f32) -> (u32, u32) {
    let width = u32::try_from(crate::stroke::round_to_i32(HEIGHT as f32 * aspect))
        .expect("a test image width from a small positive aspect");
    (width, HEIGHT)
}

/// The projected bounding box `(min_x, max_x, min_y, max_y)` of `positions`, panicking
/// when a vertex is behind the camera.
fn projected_box(positions: &[DVec3], camera: &Camera, size: (u32, u32)) -> (f32, f32, f32, f32) {
    positions.iter().fold(
        (f32::MAX, f32::MIN, f32::MAX, f32::MIN),
        |(min_x, max_x, min_y, max_y), position| {
            let (x, y, _) = project_point(camera, position.as_vec3(), size.0, size.1)
                .expect("a vertex of the fitted stone is in front of the camera");
            (min_x.min(x), max_x.max(x), min_y.min(y), max_y.max(y))
        },
    )
}

fn stones() -> [(&'static str, StoneGeometryBuf); 2] {
    [
        (
            "round brilliant",
            StoneGeometryBuf::planes_only(StandardGemCuts::standard_round_brilliant()),
        ),
        (
            "emerald cut",
            StoneGeometryBuf::planes_only(StandardGemCuts::emerald_cut()),
        ),
    ]
}

/// The whole stone is inside the image, at least 5 % of the shorter side away from
/// every edge, for every stone, aspect and orbit angle.
#[test]
fn the_fitted_stone_is_inside_the_image_from_every_angle() {
    for (name, stone) in stones() {
        let positions = mesh_positions(&stone);
        let radius = planar_bounding_radius(&stone).expect("the fixture closes");
        for aspect in ASPECTS {
            let size = image_size(aspect);
            let inset = 0.05 * size.0.min(size.1) as f32;
            let distance = fit_distance_for_view(radius, aspect);
            for yaw in YAWS {
                for pitch in PITCHES {
                    let camera = Camera::new(yaw, pitch, distance, DEFAULT_FOV_DEG)
                        .expect("the fitted distance is a valid camera");
                    let (min_x, max_x, min_y, max_y) = projected_box(&positions, &camera, size);
                    let (width, height) = (size.0 as f32, size.1 as f32);
                    assert!(
                        min_x >= inset
                            && max_x <= width - inset
                            && min_y >= inset
                            && max_y <= height - inset,
                        "{name} at aspect {aspect}, yaw {yaw}, pitch {pitch}: x {min_x}..{max_x} \
                         y {min_y}..{max_y} leaves the {width}x{height} image (inset {inset})"
                    );
                }
            }
        }
    }
}

/// The margin is small: a round stone, whose outline is close to its bounding sphere's
/// from any angle, spans at least 70 % of the image's shorter side.
#[test]
fn the_fitted_round_stone_fills_most_of_the_shorter_side() {
    let stone = StoneGeometryBuf::planes_only(StandardGemCuts::standard_round_brilliant());
    let positions = mesh_positions(&stone);
    let radius = planar_bounding_radius(&stone).expect("the fixture closes");
    for aspect in ASPECTS {
        let size = image_size(aspect);
        let short = size.0.min(size.1) as f32;
        let distance = fit_distance_for_view(radius, aspect);
        for yaw in YAWS {
            for pitch in PITCHES {
                let camera = Camera::new(yaw, pitch, distance, DEFAULT_FOV_DEG)
                    .expect("the fitted distance is a valid camera");
                let (min_x, max_x, min_y, max_y) = projected_box(&positions, &camera, size);
                let fill = (max_x - min_x).max(max_y - min_y) / short;
                assert!(
                    fill >= 0.7,
                    "aspect {aspect}, yaw {yaw}, pitch {pitch}: the stone spans only {fill} of \
                     the shorter side"
                );
            }
        }
    }
}

/// The shared Fit ([`standard_view`] kind 5) is the Fit for a picture at least as wide
/// as tall. The web and mobile apps never draw a tall one: their Solid raster is widened
/// to at least [`SOLID_MIN_ASPECT`] by [`with_min_aspect`].
#[test]
fn the_web_and_mobile_fit_is_inside_their_min_aspect_raster() {
    for (name, stone) in stones() {
        let positions = mesh_positions(&stone);
        let radius = planar_bounding_radius(&stone).expect("the fixture closes");
        let distance = standard_view(StandardView::Fit, RESET_POSE, radius, super::FreeBand::FULL)
            .pose
            .distance;
        assert!(
            (distance - fit_distance_for_view(radius, SOLID_MIN_ASPECT)).abs() < 1e-6,
            "{name}: the shared Fit is the desktop's for a wide picture"
        );
        // A phone held upright, a square view and a wide one.
        for view in [(400, 800), (600, 600), (1200, 600)] {
            let size = with_min_aspect(view, SOLID_MIN_ASPECT, 1);
            let inset = 0.05 * size.0.min(size.1) as f32;
            for yaw in YAWS {
                for pitch in PITCHES {
                    let camera = Camera::new(yaw, pitch, distance, DEFAULT_FOV_DEG)
                        .expect("the fitted distance is a valid camera");
                    let (min_x, max_x, min_y, max_y) = projected_box(&positions, &camera, size);
                    let (width, height) = (size.0 as f32, size.1 as f32);
                    assert!(
                        min_x >= inset
                            && max_x <= width - inset
                            && min_y >= inset
                            && max_y <= height - inset,
                        "{name} in view {view:?} (raster {size:?}), yaw {yaw}, pitch {pitch}: \
                         x {min_x}..{max_x} y {min_y}..{max_y}"
                    );
                }
            }
        }
    }
}

/// [`fit_distance_for_radius`] fits only the vertical field of view, so in a tall image
/// the stone runs off the sides. This is why Fit uses [`fit_distance_for_view`].
#[test]
fn the_vertical_only_fit_crops_a_tall_image() {
    let stone = StoneGeometryBuf::planes_only(StandardGemCuts::standard_round_brilliant());
    let positions = mesh_positions(&stone);
    let radius = planar_bounding_radius(&stone).expect("the fixture closes");
    let size = image_size(0.5);
    let camera = Camera::new(0.0, 0.0, fit_distance_for_radius(radius), DEFAULT_FOV_DEG)
        .expect("the fitted distance is a valid camera");
    let (min_x, max_x, _, _) = projected_box(&positions, &camera, size);
    assert!(
        min_x < 0.0 && max_x > size.0 as f32,
        "x {min_x}..{max_x} should overflow the {} px wide image",
        size.0
    );
}

/// The far end of the zoom range is derived from the fit distance of the narrowest
/// picture, so the Fit of every picture down to that aspect is inside the range and is
/// never clamped back into cropping the stone; a picture narrower still needs a
/// distance past it, which the caller keeps rather than clamping.
#[test]
fn the_far_bound_holds_the_fit_of_the_narrowest_picture() {
    for radius in [0.4, 1.0, 1.5, 7.0] {
        let (near, far) = orbit_distance_bounds(radius);
        assert!(near < far);
        assert!(
            fit_distance_for_view(radius, NARROWEST_FIT_ASPECT) < far,
            "radius {radius}: the narrowest picture's Fit is inside the range"
        );
        assert!(fit_distance_for_view(radius, 0.25) > far);
    }
}

fn box_planes(half: Vec3) -> Vec<(Vec3, f32)> {
    vec![
        (Vec3::X, half.x),
        (Vec3::NEG_X, half.x),
        (Vec3::Y, half.y),
        (Vec3::NEG_Y, half.y),
        (Vec3::Z, half.z),
        (Vec3::NEG_Z, half.z),
    ]
}

/// The radius measured from the planes is the one the solid worker reports for the
/// mesh it draws from the same planes (`CachedMesh::bounding_radius`).
#[test]
fn the_planar_radius_matches_the_drawn_mesh() {
    for (name, stone) in stones() {
        let mut cache = MeshCache::default();
        let drawn = cache
            .get_or_build_geometry(&stone)
            .expect("the fixture closes")
            .bounding_radius();
        let planar = planar_bounding_radius(&stone).expect("the fixture closes");
        assert!((planar - drawn).abs() < 1e-9, "{name}: {planar} vs {drawn}");
    }
}

/// With a cache the radius of a tool-free stone comes from the mesh the renderer already
/// built: no second build, and the same value.
#[test]
fn the_cached_planar_radius_builds_nothing_the_renderer_built() {
    for (name, stone) in stones() {
        let mut cache = MeshCache::default();
        assert!(cache.get_or_build_geometry(&stone).is_some());
        assert_eq!(cache.build_count(), 1);
        let cached = planar_bounding_radius_cached(&stone, &mut cache).expect("the fixture closes");
        assert_eq!(cache.build_count(), 1, "{name}: the mesh was reused");
        let planar = planar_bounding_radius(&stone).expect("the fixture closes");
        assert!((cached - planar).abs() < 1e-9, "{name}");
    }
}

/// The radius measured from the arrangement's vertex set (no rings, no mesh) is the
/// farthest vertex of the mesh built from the same planes, for several designs.
#[test]
fn the_planar_radius_is_the_farthest_vertex_of_the_built_mesh() {
    let mut designs: Vec<(&str, StoneGeometryBuf)> = stones().into_iter().collect();
    designs.push((
        "unit box",
        StoneGeometryBuf::from_halfspaces(&box_planes(Vec3::ONE)),
    ));
    designs.push((
        "flat slab",
        StoneGeometryBuf::from_halfspaces(&box_planes(Vec3::new(1.4, 0.3, 0.9))),
    ));
    for (name, stone) in designs {
        let farthest = mesh_positions(&stone)
            .iter()
            .map(|position| position.length())
            .fold(0.0_f64, f64::max);
        let planar = planar_bounding_radius(&stone).expect("the design closes");
        assert!(
            (planar - farthest).abs() < 1e-12,
            "{name}: {planar} vs {farthest}"
        );
    }
}

/// A concave tool only removes material, so the planar radius encloses the carved
/// mesh; planes that close nothing have no radius.
#[test]
fn the_planar_radius_encloses_a_carved_stone_and_needs_a_closed_solid() {
    let carved = StoneGeometryBuf {
        tools: vec![ToolPrimitive::cylinder(
            Vec3::new(0.0, 0.6, 0.0),
            Vec3::Z,
            0.3,
            2.0,
        )],
        placements: vec![(0, 0)],
        ..StoneGeometryBuf::from_halfspaces(&box_planes(Vec3::new(1.0, 0.6, 1.0)))
    };
    let mut cache = MeshCache::default();
    let drawn = cache
        .get_or_build_geometry(&carved)
        .expect("the grooved box closes")
        .bounding_radius();
    let planar = planar_bounding_radius(&carved).expect("the box closes");
    assert!(planar >= drawn - 1e-9, "{planar} < {drawn}");
    let builds = cache.build_count();
    let measured = planar_bounding_radius_cached(&carved, &mut cache).expect("the box closes");
    assert_eq!(
        measured, planar,
        "a stone with tools is measured by its planes"
    );
    assert_eq!(
        cache.build_count(),
        builds,
        "and the carved mesh is not evicted"
    );

    let open = StoneGeometryBuf::from_halfspaces(&[(Vec3::X, 1.0), (Vec3::NEG_X, 1.0)]);
    assert!(planar_bounding_radius(&open).is_none());
}
