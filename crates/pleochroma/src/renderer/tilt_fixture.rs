//! The fixture of "a tilted frame is the turned stone table up", shared by the three CPU
//! engines.
//!
//! A camera tilted 40 degrees under a lighting that follows the viewer sees what a table-up
//! camera sees of the stone turned by the same rotation: rays, stone and sky all turn
//! together. The stone is colorless, isotropic and not symmetric.

use glam::{Mat3, Vec3};

use crate::{
    color::ColorSpace,
    geometry::{GpuFacetPlane, cuts::StandardGemCuts, tool::PreparedTools},
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, LightingPreset, build_plane_soa, camera::FACE_UP_PITCH},
    },
    renderer::{frame_scene::FrameScene, whitted::whitted_primary_hit},
};

#[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
pub(super) mod hardware;

/// Pixels per side of both pictures.
const SIDE: u32 = 64;
/// The tilt of the camera away from table up, degrees.
pub(super) const TILT_DEG: f32 = 40.0;
/// Largest mean absolute error of a channel, as a share of white.
const MEAN_LIMIT: f32 = 0.002;
/// A pixel with a channel error above this share of white counts as differing.
const PIXEL_LIMIT: f32 = 0.02;

/// How two pictures of the fixture differ, in shares of white.
struct Difference {
    mean: Vec3,
    differing: usize,
    differing_off_edge: usize,
}

impl Difference {
    fn between(a: &[Vec3], b: &[Vec3], edges: &[bool]) -> Self {
        let white = b.iter().fold(0.0_f32, |max, v| max.max(v.max_element()));
        assert!(white > 0.1, "the reference picture is dark: {white}");
        let mut sum = Vec3::ZERO;
        let (mut differing, mut differing_off_edge) = (0, 0);
        for ((a, b), &edge) in a.iter().zip(b).zip(edges) {
            let error = (*a - *b).abs() / white;
            sum += error;
            if error.max_element() > PIXEL_LIMIT {
                differing += 1;
                differing_off_edge += usize::from(!edge);
            }
        }
        Self {
            mean: sum / a.len() as f32,
            differing,
            differing_off_edge,
        }
    }

    /// Mean error below 0.002 of white in every channel, under 2 % of the pixels differing and
    /// every one of those on an edge.
    fn agrees(&self) -> bool {
        self.mean.max_element() < MEAN_LIMIT
            && self.differing * 50 < (SIDE * SIDE) as usize
            && self.differing_off_edge == 0
    }
}

/// The brilliant with one side sliced off: the plane `0.8 x + 0.6 y = 0.75` cuts the girdle at
/// `+x` (radius 1), so no rotation or mirror of the frame maps the stone onto itself.
pub(super) fn lopsided_stone() -> Vec<GpuFacetPlane> {
    let mut planes = StandardGemCuts::standard_round_brilliant();
    planes.push(GpuFacetPlane::new(Vec3::new(0.8, 0.6, 0.0), -0.75));
    planes
}

/// `planes` turned by `rotation` about the origin, the point both cameras look at.
fn turned(planes: &[GpuFacetPlane], rotation: Mat3) -> Vec<GpuFacetPlane> {
    planes
        .iter()
        .map(|plane| GpuFacetPlane::new(rotation * Vec3::from_array(plane.normal), plane.d))
        .collect()
}

fn camera_at(pitch: f32) -> Camera {
    Camera::new(0.0, pitch, 5.0, 18.0).expect("a fixed pose is a valid camera")
}

/// Columns right, up, backwards.
fn basis(camera: &Camera) -> Mat3 {
    Mat3::from_cols(camera.right, camera.up, -camera.forward)
}

/// The facet of every pixel's centre ray (`usize::MAX` for a miss), after checking that the
/// tilted rays turned by `rotation` are the table-up rays.
fn centre_facets(
    tilted: &FrameScene<'_>,
    table_up: &FrameScene<'_>,
    rotation: Mat3,
) -> (Vec<usize>, Vec<usize>) {
    let soa_tilted = build_plane_soa(tilted.planes);
    let soa_up = build_plane_soa(table_up.planes);
    let side = SIDE as f32;
    let mut facets = (Vec::new(), Vec::new());
    for pixel in 0..SIDE * SIDE {
        let (x, y) = ((pixel % SIDE) as f32, (pixel / SIDE) as f32);
        let a = tilted.camera.generate_ray(x, y, side, side, 0.0, 0.0);
        let b = table_up.camera.generate_ray(x, y, side, side, 0.0, 0.0);
        assert!((rotation * a.dir - b.dir).length() < 1e-5, "pixel {pixel}");
        assert!(
            (rotation * a.origin - b.origin).length() < 1e-4,
            "pixel {pixel}"
        );
        let hit = |scene, soa, ray| {
            whitted_primary_hit(scene, PreparedTools::none(), soa, ray)
                .map_or(usize::MAX, |hit| hit.facet_idx)
        };
        facets.0.push(hit(tilted, &soa_tilted, a));
        facets.1.push(hit(table_up, &soa_up, b));
    }
    facets
}

/// Pixels with a neighbor (of the eight) whose centre ray meets another facet, from the
/// geometry alone.
fn edge_mask(facets: &[usize]) -> Vec<bool> {
    let side = SIDE as usize;
    (0..side * side)
        .map(|pixel| {
            let (x, y) = (pixel % side, pixel / side);
            (y.saturating_sub(1)..(y + 2).min(side)).any(|ny| {
                (x.saturating_sub(1)..(x + 2).min(side))
                    .any(|nx| facets[ny * side + nx] != facets[pixel])
            })
        })
        .collect()
}

/// Checks one CPU engine: `render` gives the mean XYZ of every pixel of a scene, with the same
/// samples for every scene.
///
/// For both viewer lightings the tilted frame agrees with the turned stone table up, and two
/// controls do not: the tilted frame under the table-up sky, and the stone turned the wrong way.
pub(super) fn assert_a_tilted_frame_is_the_turned_stone(
    render: impl Fn(&FrameScene<'_>) -> Vec<Vec3>,
) {
    let tilted_camera = camera_at(FACE_UP_PITCH - TILT_DEG.to_radians());
    let up_camera = camera_at(FACE_UP_PITCH);
    let rotation = basis(&up_camera) * basis(&tilted_camera).transpose();
    let stone = lopsided_stone();
    let right_way = turned(&stone, rotation);
    let wrong_way = turned(&stone, rotation.transpose());
    let material = GemMaterial::new_custom("tilt fixture glass", 1.76, 0.0, 0.0, [0.0; 3]);
    let linear = |scene: &FrameScene<'_>| -> Vec<Vec3> {
        render(scene)
            .into_iter()
            .map(|xyz| ColorSpace::Srgb.xyz_to_linear(xyz))
            .collect()
    };
    for preset in [LightingPreset::IsoHemisphere, LightingPreset::Aset] {
        let scene = |camera, planes| FrameScene {
            camera,
            width: SIDE,
            height: SIDE,
            planes,
            facet_finishes: &[],
            material: &material,
            max_bounces: 12,
            environment: preset.studio(1.0, 0.85, 0.95),
        };
        let tilted = scene(&tilted_camera, &stone).lit_for_viewer();
        let table_up = scene(&up_camera, &right_way).lit_for_viewer();

        // The geometry first: the rays turn into each other and meet the same facets.
        let (facets_tilted, facets_up) = centre_facets(&tilted, &table_up, rotation);
        let edges = edge_mask(&facets_up);
        let on_stone = facets_up.iter().filter(|&&f| f != usize::MAX).count();
        assert!(on_stone > 500, "only {on_stone} pixels on the stone");
        for (pixel, (a, b)) in facets_tilted.iter().zip(&facets_up).enumerate() {
            assert!(a == b || edges[pixel], "pixel {pixel}: facet {a} and {b}");
        }

        let expected = linear(&table_up);
        let got = Difference::between(&linear(&tilted), &expected, &edges);
        assert!(
            got.agrees(),
            "{preset:?}: mean {}, {} pixels differ, {} off the edges",
            got.mean,
            got.differing,
            got.differing_off_edge
        );
        let unturned = scene(&tilted_camera, &stone);
        let control = Difference::between(&linear(&unturned), &expected, &edges);
        assert!(!control.agrees(), "{preset:?}: the unturned sky passes");
        let mistaken = scene(&up_camera, &wrong_way).lit_for_viewer();
        let control = Difference::between(&linear(&mistaken), &expected, &edges);
        assert!(!control.agrees(), "{preset:?}: the wrong sign passes");
    }
}
