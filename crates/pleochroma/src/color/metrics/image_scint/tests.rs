use super::*;
use crate::{
    color::metrics::{
        Head, OpticalImageRequest, Sky, evaluate_gem_optical_metrics, evaluate_optical_image,
        ledger::test_stones::{library, lightness_by_hand, plate},
        metric_sky,
    },
    geometry::{cuts::StandardGemCuts, plane::GpuFacetPlane, tool::StoneGeometry},
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, EnvironmentSource, LightingPreset, camera::FACE_UP_PITCH},
    },
    renderer::optical_overlay::{OpticalPresentation, optical_rgba},
};
use pleochroma_vault::test_designs::TestDesign;
use std::{cell::Cell, f32::consts::FRAC_PI_2};

const POSE: [f32; 3] = [0.6, 0.45, 2.4];

/// The Grading tray with its head of 16 degrees.
fn tray() -> EnvironmentSource<'static> {
    LightingPreset::IsoHemisphere
        .studio(1.0, 0.85, 0.95)
        .with_head_shadow(16.0)
}

fn pose_camera() -> Camera {
    Camera::new(POSE[0], POSE[1], POSE[2], 42.0).expect("a fixed pose is a valid camera")
}

/// A request for one sample per pixel of `planes` under the tray, the scintillation layer on.
fn request<'a>(
    camera: &'a Camera,
    planes: &'a [GpuFacetPlane],
    material: &'a GemMaterial,
    (width, height): (u32, u32),
) -> OpticalImageRequest<'a> {
    OpticalImageRequest {
        camera,
        width,
        height,
        samples: 1,
        projection_size: None,
        tile_origin: None,
        geometry: StoneGeometry::planes_only(planes),
        finishes: &[],
        material,
        environment: tray(),
        want_fire: false,
        want_scintillation: true,
        pose: Some(POSE),
    }
}

/// Evaluates the round brilliant under `LightTent` at the shared pose.
fn evaluate(
    want_fire: bool,
    want_scintillation: bool,
    pose: Option<[f32; 3]>,
    cancelled: impl Fn() -> bool,
) -> Result<OpticalImage, OpticalImageError> {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let camera = pose_camera();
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

/// How many pixels of the 30 x 19 image of [`evaluate`] have a centre ray that meets the
/// stone, found with the stone's own intersection.
fn centre_hits() -> usize {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let camera = pose_camera();
    let prepared =
        PreparedEval::new(StoneGeometry::planes_only(&planes), &material).expect("planes");
    (0..19_u32)
        .flat_map(|y| (0..30_u32).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let ray = camera.generate_ray(x as f32, y as f32, 30.0, 19.0, 0.0, 0.0);
            prepared.stone().intersect(ray).is_some()
        })
        .count()
}

/// The five cameras of the rock of `camera` with the turn of each, the camera itself first.
fn five(camera: &Camera) -> Vec<(Camera, DMat3)> {
    let own = Camera {
        origin: camera.origin,
        forward: camera.forward,
        right: camera.right,
        up: camera.up,
        fov_tan: camera.fov_tan,
    };
    std::iter::once((own, DMat3::IDENTITY))
        .chain(rocked_cameras(camera))
        .collect()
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
            .all(|p| p.scint_poses == 0 && p.scint_swing.to_bits() == 0)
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

/// `v` turned by `deg` degrees about the unit axis `k`, by Rodrigues' formula.
fn turned_by_hand(v: Vec3, k: Vec3, deg: f32) -> Vec3 {
    let (sin, cos) = deg.to_radians().sin_cos();
    v * cos + k.cross(v) * sin + k * k.dot(v) * (1.0 - cos)
}

/// The four turned cameras are rigid turns of the map camera by 3 degrees each way about
/// its own right and up axes; the axis stays, and a rolled, panned camera keeps its roll and
/// framing.
///
/// Fails when an axis, a sign or the angle differs from the hand formula.
#[test]
fn the_rock_cameras_are_the_four_turns_of_the_map_camera() {
    let mut rolled = pose_camera().with_roll(0.3).with_pan([0.25, -0.4]);
    rolled.fov_tan = 0.5;
    for camera in [pose_camera(), rolled] {
        let (right, up) = (camera.right, camera.up);
        let turns = [(right, 3.0), (right, -3.0), (up, 3.0), (up, -3.0)];
        for ((turned, rotation), (axis, deg)) in rocked_cameras(&camera).into_iter().zip(turns) {
            for (got, own) in [
                (turned.origin, camera.origin),
                (turned.forward, camera.forward),
                (turned.right, camera.right),
                (turned.up, camera.up),
            ] {
                let want = turned_by_hand(own, axis, deg);
                assert!((got - want).length() < 1.0e-5, "{deg}: {got} and {want}");
                let stored = (rotation * own.as_dvec3()).as_vec3();
                assert!(
                    (got - stored).length() < 1.0e-5,
                    "{deg}: {got} and {stored}"
                );
            }
            let kept = if axis == right {
                turned.right
            } else {
                turned.up
            };
            assert_eq!(
                kept.to_array().map(f32::to_bits),
                axis.to_array().map(f32::to_bits),
                "the axis of the turn stays"
            );
            assert_eq!(turned.fov_tan.to_bits(), camera.fov_tan.to_bits());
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

/// Every spot of the plate is dark in all five cameras, because what it mirrors stays
/// within 7 degrees of the eye, inside the head of 16, and the rest leaves by the back. So
/// every computed pixel reads 0.
///
/// The camera sees the middle 4 x 4 of the plate of 8 x 8 from 200 away, so no ray meets a
/// wall. Fails when a turned camera's directions are not turned back to the eye of the
/// image's camera by the right turn.
#[test]
fn the_plate_has_no_swing() {
    let stone = plate(1.54);
    let mut camera =
        Camera::new(0.0, FACE_UP_PITCH, 200.0, 42.0).expect("a fixed pose is a valid camera");
    camera.fov_tan = 0.01;
    let r = request(&camera, &stone.planes, &stone.material, (16, 16));
    let image = evaluate_optical_image(&r, || false).unwrap();
    for (i, pixel) in image.pixels.iter().enumerate() {
        assert_eq!(pixel.scint_poses, 5, "{i}");
        assert_eq!(scintillation_index_at(&image, i), Some(0.0), "{i}");
    }
    assert_eq!(image.scintillation_pct(), Some(0.0), "a measured zero");
}

/// The five lightness values of the pixel `(x, y)` of a `size` x `size` image of `eval` under
/// the tray, one camera at a time, summed outside the layer.
fn five_by_hand(
    eval: &PreparedEval<'_>,
    camera: &Camera,
    (x, y): (u32, u32),
    size: u32,
) -> [f32; 5] {
    let axis = -camera.forward;
    let pixel =
        |view: &Camera| view.generate_ray(x as f32, y as f32, size as f32, size as f32, 0.0, 0.0);
    // The eye of the centre ray in the image's own camera, for all five.
    let eye = -pixel(camera).dir;
    let values: Vec<f32> = five(camera)
        .iter()
        .map(|(view, turn)| {
            lightness_by_hand(eval, pixel(view), turn.transpose(), |dir, down_facing| {
                Sky::standard()
                    .light_toward(dir, down_facing, axis, eye, Head::soft(16.0))
                    .seen
            })
            .expect("a computed pixel meets the stone in all five cameras")
        })
        .collect();
    values.try_into().expect("five cameras")
}

/// Checks ten computed pixels of `image` against [`five_by_hand`].
fn check_ten_pixels(
    image: &OpticalImage,
    eval: &PreparedEval<'_>,
    camera: &Camera,
    material: &str,
) {
    let computed: Vec<usize> = (0..image.pixels.len())
        .filter(|&i| image.pixels[i].scint_poses == 5)
        .collect();
    assert!(computed.len() >= 100, "{material}: {}", computed.len());
    let size = image.width;
    let mut checked = 0;
    let mut largest = 0.0_f32;
    for &i in computed.iter().step_by(computed.len() / 10).take(10) {
        let at = u32::try_from(i).expect("a small image");
        let values = five_by_hand(eval, camera, (at % size, at / size), size);
        let high = values.into_iter().fold(f32::MIN, f32::max);
        let low = values.into_iter().fold(f32::MAX, f32::min);
        let swing = image.pixels[i].scint_swing;
        assert!(
            (swing - (high - low)).abs() < 1.0e-6,
            "{material} pixel {i}: {swing} and {values:?}"
        );
        largest = largest.max(swing);
        checked += 1;
    }
    assert_eq!(checked, 10);
    assert!(largest > 0.05, "{material}: no pixel changes: {largest}");
}

/// The swing of a pixel is the largest minus the smallest of its five lightness values.
///
/// Fails when a camera is left out, when the eye or the head moves with a turned camera, or
/// when its directions are not turned back.
#[test]
fn the_swing_is_the_largest_lightness_difference_of_the_five_cameras() {
    let Some(planes) = library(TestDesign::RoundTrichecker12) else {
        return;
    };
    let (camera, material) = (pose_camera(), GemMaterial::diamond());
    let r = request(&camera, &planes, &material, (48, 48));
    let image = evaluate_optical_image(&r, || false).unwrap();
    let eval = PreparedEval::new(r.geometry, &material).expect("planes");
    check_ten_pixels(&image, &eval, &camera, "diamond");
}

/// A birefringent pixel has five poses, not ten, and one lightness per camera from the
/// leaves of both rays.
#[test]
fn a_birefringent_pixel_has_five_poses() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let (camera, material) = (pose_camera(), GemMaterial::sapphire());
    let r = request(&camera, &planes, &material, (48, 48));
    let image = evaluate_optical_image(&r, || false).unwrap();
    assert!(image.pixels.iter().all(|p| [0, 5].contains(&p.scint_poses)));
    let eval = PreparedEval::new(r.geometry, &material).expect("planes");
    check_ten_pixels(&image, &eval, &camera, "sapphire");
}

/// A pixel is computed exactly when its centre ray meets the stone in all five cameras;
/// the others have no pose and no reading.
///
/// Fails when a miss of a turned camera counts as a dark view.
#[test]
fn a_pixel_that_leaves_the_stone_in_one_camera_is_not_computed() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let (camera, material) = (pose_camera(), GemMaterial::diamond());
    let r = request(&camera, &planes, &material, (96, 96));
    let image = evaluate_optical_image(&r, || false).unwrap();
    let eval = PreparedEval::new(r.geometry, &material).expect("planes");
    let cameras = five(&camera);
    let (mut computed, mut partly) = (0, 0);
    for (i, pixel) in image.pixels.iter().enumerate() {
        let at = u32::try_from(i).expect("a small image");
        let (x, y) = ((at % 96) as f32, (at / 96) as f32);
        let met: Vec<bool> = cameras
            .iter()
            .map(|(view, _)| {
                let ray = view.generate_ray(x, y, 96.0, 96.0, 0.0, 0.0);
                eval.stone().intersect(ray).is_some()
            })
            .collect();
        if met.iter().all(|&hit| hit) {
            assert_eq!(pixel.scint_poses, 5, "{i}");
            computed += 1;
        } else {
            assert_eq!(pixel.scint_poses, 0, "{i}: {met:?}");
            assert_eq!(scintillation_index_at(&image, i), None, "{i}");
            partly += u32::from(met[0]);
        }
    }
    assert!(computed > 100 && partly > 0, "{computed} {partly}");
}

/// A stone with a non-finite plane does not panic the layer, for an isotropic and an
/// anisotropic material, and every pixel stays without poses or with a swing in range.
#[test]
fn a_non_finite_plane_gives_no_impossible_swing() {
    let mut planes = StandardGemCuts::standard_round_brilliant();
    planes[0].d = f32::NAN;
    let camera = pose_camera();
    for material in [GemMaterial::diamond(), GemMaterial::sapphire()] {
        let r = request(&camera, &planes, &material, (12, 12));
        let stone = crate::color::metrics::FinishedStone::new(r.geometry, r.finishes);
        let prepared = PreparedEval::new_finished(stone, &material).expect("planes");
        let light = ImageLight::new(metric_sky(&r.environment), -camera.forward);
        let sampler = TemporalSampler::new(&camera, &prepared, [12, 12], [0, 0], [1.0, 1.0]);
        let mut buffers = SampleBuffers::new();
        for y in 0..12_u32 {
            for x in 0..12_u32 {
                let ray = sampler.centre_ray(&camera, [x, y]);
                let Some(lightness) = light
                    .sample(&prepared, ray, false, &mut buffers)
                    .and_then(|sample| sample.lightness)
                else {
                    continue;
                };
                let mut pixel = OpticalPixel::default();
                let centre = CentreReading {
                    eye: -ray.dir,
                    lightness,
                };
                sampler
                    .apply([x, y], &mut pixel, centre, &light, &mut buffers, &|| false)
                    .expect("nothing cancels it");
                assert!(
                    pixel.scint_poses == 0 || pixel.scintillation_swing().is_some(),
                    "{} pixel {x},{y}: {}",
                    material.name,
                    pixel.scint_swing
                );
            }
        }
    }
}

/// Without a white reference there is no lightness, so no pixel is computed.
#[test]
fn without_a_white_reference_no_pixel_is_computed() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let (camera, material) = (pose_camera(), GemMaterial::diamond());
    let prepared =
        PreparedEval::new(StoneGeometry::planes_only(&planes), &material).expect("planes");
    let dark = ImageLight::new(None, -camera.forward);
    let sampler = TemporalSampler::new(&camera, &prepared, [12, 12], [0, 0], [1.0, 1.0]);
    let mut buffers = SampleBuffers::new();
    let ray = sampler.centre_ray(&camera, [6, 6]);
    let sample = dark
        .sample(&prepared, ray, false, &mut buffers)
        .expect("the middle of the picture meets the stone");
    assert_eq!(sample.lightness, None);
    // A centre reading from elsewhere does not make the turned cameras read a light.
    let mut pixel = OpticalPixel::default();
    let centre = CentreReading {
        eye: -ray.dir,
        lightness: 0.5,
    };
    sampler
        .apply([6, 6], &mut pixel, centre, &dark, &mut buffers, &|| false)
        .expect("nothing cancels it");
    assert_eq!((pixel.scint_poses, pixel.scint_swing.to_bits()), (0, 0));
}

/// A one-row image whose pixels have the given `(poses, swing)`.
fn readings(pixels: &[(u8, f32)]) -> OpticalImage {
    OpticalImage {
        width: u32::try_from(pixels.len()).expect("few pixels"),
        height: 1,
        samples: 1,
        fire_computed: false,
        scint_computed: true,
        energy_computed: true,
        origin: [0, 0],
        pixels: pixels
            .iter()
            .map(|&(scint_poses, scint_swing)| OpticalPixel {
                hits: 1,
                scint_poses,
                scint_swing,
                ..OpticalPixel::default()
            })
            .collect(),
        total: OpticalPixel::default(),
    }
}

/// A pixel reads a hundred times its swing, only with five poses and a swing from 0 to 1,
/// and the image is the mean of the pixels that read.
///
/// Hand numbers: swings of 0.2 and 0.6 give indices 20 and 60, whose mean is 40; the pixels
/// of no pose, four poses, no number and 1.5 take no part.
#[test]
fn only_five_poses_and_a_swing_in_range_are_read() {
    let mut image = readings(&[
        (5, 0.2),
        (5, 0.6),
        (0, 0.0),
        (4, 0.5),
        (5, f32::NAN),
        (5, 1.5),
        (5, 0.0),
    ]);
    let near = |value: Option<f32>, want: f32| {
        let value = value.expect("a reading");
        assert!((value - want).abs() < 1.0e-4, "{value} for {want}");
    };
    near(scintillation_index_at(&image, 0), 20.0);
    near(scintillation_index_at(&image, 1), 60.0);
    for i in 2..6 {
        assert_eq!(scintillation_index_at(&image, i), None, "{i}");
    }
    assert_eq!(
        scintillation_index_at(&image, 6),
        Some(0.0),
        "a measured zero"
    );
    assert_eq!(scintillation_index_at(&image, 7), None, "no such pixel");
    // (20 + 60 + 0) / 3.
    near(image.scintillation_pct(), 26.666_666);
    image.pixels.truncate(2);
    near(image.scintillation_pct(), 40.0);
    image.scint_computed = false;
    assert_eq!(scintillation_index_at(&image, 0), None);
    assert_eq!(image.scintillation_pct(), None);
    assert_eq!(readings(&[(0, 0.0)]).scintillation_pct(), None);
}

/// The swing of five lightness values, and the bands of a picture against the whole.
///
/// Hand numbers: of 0.2, 0.3, 0.8, 0.4 and 0.5 the swing is 0.8 - 0.2 = 0.6, the index 60.
/// Fails when a band's pixels are read at other places than those of the whole picture.
#[test]
fn tile_seams_keep_global_swing() {
    let swing = swing_of([0.2, 0.3, 0.8, 0.4, 0.5].map(Some)).expect("five values");
    assert!((swing - 0.6).abs() < 1.0e-6, "{swing}");
    let image = readings(&[(5, swing)]);
    let index = scintillation_index_at(&image, 0).expect("a computed pixel");
    assert!((index - 60.0).abs() < 1.0e-4, "{index}");
    assert_eq!(
        swing_of([Some(0.2), Some(0.3), None, Some(0.4), Some(0.5)]),
        None
    );
    assert_eq!(swing_of([0.2, 0.3, f32::NAN, 0.4, 0.5].map(Some)), None);

    let planes = StandardGemCuts::standard_round_brilliant();
    let (camera, material) = (pose_camera(), GemMaterial::sapphire());
    let mut r = request(&camera, &planes, &material, (37, 29));
    r.want_fire = true;
    r.projection_size = Some([37, 29]);
    r.tile_origin = Some([0, 0]);
    let whole = evaluate_optical_image(&r, || false).unwrap();
    let style = OpticalPresentation {
        layers: [true, false, false, true],
        opacity: 0.45,
        map_mode: false,
        high_contrast: false,
        scintillation: true,
    };
    let (mut bytes, mut pixels) = (Vec::new(), Vec::new());
    for y in [0, 12, 13] {
        r.height = match y {
            0 => 12,
            12 => 1,
            _ => 16,
        };
        r.tile_origin = Some([0, y]);
        let band = evaluate_optical_image(&r, || false).unwrap();
        bytes.extend(optical_rgba(&band, style));
        pixels.extend(band.pixels);
    }
    assert_eq!(bytes, optical_rgba(&whole, style), "with alpha");
    let bits = |p: &OpticalPixel| (p.hits, p.scint_poses, p.scint_swing.to_bits());
    assert_eq!(
        pixels.iter().map(bits).collect::<Vec<_>>(),
        whole.pixels.iter().map(bits).collect::<Vec<_>>()
    );
    assert!(
        whole
            .pixels
            .iter()
            .skip(12 * 37)
            .take(2 * 37)
            .any(|p| p.scint_swing > 0.0),
        "the stone changes at the seam"
    );
}

/// The sampler takes nothing from the two modules of the single-path figures.
#[test]
fn the_file_names_no_old_path_module() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/color/metrics/image_scint.rs");
    let source = std::fs::read_to_string(path).expect("image_scint.rs");
    assert!(
        source.contains("TemporalSampler"),
        "the file of the sampler"
    );
    for needle in [concat!("class", "ify"), concat!("scintillation", "::")] {
        assert!(!source.contains(needle), "image_scint.rs names {needle:?}");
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
fn cancellation_inside_the_turned_cameras() {
    // Calls the plain evaluation makes: the threshold lies just past them, inside the
    // scintillation run.
    let plain_calls = Cell::new(0_u32);
    evaluate(false, false, None, || {
        plain_calls.set(plain_calls.get() + 1);
        false
    })
    .unwrap();
    // A non-cancelling counter pins where the checks sit: one before each of the four turned
    // cameras of every pixel whose centre ray meets the stone.
    let counted = Cell::new(0_u32);
    evaluate(false, true, Some(POSE), || {
        counted.set(counted.get() + 1);
        false
    })
    .unwrap();
    let expected_extra = u32::try_from(4 * centre_hits()).expect("a small image");
    assert!(expected_extra > 0, "the stone must produce hit pixels");
    assert_eq!(
        counted.get(),
        plain_calls.get() + expected_extra,
        "one check per turned camera"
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

/// The layer reads the map's own centre sample for the image's camera, so each pixel
/// whose centre ray meets the stone costs four chain runs, not five; with scintillation off
/// none is made.
#[test]
fn the_layer_traces_four_turned_cameras_per_centre_hit() {
    let before = TRACES.with(Cell::get);
    let off = evaluate(false, false, Some(POSE), || false).unwrap();
    assert_eq!(TRACES.with(Cell::get), before);
    assert!(off.pixels.iter().all(|p| p.scint_poses == 0));

    let on = evaluate(false, true, Some(POSE), || false).unwrap();
    let computed = on.pixels.iter().filter(|p| p.scint_poses > 0).count();
    assert!(computed > 50, "{computed}");
    assert_eq!(TRACES.with(Cell::get) - before, 4 * centre_hits());
}
