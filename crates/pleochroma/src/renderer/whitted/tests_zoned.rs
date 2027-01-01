//! The Ray-Traced tint of a zoned stone follows its zones.
//!
//! The built-in Ametrine has amethyst on `x < 0` and citrine on `x >= 0` (a sharp half space
//! through the origin of an identity zone frame, `ametrine_zoning`). The stone here is a unit
//! cube, traced with an index of one so a ray goes straight through and the result is the
//! transmission of its path alone.

use glam::Vec3;

use super::{
    WhittedPrep,
    chain::{ChainStart, trace_chain},
    zoned_tint::{ZonePath, ZonedTint},
};
use crate::{
    geometry::GpuFacetPlane,
    optics::{
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::{Camera, EnvironmentSource, Ray, build_plane_soa, zoned::ZONE_SLOTS},
    },
    renderer::{engine::RayOptions, env_map::EnvironmentMap, frame_scene::FrameScene},
};

/// The distance a ray travels inside the cube between the entry restart and the far face.
const INSIDE: f32 = 1.0 - 1.0e-4;

/// A cube of half-width 0.5 about the origin.
fn cube() -> Vec<GpuFacetPlane> {
    [
        (Vec3::X, -0.5),
        (Vec3::NEG_X, -0.5),
        (Vec3::Y, -0.5),
        (Vec3::NEG_Y, -0.5),
        (Vec3::Z, -0.5),
        (Vec3::NEG_Z, -0.5),
    ]
    .map(|(normal, d)| GpuFacetPlane::new(normal, d))
    .to_vec()
}

/// The built-in Ametrine on a stone 8 mm per model unit, so its zones absorb visibly.
fn ametrine() -> GemMaterial {
    let mut material = GemMaterial::by_name("Ametrine").expect("built-in ametrine");
    material.absorption_path_scale = 8.0;
    material
}

fn environment(map: &EnvironmentMap) -> EnvironmentSource<'_> {
    EnvironmentSource::hdr(map)
}

/// The radiance of the ray `origin + t * dir` through the cube of `material`, in a uniform
/// white environment.
fn traced(material: &GemMaterial, origin: Vec3, dir: Vec3) -> Vec3 {
    let planes = cube();
    let camera = Camera::new(0.0, 0.0, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let map = EnvironmentMap::uniform(4, 2, [1.0; 3]);
    let scene = FrameScene {
        camera: &camera,
        width: 2,
        height: 2,
        planes: &planes,
        facet_finishes: &[],
        material,
        max_bounces: 64,
        environment: environment(&map),
    };
    let prep = WhittedPrep::new(
        &scene,
        Fluorescence::none(),
        RayOptions {
            aa_taps: 1,
            fire: false,
        },
    )
    .expect("prep");
    let soa = build_plane_soa(&planes);
    trace_chain(
        &scene,
        crate::geometry::tool::PreparedTools::none(),
        &soa,
        &prep,
        ChainStart::new(Ray { origin, dir }, 1.0, -dir),
        None,
    )
}

/// A colorless cube's radiance along the same ray: what a transmission of one gives.
fn white(origin: Vec3, dir: Vec3) -> Vec3 {
    let clear = GemMaterial::new_custom("clear", 1.5, 0.0, 0.0, [0.0; 3]);
    traced(&clear, origin, dir)
}

fn tint_of(material: &GemMaterial) -> ZonedTint {
    let map = EnvironmentMap::uniform(4, 2, [1.0; 3]);
    ZonedTint::new(material, environment(&map)).expect("a zoned material")
}

fn assert_close(actual: Vec3, expected: Vec3, what: &str) {
    let error = (actual - expected).abs().max_element();
    assert!(error < 1.0e-4, "{what}: {actual:?} vs {expected:?}");
}

/// A ray through the cube on one side of the boundary is tinted by the zone on that side alone,
/// whichever direction it runs (across the optic axis or along it).
#[test]
fn a_ray_is_tinted_by_the_zone_it_runs_in() {
    let material = ametrine();
    let tint = tint_of(&material);
    let mut plain = material.clone();
    plain.zoning = None;
    let rays = [
        (Vec3::new(0.0, 0.0, 3.0), Vec3::NEG_Z, 0.0),
        (Vec3::new(0.0, 3.0, 0.0), Vec3::NEG_Y, INSIDE),
    ];
    for (offset, zone) in [(-0.25_f32, 0_usize), (0.25, 1)] {
        for (start, dir, axial) in rays {
            let origin = start + Vec3::new(offset, 0.0, 0.0);
            let reference = white(origin, dir);
            let expected = tint.zones()[zone].transmission(INSIDE, axial) * reference;
            assert_close(
                traced(&material, origin, dir),
                expected,
                &format!("zone {zone}, direction {dir:?}"),
            );
        }
    }
    // The citrine side is not the base zone's tint, which the unzoned material gives everywhere.
    let origin = Vec3::new(0.25, 0.0, 3.0);
    let zoned = traced(&material, origin, Vec3::NEG_Z);
    let base_only = traced(&plain, origin, Vec3::NEG_Z);
    assert!(
        (zoned - base_only).abs().max_element() > 1.0e-3,
        "{zoned:?} vs {base_only:?}"
    );
}

/// A ray that crosses the boundary adds each zone's optical depth over the part of its path in
/// that zone: half the path in each, here, which is neither zone's tint alone.
#[test]
fn a_ray_across_the_boundary_adds_the_depths_of_both_zones() {
    let material = ametrine();
    let tint = tint_of(&material);
    let origin = Vec3::new(3.0, 0.0, 0.0);
    let dir = Vec3::NEG_X;
    let mut path = ZonePath::EMPTY;
    path.length[0] = 0.5;
    path.length[1] = 0.5 - 1.0e-4;
    assert_eq!(path.length.len(), ZONE_SLOTS);
    let expected = tint.transmission(&path) * white(origin, dir);
    let zoned = traced(&material, origin, dir);
    assert_close(zoned, expected, "both zones");
    let amethyst = tint.zones()[0].transmission(INSIDE, 0.0) * white(origin, dir);
    let citrine = tint.zones()[1].transmission(INSIDE, 0.0) * white(origin, dir);
    assert!((zoned - amethyst).abs().max_element() > 1.0e-3);
    assert!((zoned - citrine).abs().max_element() > 1.0e-3);
}

/// A path that stays in one zone transmits exactly that zone's own binned transmission,
/// bit for bit.
#[test]
fn a_path_in_one_zone_transmits_what_that_zone_does() {
    let material = ametrine();
    let tint = tint_of(&material);
    for zone in 0..2 {
        let mut path = ZonePath::EMPTY;
        path.length[zone] = 0.7;
        path.axial[zone] = 0.3;
        assert_eq!(
            tint.transmission(&path).to_array().map(f32::to_bits),
            tint.zones()[zone]
                .transmission(0.7, 0.3)
                .to_array()
                .map(f32::to_bits)
        );
    }
}

/// The GPU Ray-Traced kernel has no zone tables, so a zoned stone's prep carries the zones
/// that make the GPU decline it, and an unzoned one carries none.
#[test]
fn only_a_zoned_material_prepares_zones() {
    let planes = cube();
    let camera = Camera::new(0.0, 0.0, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let map = EnvironmentMap::uniform(4, 2, [1.0; 3]);
    let prepared = |material: &GemMaterial| {
        let scene = FrameScene {
            camera: &camera,
            width: 2,
            height: 2,
            planes: &planes,
            facet_finishes: &[],
            material,
            max_bounces: 64,
            environment: environment(&map),
        };
        WhittedPrep::new(&scene, Fluorescence::none(), RayOptions::default())
            .expect("prep")
            .zoned
            .is_some()
    };
    let zoned = ametrine();
    let mut plain = zoned.clone();
    plain.zoning = None;
    assert!(prepared(&zoned));
    assert!(!prepared(&plain));
}
