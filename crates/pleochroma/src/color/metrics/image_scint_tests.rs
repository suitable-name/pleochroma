use super::*;
use crate::{
    color::metrics::{
        FinishedStone, camera_view_basis, evaluate_gem_optical_metrics, evaluate_optical_image,
        scintillation::{SCINT_ROCK_DEG, scintillation_yaw_term_for_calibration},
    },
    geometry::{cuts::StandardGemCuts, plane::GpuFacetPlane, tool::StoneGeometry},
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, LightingPreset},
    },
};
use std::{cell::Cell, f32::consts::FRAC_PI_2};

const POSE: [f32; 3] = [0.6, 0.45, 2.4];

/// Evaluates the round brilliant under `LightTent` at the shared pose.
fn evaluate(
    want_fire: bool,
    want_scintillation: bool,
    pose: Option<[f32; 3]>,
    cancelled: impl Fn() -> bool,
) -> Result<OpticalImage, OpticalImageError> {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let camera = Camera::new(POSE[0], POSE[1], POSE[2], 42.0);
    let request = OpticalImageRequest {
        camera: &camera,
        width: 30,
        height: 19,
        samples: 2,
        projection_size: None,
        tile_origin: None,
        geometry: StoneGeometry::planes_only(&planes),
        finishes: &[],
        material: &material,
        environment: LightingPreset::LightTent.studio(1.0, 0.85, 0.95),
        want_fire,
        want_scintillation,
        pose,
    };
    evaluate_optical_image(&request, cancelled)
}

/// A map of `size` x `size` hit pixels whose brilliance fraction is given by `fraction`.
fn map_from(size: u32, fraction: impl Fn(u32, u32) -> bool) -> OpticalImage {
    let mut pixels = Vec::new();
    for y in 0..size {
        for x in 0..size {
            let brilliant = fraction(x, y);
            pixels.push(OpticalPixel {
                hits: 1,
                classes: if brilliant {
                    [0, 0, 1, 0]
                } else {
                    [0, 1, 0, 0]
                },
                ..OpticalPixel::default()
            });
        }
    }
    OpticalImage {
        width: size,
        height: size,
        samples: 1,
        fire_computed: false,
        scint_computed: false,
        origin: [0, 0],
        pixels,
        total: OpticalPixel::default(),
    }
}

#[test]
fn scintillation_off_leaves_every_existing_field_unchanged() {
    let off = evaluate(true, false, Some(POSE), || false).unwrap();
    let on = evaluate(true, true, Some(POSE), || false).unwrap();
    assert!(!off.scint_computed);
    assert!(on.scint_computed);
    assert!(
        off.pixels
            .iter()
            .all(|p| p.scint_poses == 0 && p.scint_returned == 0)
    );
    assert_eq!(off.pixels.len(), on.pixels.len());
    for (a, b) in off.pixels.iter().zip(&on.pixels) {
        assert_eq!(a.hits, b.hits);
        assert_eq!(a.classes, b.classes);
        assert_eq!(a.fire_sum_deg.to_bits(), b.fire_sum_deg.to_bits());
        assert_eq!(a.fire_qualified, b.fire_qualified);
        assert_eq!(a.fire_rejected, b.fire_rejected);
        assert_eq!(a.centre.entry_facet, b.centre.entry_facet);
        assert_eq!(a.centre.exit_facet, b.centre.exit_facet);
        assert_eq!(a.centre.bounces, b.centre.bounces);
        assert_eq!(a.centre.reason, b.centre.reason);
        assert_eq!(a.mixed_facets, b.mixed_facets);
    }
    assert_eq!(off.total.classes, on.total.classes);
    assert_eq!(
        off.total.fire_sum_deg.to_bits(),
        on.total.fire_sum_deg.to_bits()
    );
    // A pose without the request changes nothing either.
    let pose_only = evaluate(true, false, None, || false).unwrap();
    assert_eq!(pose_only.total.classes, off.total.classes);
}

/// The camera of the map at `POSE` with the given roll and pan (none for the plain orbit camera).
fn map_camera(roll: f32, pan: [f32; 2]) -> Camera {
    let mut camera = Camera::new(POSE[0], POSE[1], POSE[2], 42.0)
        .with_roll(roll)
        .with_pan(pan);
    camera.fov_tan = 0.5;
    camera
}

#[test]
fn rock_samples_turn_two_axes_by_plus_and_minus_the_amplitude() {
    assert_eq!(SCINT_ROCK_SAMPLES.len(), usize::from(POSES));
    assert_eq!(
        SCINT_ROCK_SAMPLES.len() % 2,
        1,
        "an odd count keeps the variance below 0.25"
    );
    let (_, base_deg) = SCINT_ROCK_SAMPLES[BASE_POSE];
    assert_eq!(
        base_deg.to_bits(),
        0.0f32.to_bits(),
        "the base pose is not turned"
    );
    for axis in [RockAxis::Right, RockAxis::Up] {
        for sign in [-1.0f32, 1.0] {
            let amplitude = sign * SCINT_ROCK_DEG;
            let found = SCINT_ROCK_SAMPLES
                .iter()
                .filter(|&&(a, deg)| a == axis && deg.to_bits() == amplitude.to_bits())
                .count();
            assert_eq!(found, 1, "{axis:?} {amplitude}");
        }
    }
}

/// The rock cameras are rigid turns of the map camera about its own right and up axes: the base
/// pose is the camera itself, the axis a sample turns about stays, and the turn is the
/// sample's angle. A rolled, panned camera keeps its roll and framing the same way.
#[test]
fn rock_cameras_are_rigid_turns_of_the_map_camera() {
    for request in [map_camera(0.0, [0.0, 0.0]), map_camera(0.3, [0.25, -0.4])] {
        let cameras = temporal_cameras(&request);
        assert_eq!(cameras.len(), SCINT_ROCK_SAMPLES.len());
        let base = &cameras[BASE_POSE];
        for (got, want) in [
            (base.origin, request.origin),
            (base.forward, request.forward),
            (base.right, request.right),
            (base.up, request.up),
        ] {
            assert_eq!(
                got.to_array().map(f32::to_bits),
                want.to_array().map(f32::to_bits)
            );
        }
        for (camera, (axis, deg)) in cameras.iter().zip(SCINT_ROCK_SAMPLES) {
            let kept = match axis {
                RockAxis::Right => (camera.right, request.right),
                RockAxis::Up => (camera.up, request.up),
            };
            assert_eq!(
                kept.0.to_array().map(f32::to_bits),
                kept.1.to_array().map(f32::to_bits),
                "the axis of the turn stays: {axis:?} {deg}"
            );
            let turned = camera.forward.angle_between(request.forward).to_degrees();
            assert!(
                (turned - deg.abs()).abs() < 1e-2,
                "{axis:?} {deg}: {turned}"
            );
            assert!((camera.origin.length() - request.origin.length()).abs() < 1e-4);
            assert!((camera.forward.length() - 1.0).abs() < 1e-5);
            assert!(camera.forward.dot(camera.right).abs() < 1e-5);
            assert!(camera.forward.dot(camera.up).abs() < 1e-5);
            assert!(camera.right.dot(camera.up).abs() < 1e-5);
            assert_eq!(
                camera.fov_tan.to_bits(),
                0.5f32.to_bits(),
                "the request's field of view"
            );
        }
    }
}

/// The image domain turns the plain orbit camera the way the grid turns its view frame, so pose
/// `i` of the image is pose `i` of the grid.
#[test]
fn rock_cameras_follow_the_grid_frame() {
    let cameras = temporal_cameras(&map_camera(0.0, [0.0, 0.0]));
    let (forward, right, up) = camera_view_basis(POSE[0], POSE[1]);
    for (camera, (axis, deg)) in cameras.iter().zip(SCINT_ROCK_SAMPLES) {
        let about = match axis {
            RockAxis::Right => right,
            RockAxis::Up => up,
        };
        let angle = deg.to_radians();
        let expected = [
            rotated_about(forward, about, angle),
            rotated_about(right, about, angle),
            rotated_about(up, about, angle),
        ];
        for (got, want) in [camera.forward, camera.right, camera.up]
            .into_iter()
            .zip(expected)
        {
            assert!((got - want).length() < 1e-5, "{axis:?} {deg}");
        }
    }
}

/// A flat slab seen from above, as outward-facing planes.
fn slab() -> Vec<GpuFacetPlane> {
    vec![
        GpuFacetPlane::new(Vec3::X, -1.0),
        GpuFacetPlane::new(Vec3::NEG_X, -1.0),
        GpuFacetPlane::new(Vec3::Y, -0.15),
        GpuFacetPlane::new(Vec3::NEG_Y, -0.15),
        GpuFacetPlane::new(Vec3::Z, -1.0),
        GpuFacetPlane::new(Vec3::NEG_Z, -1.0),
    ]
}

/// The grid figure `scintillation_pct` of `planes` in diamond, table up, under `LightTent`.
fn grid_figure(planes: &[GpuFacetPlane]) -> f32 {
    evaluate_gem_optical_metrics(
        planes,
        &GemMaterial::diamond(),
        0.0,
        FRAC_PI_2,
        LightingPreset::LightTent.studio(1.0, 0.85, 0.95),
    )
    .scintillation_pct
}

#[test]
fn a_faceted_stone_scores_above_a_flat_slab() {
    let faceted = grid_figure(&StandardGemCuts::standard_round_brilliant());
    let flat = grid_figure(&slab());
    assert!((0.0..=100.0).contains(&faceted), "{faceted}");
    assert!((0.0..=100.0).contains(&flat), "{flat}");
    assert!(faceted > flat, "faceted {faceted} against slab {flat}");
}

#[test]
fn the_grid_figure_is_deterministic() {
    let planes = StandardGemCuts::standard_round_brilliant();
    assert_eq!(
        grid_figure(&planes).to_bits(),
        grid_figure(&planes).to_bits()
    );
}

/// The calibration entry keeps the spatial term and the weights, so it is a figure of the same
/// kind: in range, deterministic, the placeholder without planes, and equal to the rock figure
/// where nothing flickers at all (a slab has no temporal term in either direction).
#[test]
fn the_yaw_calibration_entry_is_a_figure_of_the_same_kind() {
    let environment = LightingPreset::LightTent.studio(1.0, 0.85, 0.95);
    let material = GemMaterial::diamond();
    let yaw_figure = |planes: &[GpuFacetPlane]| {
        scintillation_yaw_term_for_calibration(
            FinishedStone::polished(StoneGeometry::planes_only(planes)),
            &material,
            0.0,
            FRAC_PI_2,
            environment,
        )
    };
    let faceted = StandardGemCuts::standard_round_brilliant();
    let value = yaw_figure(&faceted);
    assert!((0.0..=100.0).contains(&value), "{value}");
    assert_eq!(value.to_bits(), yaw_figure(&faceted).to_bits());
    let flat = slab();
    // A slab has no temporal term in either direction: the same value, bit for bit
    // (`fma(W, 0, s) == s`).
    assert_eq!(yaw_figure(&flat).to_bits(), grid_figure(&flat).to_bits());
    let none: [GpuFacetPlane; 0] = [];
    assert_eq!(yaw_figure(&none).to_bits(), grid_figure(&none).to_bits());
}

/// A stone with a non-finite plane does not panic the temporal term, for an isotropic and an
/// anisotropic (pair path) material, and every count it reports stays within its poses.
#[test]
fn a_non_finite_plane_gives_finite_temporal_counts() {
    let mut planes = StandardGemCuts::standard_round_brilliant();
    planes[0].d = f32::NAN;
    let camera = Camera::new(POSE[0], POSE[1], POSE[2], 42.0);
    for material in [GemMaterial::diamond(), GemMaterial::sapphire()] {
        let request = OpticalImageRequest {
            camera: &camera,
            width: 12,
            height: 12,
            samples: 1,
            projection_size: None,
            tile_origin: None,
            geometry: StoneGeometry::planes_only(&planes),
            finishes: &[],
            material: &material,
            environment: LightingPreset::LightTent.studio(1.0, 0.85, 0.95),
            want_fire: false,
            want_scintillation: true,
            pose: Some(POSE),
        };
        let prepared = PreparedEval::new_finished(
            request.geometry,
            request.finishes,
            &material,
            request.environment,
        )
        .expect("planes");
        let sampler = TemporalSampler::new(&request, &prepared, POSE, [12, 12], [0, 0], [1.0, 1.0]);
        for y in 0..12 {
            for x in 0..12 {
                let mut pixel = OpticalPixel::default();
                sampler
                    .apply(x, y, &mut pixel, &|| false)
                    .expect("nothing cancels it");
                assert!(
                    pixel.scint_returned <= pixel.scint_poses,
                    "{} pixel {x},{y}: {} of {}",
                    material.name,
                    pixel.scint_returned,
                    pixel.scint_poses
                );
            }
        }
    }
}

#[test]
fn temporal_variance_is_bernoulli_and_capped() {
    let image = evaluate(false, true, Some(POSE), || false).unwrap();
    let mut computed = 0;
    let mut flickering = 0;
    for (i, pixel) in image.pixels.iter().enumerate() {
        assert!(pixel.scint_poses == 0 || pixel.scint_poses == 5, "{i}");
        assert!(pixel.scint_returned <= pixel.scint_poses);
        match image.temporal_variance(i) {
            None => assert_eq!(pixel.scint_poses, 0),
            Some(v) => {
                computed += 1;
                assert!(pixel.hits > 0, "a pixel without hits has no temporal term");
                let allowed = [0.0_f32, 0.16, 0.24];
                assert!(allowed.iter().any(|a| (a - v).abs() < 1e-6), "{v}");
                flickering += usize::from(v > 0.0);
            }
        }
    }
    assert!(
        computed > 50,
        "the stone must cover part of the frame: {computed}"
    );
    assert!(flickering > 0, "some pixel must flip within the rock");
    assert!(image.temporal_variance(image.pixels.len()).is_none());
}

#[test]
fn spatial_term_is_zero_on_a_uniform_map_and_positive_on_a_checkerboard() {
    let uniform = map_from(9, |_, _| true);
    assert!(
        scintillation_spatial(&uniform)
            .iter()
            .all(|s| s.abs() < 1e-3)
    );
    let checker = map_from(9, |x, y| (x + y) % 2 == 0);
    let spatial = scintillation_spatial(&checker);
    assert!(spatial.iter().all(|s| (0.0..=100.0).contains(s)));
    assert!(spatial.iter().all(|s| *s > 10.0), "{spatial:?}");
    // The single-pixel read equals the whole pass, bit for bit, at the corner and inside.
    for i in [0, 8, 40, 72, 80] {
        assert_eq!(
            scintillation_spatial_at(&checker, i).to_bits(),
            spatial[i].to_bits()
        );
    }
    // A pixel with no hits reads zero in both.
    let mut hole = map_from(5, |x, y| (x + y) % 2 == 0);
    hole.pixels[12] = OpticalPixel::default();
    assert_eq!(scintillation_spatial(&hole)[12], 0.0);
    assert_eq!(scintillation_spatial_at(&hole, 12), 0.0);
    // A size/pixel mismatch reads all zero rather than panicking.
    hole.width = 6;
    assert!(scintillation_spatial(&hole).iter().all(|s| *s == 0.0));
}

#[test]
fn index_combines_sixty_forty() {
    let mut image = map_from(3, |_, _| true);
    image.scint_computed = true;
    // Pixel 4: two of five poses returned, so the Bernoulli variance is the cap 0.24.
    image.pixels[4].scint_returned = 2;
    image.pixels[4].scint_poses = 5;
    let spatial = vec![50.0; 9];
    let index = scintillation_index(&image, &spatial, 4).unwrap();
    assert!(
        (index - 0.4_f32.mul_add(100.0, 0.6 * 50.0)).abs() < 1e-3,
        "{index}"
    );
    // Never flipping: temporal zero, spatial only.
    image.pixels[4].scint_returned = 5;
    let steady = scintillation_index(&image, &spatial, 4).unwrap();
    assert!((steady - 30.0).abs() < 1e-3, "{steady}");
    // Not computed: no index.
    assert!(scintillation_index(&image, &spatial, 3).is_none());
    // The aggregate sits between its two terms and is finite.
    let aggregate = image.scintillation_pct();
    assert!((0.0..=100.0).contains(&aggregate));
    // The hover's single-pixel read equals the full pass bit for bit, flicker or not.
    let full = scintillation_spatial(&image);
    for i in 0..9 {
        assert_eq!(
            scintillation_index_at(&image, i).map(f32::to_bits),
            scintillation_index(&image, &full, i).map(f32::to_bits)
        );
    }
}

#[test]
fn pose_none_with_scintillation_is_invalid_input() {
    assert_eq!(
        evaluate(false, true, None, || false).unwrap_err(),
        OpticalImageError::InvalidInput
    );
    for bad in [
        [f32::NAN, 0.4, 2.4],
        [0.6, 0.4, 0.0],
        [0.6, f32::INFINITY, 2.4],
    ] {
        assert_eq!(
            evaluate(false, true, Some(bad), || false).unwrap_err(),
            OpticalImageError::InvalidInput
        );
    }
}

#[test]
fn cancellation_inside_the_offset_loop() {
    // Calls the plain evaluation makes: the threshold lies just past them, inside the
    // temporal loop of the scintillation run.
    let plain_calls = Cell::new(0_u32);
    evaluate(false, false, None, || {
        plain_calls.set(plain_calls.get() + 1);
        false
    })
    .unwrap();
    // A non-cancelling counter pins where the checks sit: one at the entry of `apply` and
    // one before each of the four non-base offsets, for every hit pixel (a hit pixel whose
    // base ray misses leaves after the entry check).
    let counted = Cell::new(0_u32);
    let image = evaluate(false, true, Some(POSE), || {
        counted.set(counted.get() + 1);
        false
    })
    .unwrap();
    let expected_extra: u32 = image
        .pixels
        .iter()
        .filter(|p| p.hits > 0)
        .map(|p| if p.scint_poses > 0 { 5 } else { 1 })
        .sum();
    assert!(expected_extra > 0, "the stone must produce hit pixels");
    assert_eq!(
        counted.get(),
        plain_calls.get() + expected_extra,
        "one check per pose, inside the offset loop"
    );
    let limit = plain_calls.get() + 3;
    let count = Cell::new(0_u32);
    let cancel_late = || {
        count.set(count.get() + 1);
        count.get() > limit
    };
    assert_eq!(
        evaluate(false, true, Some(POSE), cancel_late).unwrap_err(),
        OpticalImageError::Cancelled
    );
    count.set(0);
    assert!(evaluate(false, false, None, cancel_late).is_ok());
}

/// A one-pixel image with the given temporal counts.
fn counts(modes: u8, poses: u8, returned: u8, both: u8) -> OpticalImage {
    OpticalImage {
        width: 1,
        height: 1,
        samples: 1,
        fire_computed: false,
        scint_computed: true,
        origin: [0, 0],
        pixels: vec![OpticalPixel {
            hits: 1,
            modes,
            scint_poses: poses,
            scint_returned: returned,
            scint_both: both,
            ..OpticalPixel::default()
        }],
        total: OpticalPixel::default(),
    }
}

#[test]
fn a_steadily_returned_eigenmode_is_not_flicker() {
    let variance = |modes, poses, returned, both| {
        counts(modes, poses, returned, both)
            .temporal_variance(0)
            .expect("the term is computed")
    };
    // Isotropic: the Bernoulli variance of 2 returns in 5 poses.
    assert!((variance(0, 5, 2, 0) - 0.24).abs() < 1e-6);
    // Anisotropic, one eigenmode returned at every pose: a steady half, no flicker.
    assert!(variance(2, 10, 5, 0).abs() < 1e-6);
    // Both eigenmodes returned together at 2 of 5 poses: the isotropic flicker.
    assert!((variance(2, 10, 4, 2) - 0.24).abs() < 1e-6);
    // One eigenmode steady, the other at 2 of 5 poses: the weights 1, 1, 0.5, 0.5, 0.5.
    assert!((variance(2, 10, 7, 2) - 0.06).abs() < 1e-6);
}
