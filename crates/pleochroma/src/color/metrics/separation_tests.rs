//! The figures that read the one angular separation (`ledger/frame.rs`,
//! `separation_deg`) of Fire, the pattern spread and Doubling: `atan2` of the cross and dot
//! products in `f64`, never `acos` of an `f32` dot product.

use glam::Vec3;

use super::{
    pattern::{CellState, PatternCell, PatternPose, PatternStack, REGION_CENTER},
    pattern_figures::pattern_figures,
};
use crate::{
    geometry::{cuts::StandardGemCuts, tool::StoneGeometry},
    optics::{materials::GemMaterial, raytracer::LightingPreset},
};

/// The `f32` unit vector along `(1, 1, 0)`, whose `f32` self-dot is 0.99999994 (not 1).
fn diagonal() -> Vec3 {
    Vec3::new(1.0, 1.0, 0.0).normalize()
}

/// The pattern spread of cells whose exit directions are identical `f32` copies of a
/// diagonal is exactly 0 (an `acos` would read 0.0198 degrees).
#[test]
fn identical_exit_directions_have_no_pattern_spread() {
    let exit = diagonal().to_array();
    let cell = PatternCell {
        state: CellState::Lit,
        zone: [0.0, 0.0, 1.0],
        exit: Some(exit),
        path: Some(1),
    };
    let stack = PatternStack {
        grid: 4,
        region: vec![REGION_CENTER; 16],
        poses: vec![PatternPose {
            cells: vec![cell; 16],
        }],
    };
    assert_eq!(pattern_figures(&stack).face.direction_spread_deg, 0.0);
}

/// A uniaxial stone whose ordinary index does not disperse but whose extraordinary index
/// does shows Fire through the image path (the extraordinary mode's F and C traces differ); the
/// same stone with a flat extraordinary index shows exactly none. The removed `zero_dispersion`
/// mask read only the ordinary indices and forced 0 for the first stone.
#[test]
fn an_extraordinary_mode_with_dispersion_gives_fire_in_the_image() {
    use crate::{
        color::metrics::{OpticalImageRequest, evaluate_optical_image},
        optics::{dispersion::DispersionModel, raytracer::Camera},
    };
    let planes = StandardGemCuts::standard_round_brilliant();
    let camera = Camera::new(0.6, 0.45, 2.4, 42.0).expect("a fixed pose is a valid camera");
    let fire_sum = |extraordinary_b: f32| {
        let mut material = GemMaterial::sapphire();
        material.dispersion = DispersionModel::Cauchy {
            a: 1.65,
            b: 0.0,
            c: 0.0,
        };
        material.uniaxial_extraordinary_dispersion = Some(DispersionModel::Cauchy {
            a: 1.72,
            b: extraordinary_b,
            c: 0.0,
        });
        let request = OpticalImageRequest {
            camera: &camera,
            width: 24,
            height: 24,
            samples: 2,
            projection_size: None,
            tile_origin: None,
            geometry: StoneGeometry::planes_only(&planes),
            finishes: &[],
            material: &material,
            environment: LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95),
            want_fire: true,
            want_scintillation: false,
            pose: None,
        };
        let image = evaluate_optical_image(&request, || false).expect("the image completes");
        image.total.fire_sum_deg
    };
    assert!(
        fire_sum(0.02) > 0.0,
        "a dispersive extraordinary mode has Fire"
    );
    assert_eq!(fire_sum(0.0), 0.0, "no dispersion in either mode has none");
}
