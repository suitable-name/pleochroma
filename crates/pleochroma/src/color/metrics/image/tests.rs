use super::{super::image_threaded_tests::image_bits, *};
use crate::{
    geometry::{cuts::StandardGemCuts, tool::StoneGeometry},
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, LightingPreset},
    },
};

mod model_two;

#[test]
fn the_optical_image_and_the_rock_stack_read_no_absorption() {
    use crate::color::metrics::{FinishedStone, PatternRequest, evaluate_pattern_stack_finished};

    let planes = StandardGemCuts::standard_round_brilliant();
    let camera = Camera::new(0.6, 0.45, 2.4, 42.0).expect("a fixed pose is a valid camera");
    let material = |scale: f32| {
        GemMaterial::sapphire()
            .with_body_color_bands(&[[550.0, 60.0, 0.3]], 1.0)
            .with_absorption_path_scale(scale)
    };
    let traced = |scale: f32| {
        let material = material(scale);
        let image = evaluate_optical_image(
            &OpticalImageRequest {
                camera: &camera,
                width: 30,
                height: 19,
                samples: 4,
                projection_size: None,
                tile_origin: None,
                geometry: StoneGeometry::planes_only(&planes),
                finishes: &[],
                material: &material,
                environment: LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95),
                want_fire: true,
                want_scintillation: true,
                pose: Some([0.6, 0.45, 2.4]),
            },
            || false,
        )
        .unwrap();
        let stack = evaluate_pattern_stack_finished(
            FinishedStone::new(StoneGeometry::planes_only(&planes), &[]),
            &material,
            &PatternRequest {
                grid: 8,
                ..PatternRequest::rock()
            },
            Some(1),
            &|| false,
        )
        .expect("not cancelled");
        (image_bits(&image), stack)
    };
    assert_ne!(material(0.1), material(3.0), "premise");
    let (thin_image, thin_stack) = traced(0.1);
    let (thick_image, thick_stack) = traced(3.0);
    assert_eq!(thin_image, thick_image);
    assert_eq!(thin_stack, thick_stack);
}

#[test]
fn perspective_counts_conserve_hits_and_repeat() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let camera = Camera::new(0.6, 0.45, 2.4, 42.0).expect("a fixed pose is a valid camera");
    let material = GemMaterial::diamond();
    let r = OpticalImageRequest {
        camera: &camera,
        width: 30,
        height: 19,
        samples: 4,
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
    let a = evaluate_optical_image(&r, || false).unwrap();
    let b = evaluate_optical_image(&r, || false).unwrap();
    for (a, b) in a.pixels.iter().zip(&b.pixels) {
        assert_eq!(a.classes.iter().sum::<u32>(), a.hits);
        assert_eq!(a.classes, b.classes);
        assert_eq!(a.fire_sum_deg.to_bits(), b.fire_sum_deg.to_bits());
        assert!(a.hits <= r.samples);
    }
    assert!(a.pixels.iter().any(|p| p.hits == 0));
    assert!(a.total.hits > 0);
}
#[test]
fn cancellation_and_size_refusal_are_explicit() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let camera = Camera::new(0.0, 1.0, 2.4, 42.0).expect("a fixed pose is a valid camera");
    let mut r = OpticalImageRequest {
        camera: &camera,
        width: 10,
        height: 10,
        samples: 1,
        projection_size: None,
        tile_origin: None,
        geometry: StoneGeometry::planes_only(&planes),
        finishes: &[],
        material: &material,
        environment: LightingPreset::IsoHemisphere.studio(1.0, 0.0, 0.0),
        want_fire: false,
        want_scintillation: false,
        pose: None,
    };
    assert!(matches!(
        evaluate_optical_image(&r, || true),
        Err(OpticalImageError::Cancelled)
    ));
    r.width = u32::MAX;
    assert!(matches!(
        evaluate_optical_image(&r, || false),
        Err(OpticalImageError::ResourceLimit)
    ));
}

/// A zero side and a side that alone pushes the pixel count over the limit are refused, whichever
/// side it is; a projection with a zero side is invalid input.
#[test]
fn zero_and_oversized_single_sides_are_refused() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let camera = Camera::new(0.0, 1.0, 2.4, 42.0).expect("a fixed pose is a valid camera");
    let mut r = OpticalImageRequest {
        camera: &camera,
        width: 10,
        height: 10,
        samples: 1,
        projection_size: None,
        tile_origin: None,
        geometry: StoneGeometry::planes_only(&planes),
        finishes: &[],
        material: &material,
        environment: LightingPreset::IsoHemisphere.studio(1.0, 0.0, 0.0),
        want_fire: false,
        want_scintillation: false,
        pose: None,
    };
    for (width, height) in [(0, 10), (10, 0), (0, 0)] {
        r.width = width;
        r.height = height;
        assert!(
            matches!(
                evaluate_optical_image(&r, || false),
                Err(OpticalImageError::ResourceLimit)
            ),
            "{width}x{height}"
        );
    }
    // Only the height is over the limit (10 x 200_000 pixels), then only the width.
    for (width, height) in [(10, 200_000), (200_000, 10), (1, u32::MAX)] {
        r.width = width;
        r.height = height;
        assert!(
            matches!(
                evaluate_optical_image(&r, || false),
                Err(OpticalImageError::ResourceLimit)
            ),
            "{width}x{height}"
        );
    }
    r.width = 10;
    r.height = 10;
    r.projection_size = Some([0, 10]);
    assert!(matches!(
        evaluate_optical_image(&r, || false),
        Err(OpticalImageError::InvalidInput)
    ));
}

#[test]
fn zero_dispersion_has_no_false_fire_and_optional_fire_preserves_base_counts() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let mut material = GemMaterial::diamond();
    material.dispersion = crate::optics::dispersion::DispersionModel::Cauchy {
        a: 2.42,
        b: 0.0,
        c: 0.0,
    };
    let camera = Camera::new(0.6, 1.2, 2.4, 42.0).expect("a fixed pose is a valid camera");
    let mut r = OpticalImageRequest {
        camera: &camera,
        width: 40,
        height: 31,
        samples: 4,
        projection_size: None,
        tile_origin: None,
        geometry: StoneGeometry::planes_only(&planes),
        finishes: &[],
        material: &material,
        environment: LightingPreset::IsoHemisphere.studio(1.0, 0.0, 0.0),
        want_fire: true,
        want_scintillation: false,
        pose: None,
    };
    let fire = evaluate_optical_image(&r, || false).unwrap();
    assert!(fire.total.classes[2] > 0);
    assert!(fire.pixels.iter().all(|p| p.fire_sum_deg == 0.0));
    r.want_fire = false;
    let base = evaluate_optical_image(&r, || false).unwrap();
    assert_eq!(base.total.classes, fire.total.classes);
    assert!(!base.fire_computed);
}
#[test]
fn row_tiles_match_full_projection_and_pattern_bytes_including_alpha() {
    use crate::renderer::optical_overlay::{OpticalPresentation, optical_rgba};
    let planes = StandardGemCuts::emerald_cut();
    let material = GemMaterial::diamond();
    let camera = Camera::new(0.6, 0.8, 2.4, 42.0).expect("a fixed pose is a valid camera");
    let mut r = OpticalImageRequest {
        camera: &camera,
        width: 37,
        height: 29,
        samples: 4,
        projection_size: Some([37, 29]),
        tile_origin: Some([0, 0]),
        geometry: StoneGeometry::planes_only(&planes),
        finishes: &[],
        material: &material,
        environment: LightingPreset::IsoHemisphere.studio(1.0, 0.0, 0.0),
        want_fire: true,
        want_scintillation: false,
        pose: None,
    };
    let full = evaluate_optical_image(&r, || false).unwrap();
    let style = OpticalPresentation {
        layers: [true; 4],
        opacity: 0.45,
        map_mode: false,
        high_contrast: false,
        scintillation: false,
    };
    let expected = optical_rgba(&full, style);
    let mut tiled = Vec::new();
    for y in (0..29).step_by(8) {
        r.height = 8.min(29 - y);
        r.tile_origin = Some([0, y]);
        let tile = evaluate_optical_image(&r, || false).unwrap();
        tiled.extend(optical_rgba(&tile, style));
    }
    assert_eq!(tiled, expected);
    r.tile_origin = Some([37, 0]);
    assert!(matches!(
        evaluate_optical_image(&r, || false),
        Err(OpticalImageError::InvalidInput)
    ));
}
#[test]
fn invalid_planes_and_camera_basis_are_refused_and_concave_tools_participate() {
    use crate::geometry::tool::ToolPrimitive;
    use glam::Vec3;
    let mut planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let mut camera = Camera::new(0.6, 1.2, 2.4, 42.0).expect("a fixed pose is a valid camera");
    let tools = [ToolPrimitive::cylinder(
        Vec3::new(0.0, 0.44, 0.0),
        Vec3::X,
        0.3,
        2.0,
    )];
    {
        let mut r = OpticalImageRequest {
            camera: &camera,
            width: 32,
            height: 32,
            samples: 4,
            projection_size: None,
            tile_origin: None,
            geometry: StoneGeometry::planes_only(&planes),
            finishes: &[],
            material: &material,
            environment: LightingPreset::IsoHemisphere.studio(1.0, 0.0, 0.0),
            want_fire: false,
            want_scintillation: false,
            pose: None,
        };
        let planar = evaluate_optical_image(&r, || false).unwrap();
        r.geometry.tools = &tools;
        let concave = evaluate_optical_image(&r, || false).unwrap();
        assert!(
            planar.pixels.iter().zip(concave.pixels.iter()).any(
                |(a, b)| a.classes != b.classes || a.centre.entry_facet != b.centre.entry_facet
            )
        );
    }
    planes[0].d = f32::NAN;
    let r = OpticalImageRequest {
        camera: &camera,
        width: 3,
        height: 3,
        samples: 1,
        projection_size: None,
        tile_origin: None,
        geometry: StoneGeometry::planes_only(&planes),
        finishes: &[],
        material: &material,
        environment: LightingPreset::IsoHemisphere.studio(1.0, 0.0, 0.0),
        want_fire: false,
        want_scintillation: false,
        pose: None,
    };
    assert!(matches!(
        evaluate_optical_image(&r, || false),
        Err(OpticalImageError::InvalidInput)
    ));
    planes[0].d = -1.0;
    camera.right = camera.forward;
    let r = OpticalImageRequest {
        camera: &camera,
        width: 3,
        height: 3,
        samples: 1,
        projection_size: None,
        tile_origin: None,
        geometry: StoneGeometry::planes_only(&planes),
        finishes: &[],
        material: &material,
        environment: LightingPreset::IsoHemisphere.studio(1.0, 0.0, 0.0),
        want_fire: false,
        want_scintillation: false,
        pose: None,
    };
    assert!(matches!(
        evaluate_optical_image(&r, || false),
        Err(OpticalImageError::InvalidInput)
    ));
}

/// The overlay's pixel `x` is the beauty pixel `x`: the renderer (and its un-jittered guide
/// pass) centres pixel `x` at screen coordinate `x`, so the overlay's centre sample must
/// hit exactly the facet the guide ray of the same pixel hits, or every class edge lands
/// half a pixel off the picture.
#[test]
fn centre_samples_hit_the_same_facet_as_the_beauty_guide_pass() {
    use crate::optics::raytracer::{build_plane_soa, intersect_stone::intersect_stone_soa};
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let camera = Camera::new(0.6, 0.45, 2.4, 42.0).expect("a fixed pose is a valid camera");
    let (width, height) = (48u32, 36u32);
    let r = OpticalImageRequest {
        camera: &camera,
        width,
        height,
        samples: 1,
        projection_size: None,
        tile_origin: None,
        geometry: StoneGeometry::planes_only(&planes),
        finishes: &[],
        material: &material,
        environment: LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95),
        want_fire: false,
        want_scintillation: false,
        pose: None,
    };
    let image = evaluate_optical_image(&r, || false).unwrap();
    let soa = build_plane_soa(&planes);
    let mut covered = 0;
    for y in 0..height {
        for x in 0..width {
            let ray =
                camera.generate_ray(x as f32, y as f32, width as f32, height as f32, 0.0, 0.0);
            let guide = intersect_stone_soa(
                ray,
                &soa,
                soa.len(),
                crate::geometry::tool::PreparedTools::none(),
            )
            .map(|h| h.facet_idx);
            let pixel = &image.pixels[(y * width + x) as usize];
            assert_eq!(pixel.centre.entry_facet, guide, "pixel {x},{y}");
            covered += usize::from(guide.is_some());
        }
    }
    assert!(
        covered > 100,
        "the stone must cover part of the frame: {covered}"
    );
}

/// The scintillation layer of the image and the Scintillation of the figures are one
/// formula. The image looks straight down from 100 units with a frame that lays its pixel
/// centres on the cells of the figure's grid, so both rock the same spots.
///
/// The two differ by the perspective of the image, about one part in a hundred of the frame
/// at the edge of the stone, so 2 points of sampling tolerance are allowed. Fails when the
/// layer counts flips of a lit test, mixes in a spatial term or reads another light.
#[test]
fn the_map_and_the_card_use_one_scintillation_formula() {
    use crate::{
        color::metrics::{
            FinishedStone, Head, MetricsWanted, STANDARD_HEAD_DEG, Sky, evaluate_pose_figures,
            ledger::{test_stones::library, trace_pose_ledger},
            prepared::PreparedEval,
        },
        optics::raytracer::camera::FACE_UP_PITCH,
    };
    const GRID: u16 = 48;
    let Some(planes) = library(pleochroma_vault::test_designs::TestDesign::RoundTrichecker12)
    else {
        return;
    };
    let material = GemMaterial::diamond();
    let environment = LightingPreset::IsoHemisphere
        .studio(1.0, 0.85, 0.95)
        .with_head_shadow(STANDARD_HEAD_DEG);
    let stone = || FinishedStone::new(StoneGeometry::planes_only(&planes), &[]);
    let card = evaluate_pose_figures(
        stone(),
        &material,
        (0.0, FACE_UP_PITCH),
        GRID,
        &Sky::standard(),
        Head::soft(STANDARD_HEAD_DEG),
        MetricsWanted::ALL,
    )
    .fire_and_scintillation
    .value
    .and_then(|figures| figures.scintillation_pct)
    .expect("the card measures a Scintillation");
    let eval = PreparedEval::new_finished(stone(), &material).expect("planes");
    let half = trace_pose_ledger(&eval, 0.0, FACE_UP_PITCH, GRID, None, false)
        .expect("a solid")
        .half;
    let distance = 100.0;
    let pixel = 1.0 / f32::from(GRID);
    let mut camera =
        Camera::new(0.0, FACE_UP_PITCH, distance, 42.0).expect("a fixed pose is a valid camera");
    camera.fov_tan = half / distance;
    let camera = camera.with_pan([-pixel, pixel]);
    let r = OpticalImageRequest {
        camera: &camera,
        width: u32::from(GRID),
        height: u32::from(GRID),
        samples: 1,
        projection_size: None,
        tile_origin: None,
        geometry: StoneGeometry::planes_only(&planes),
        finishes: &[],
        material: &material,
        environment,
        want_fire: false,
        want_scintillation: true,
        pose: Some([0.0, FACE_UP_PITCH, distance]),
    };
    let map = evaluate_optical_image(&r, || false)
        .unwrap()
        .scintillation_pct()
        .expect("the image computes pixels");
    assert!(card > 5.0, "the stone scintillates: {card}");
    assert!((map - card).abs() < 2.0, "image {map}, card {card}");
}

/// A sample of an anisotropic stone has one class for the light of both rays, so the classes
/// add up to the hits for every stone, and its scintillation layer reads five poses.
#[test]
fn an_anisotropic_stone_has_one_class_per_hit_and_an_isotropic_one_too() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let camera = Camera::new(0.6, 0.45, 2.4, 42.0).expect("a fixed pose is a valid camera");
    let run = |material: &GemMaterial, scintillation: bool| {
        let r = OpticalImageRequest {
            camera: &camera,
            width: 24,
            height: 24,
            samples: 2,
            projection_size: None,
            tile_origin: None,
            geometry: StoneGeometry::planes_only(&planes),
            finishes: &[],
            material,
            environment: LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95),
            want_fire: true,
            want_scintillation: scintillation,
            pose: scintillation.then_some([0.6, 0.45, 2.4]),
        };
        evaluate_optical_image(&r, || false).unwrap()
    };

    let isotropic = run(&GemMaterial::diamond(), false);
    for p in &isotropic.pixels {
        assert_eq!(p.classes.iter().sum::<u32>(), p.hits);
    }

    let sapphire = run(&GemMaterial::sapphire(), false);
    let mut hit_pixels = 0;
    for p in sapphire.pixels.iter().filter(|p| p.hits > 0) {
        hit_pixels += 1;
        assert_eq!(
            p.classes.iter().sum::<u32>(),
            p.hits,
            "one class per sample"
        );
        assert!(p.hits <= 2, "coverage stays out of the camera rays");
        let share: f32 = p.fractions().iter().sum();
        assert!((share - 1.0).abs() < 1e-5, "the shares add up: {share}");
    }
    assert!(hit_pixels > 0);
    assert_eq!(
        sapphire.total.classes.iter().sum::<u32>(),
        sapphire.total.hits
    );

    // Both rays of a pixel make one lightness per camera: five poses, not ten.
    let rocked = run(&GemMaterial::sapphire(), true);
    let computed: Vec<_> = rocked.pixels.iter().filter(|p| p.scint_poses > 0).collect();
    assert!(!computed.is_empty());
    for p in computed {
        assert_eq!(p.scint_poses, 5);
        assert!((0.0..=1.0).contains(&p.scint_swing), "{}", p.scint_swing);
    }
}

/// The diagnostic image follows the request's finishes: an empty list and an all-polished list
/// are the polished image, bit for bit; a frosted list moves the counts and repeats exactly.
#[test]
fn the_image_follows_the_request_finishes() {
    use crate::optics::raytracer::FacetFinish;
    let planes = StandardGemCuts::standard_round_brilliant();
    let camera = Camera::new(0.6, 0.45, 2.4, 42.0).expect("a fixed pose is a valid camera");
    let material = GemMaterial::diamond();
    let run = |finishes: &[FacetFinish]| {
        let r = OpticalImageRequest {
            camera: &camera,
            width: 24,
            height: 24,
            samples: 2,
            projection_size: None,
            tile_origin: None,
            geometry: StoneGeometry::planes_only(&planes),
            finishes,
            material: &material,
            environment: LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95),
            want_fire: true,
            want_scintillation: true,
            pose: Some([0.6, 0.45, 2.4]),
        };
        evaluate_optical_image(&r, || false).unwrap()
    };
    let polished = run(&[]);
    let all_polished = run(&vec![FacetFinish::Polished; planes.len()]);
    assert_eq!(image_bits(&polished), image_bits(&all_polished));

    let everything = vec![FacetFinish::Frosted; planes.len()];
    let frosted = run(&everything);
    let again = run(&everything);
    assert_ne!(image_bits(&polished), image_bits(&frosted));
    assert_eq!(image_bits(&frosted), image_bits(&again));
    assert_eq!(
        polished.total.hits, frosted.total.hits,
        "coverage is geometry, not finish"
    );
}
