use super::*;
use crate::{
    geometry::{cuts::StandardGemCuts, tool::StoneGeometry},
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, LightingPreset},
    },
};
#[test]
fn perspective_counts_conserve_hits_and_repeat() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let camera = Camera::new(0.6, 0.45, 2.4, 42.0);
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
    let camera = Camera::new(0.0, 1.0, 2.4, 42.0);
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
    let camera = Camera::new(0.0, 1.0, 2.4, 42.0);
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

/// The perspective path and the pair path read the same entry: a stone with a non-finite plane
/// classifies every camera ray to the same kind with and without the diagnostic detail (a
/// non-finite entry is `Invalid` for both modes, never a miss in one and a trace in the other).
#[test]
fn a_non_finite_plane_is_classified_alike_with_and_without_detail() {
    use super::super::classify::classify_ray_pair;
    let mut planes = StandardGemCuts::standard_round_brilliant();
    planes[0].d = f32::NAN;
    let material = GemMaterial::sapphire();
    let camera = Camera::new(0.6, 1.2, 2.4, 42.0);
    let prepared = PreparedEval::new(
        StoneGeometry::planes_only(&planes),
        &material,
        LightingPreset::IsoHemisphere.studio(1.0, 0.0, 0.0),
    )
    .expect("planes");
    let ctx = ApertureSampleContext {
        stone: prepared.stone(),
        nd: prepared.nd,
        n_f: prepared.n_f,
        n_c: prepared.n_c,
        cam_forward: camera.forward,
        cam_right: camera.right,
        cam_up: camera.up,
        fan: prepared.fan,
        lighting: &prepared.lighting,
        want_fire: false,
    };
    for gy in 0..16 {
        for gx in 0..16 {
            let ray = camera.generate_ray(gx as f32, gy as f32, 16.0, 16.0, 0.0, 0.0);
            let observer = -ray.dir;
            let plain = classify_ray_pair(&ctx, ray, observer);
            let mut detail = RayDetail::default();
            let detailed = classify_ray_pair_detailed(&ctx, ray, observer, Some(&mut detail));
            assert_eq!(plain.is_some(), detailed.is_some(), "pixel {gx},{gy}");
            if let (Some(plain), Some(detailed)) = (plain, detailed) {
                for (a, b) in plain.iter().zip(&detailed) {
                    assert_eq!(
                        std::mem::discriminant(a),
                        std::mem::discriminant(b),
                        "pixel {gx},{gy}"
                    );
                }
            }
        }
    }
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
    let camera = Camera::new(0.6, 1.2, 2.4, 42.0);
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
    let camera = Camera::new(0.6, 0.8, 2.4, 42.0);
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
    let mut camera = Camera::new(0.6, 1.2, 2.4, 42.0);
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
    let camera = Camera::new(0.6, 0.45, 2.4, 42.0);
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
            let guide = intersect_stone_soa(ray, &soa, soa.len(), &[]).map(|h| h.facet_idx);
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

/// The beauty render centres the head-shadow cone on each pixel's own eye direction. Away
/// from the image centre that differs from the camera axis by more than the cone, so a
/// classifier fixed to the axis scores rim pixels the wrong way round.
#[test]
fn perspective_rays_use_their_own_eye_direction_for_the_observer_cone() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let camera = Camera::new(0.0, 1.2, 2.4, 42.0);
    let environment = LightingPreset::LightTent
        .studio(1.0, 0.85, 0.95)
        .with_head_shadow(30.0);
    let (width, height) = (41u32, 41u32);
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
        environment,
        want_fire: false,
        want_scintillation: false,
        pose: None,
    };
    let image = evaluate_optical_image(&r, || false).unwrap();
    let prepared =
        PreparedEval::new(StoneGeometry::planes_only(&planes), &material, environment).unwrap();
    let ctx = ApertureSampleContext {
        stone: prepared.stone(),
        nd: prepared.nd,
        n_f: prepared.n_f,
        n_c: prepared.n_c,
        cam_forward: camera.forward,
        cam_right: camera.right,
        cam_up: camera.up,
        fan: prepared.fan,
        lighting: &prepared.lighting,
        want_fire: false,
    };
    let bucket = |class: &Option<RayClassification>| match class {
        Some(RayClassification::Extinct { .. }) => 1,
        Some(RayClassification::Returned(_)) => 2,
        _ => 0,
    };
    let mut moved = 0;
    for y in 0..height {
        for x in 0..width {
            let ray =
                camera.generate_ray(x as f32, y as f32, width as f32, height as f32, 0.0, 0.0);
            let own = classify_ray(&ctx, ray, -ray.dir, None);
            let axis = classify_ray(&ctx, ray, -camera.forward, None);
            let pixel = &image.pixels[(y * width + x) as usize];
            // The image path is the per-pixel eye direction, bucket for bucket.
            assert_eq!(
                pixel.classes[1],
                u32::from(bucket(&own) == 1),
                "pixel {x},{y}"
            );
            assert_eq!(
                pixel.classes[2],
                u32::from(bucket(&own) == 2),
                "pixel {x},{y}"
            );
            moved +=
                usize::from(bucket(&own) != bucket(&axis) && bucket(&own) * bucket(&axis) != 0);
        }
    }
    assert!(
        moved > 0,
        "no pixel changed between extinction and brilliance when the cone followed the eye"
    );
}

/// Diagnostic print of the per-pixel Fire distribution (50th and 95th percentile and maximum of
/// `fire_deg()`) for a high- and a low-dispersion stone at one pose, to inform
/// `FIRE_RANGE_DEG`. Run with `--nocapture`.
#[test]
#[ignore = "diagnostic print for FIRE_RANGE_DEG; run with --ignored --nocapture"]
fn fire_distribution_for_the_range_choice() {
    use crate::renderer::optical_overlay::FIRE_RANGE_DEG;
    let planes = StandardGemCuts::standard_round_brilliant();
    let camera = Camera::new(0.0, 1.2, 2.4, 42.0);
    let quartz = GemMaterial::all_materials()
        .into_iter()
        .find(|m| m.name == "Quartz")
        .expect("the built-in table has Quartz");
    for material in [GemMaterial::diamond(), quartz] {
        let r = OpticalImageRequest {
            camera: &camera,
            width: 48,
            height: 48,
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
        let image = evaluate_optical_image(&r, || false).unwrap();
        let mut fire: Vec<f32> = image
            .pixels
            .iter()
            .filter(|p| p.hits > 0)
            .map(OpticalPixel::fire_deg)
            .collect();
        assert!(!fire.is_empty() && fire.iter().all(|f| f.is_finite() && *f >= 0.0));
        fire.sort_by(f32::total_cmp);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "q is in [0, 1], so the rounded index is in [0, fire.len() - 1]"
        )]
        let percentile = |q: f32| fire[((fire.len() - 1) as f32 * q).round() as usize];
        let saturated = fire.iter().filter(|f| **f >= FIRE_RANGE_DEG).count();
        println!(
            "{}: {} hit pixels, fire_deg p50 {:.4}, p95 {:.4}, max {:.4}; {} at or above FIRE_RANGE_DEG {}",
            material.name,
            fire.len(),
            percentile(0.5),
            percentile(0.95),
            fire[fire.len() - 1],
            saturated,
            FIRE_RANGE_DEG
        );
    }
}

/// The image path traces both eigenmodes of a ray for an anisotropic stone: each hit ray counts
/// its two modes in the class counts (`modes == 2`, shares out of `hits * 2`), the isotropic path
/// keeps its integer counts (`modes == 0`, classes sum to hits) and nothing about coverage moves.
#[test]
fn an_anisotropic_stone_counts_both_eigenmodes_and_an_isotropic_one_does_not() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let camera = Camera::new(0.6, 0.45, 2.4, 42.0);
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
    assert_eq!(isotropic.total.modes, 0);
    for p in &isotropic.pixels {
        assert_eq!(p.modes, 0);
        assert_eq!(p.classes.iter().sum::<u32>(), p.hits);
    }

    let sapphire = run(&GemMaterial::sapphire(), false);
    assert_eq!(sapphire.total.modes, 2);
    let mut hit_pixels = 0;
    for p in sapphire.pixels.iter().filter(|p| p.hits > 0) {
        hit_pixels += 1;
        assert_eq!(p.modes, 2);
        assert_eq!(
            p.classes.iter().sum::<u32>(),
            p.hits * 2,
            "every mode counts once"
        );
        assert!(p.hits <= 2, "coverage stays out of the camera rays");
        let share: f32 = p.fractions().iter().sum();
        assert!((share - 1.0).abs() < 1e-5, "the shares add up: {share}");
    }
    assert!(hit_pixels > 0);
    assert_eq!(
        sapphire.total.classes.iter().sum::<u32>(),
        sapphire.total.hits * 2
    );

    // Both modes also run through the temporal term: ten mode-poses.
    let flicker = run(&GemMaterial::sapphire(), true);
    let computed: Vec<_> = flicker
        .pixels
        .iter()
        .filter(|p| p.scint_poses > 0)
        .collect();
    assert!(!computed.is_empty());
    for p in computed {
        assert_eq!(p.scint_poses, 10);
        assert!(p.scint_returned <= 10);
        // A pose with both modes returned counts twice in the returned modes.
        assert!(p.scint_both <= 5 && 2 * p.scint_both <= p.scint_returned);
    }
    // The variance of the pose weights never passes the five-pose ceiling.
    for i in 0..flicker.pixels.len() {
        if let Some(v) = flicker.temporal_variance(i) {
            assert!((0.0..=0.24 + 1e-6).contains(&v), "{v}");
        }
    }
}

/// The diagnostic image follows the request's finishes: an empty list and an all-polished list
/// are the polished image, bit for bit; a frosted list moves the counts and repeats exactly.
#[test]
fn the_image_follows_the_request_finishes() {
    use crate::optics::raytracer::FacetFinish;
    let planes = StandardGemCuts::standard_round_brilliant();
    let camera = Camera::new(0.6, 0.45, 2.4, 42.0);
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

/// One bench-shaped pass (the `diagnostic_image` bench's request, at test size) on `planes`.
fn bench_shaped_pass(
    planes: &[crate::geometry::GpuFacetPlane],
    (width, height): (u32, u32),
    samples: u32,
    want_fire: bool,
    want_scintillation: bool,
    threads: usize,
) -> OpticalImage {
    let material = GemMaterial::diamond();
    let pose = [0.60_f32, 0.45, 2.4];
    let camera = Camera::new(pose[0], pose[1], pose[2], 42.0);
    let r = OpticalImageRequest {
        camera: &camera,
        width,
        height,
        samples,
        projection_size: Some([1920, 1080]),
        tile_origin: None,
        geometry: StoneGeometry::planes_only(planes),
        finishes: &[],
        material: &material,
        environment: LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95),
        want_fire,
        want_scintillation,
        pose: Some(pose),
    };
    evaluate_optical_image_threaded(&r, threads, || false).expect("the pass must complete")
}

/// Every field of the image, floats as bits, so equality is exact.
fn image_bits(image: &OpticalImage) -> String {
    format!(
        "{image:?} fire_sum={:#x}",
        image.total.fire_sum_deg.to_bits()
    )
}

#[test]
fn threaded_images_equal_the_serial_loop_for_every_bench_pass_kind() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let pose = [0.60_f32, 0.45, 2.4];
    let camera = Camera::new(pose[0], pose[1], pose[2], 42.0);
    // (size, samples, fire, scintillation): the draft, the refinement, and the refinement
    // with Fire, with scintillation and with every channel, as the bench runs them.
    let kinds = [
        ((32, 18), 1, false, false),
        ((80, 45), 4, false, false),
        ((80, 45), 4, true, false),
        ((80, 45), 4, false, true),
        ((80, 45), 4, true, true),
        ((48, 36), 4, true, true),
    ];
    for ((width, height), samples, want_fire, want_scintillation) in kinds {
        // The plain serial entry point is the reference.
        let r = OpticalImageRequest {
            camera: &camera,
            width,
            height,
            samples,
            projection_size: Some([1920, 1080]),
            tile_origin: None,
            geometry: StoneGeometry::planes_only(&planes),
            finishes: &[],
            material: &material,
            environment: LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95),
            want_fire,
            want_scintillation,
            pose: Some(pose),
        };
        let serial = evaluate_optical_image(&r, || false).unwrap();
        assert!(serial.total.hits > 0);
        let expected = image_bits(&serial);
        // 1 is the serial path of the threaded entry point; 3 splits the rows unevenly; 64
        // exceeds the row count.
        for threads in [1, 3, 64] {
            let threaded = bench_shaped_pass(
                &planes,
                (width, height),
                samples,
                want_fire,
                want_scintillation,
                threads,
            );
            assert_eq!(
                image_bits(&threaded),
                expected,
                "{width}x{height} samples={samples} fire={want_fire} \
                 scint={want_scintillation} threads={threads}"
            );
        }
    }
}

#[test]
fn threaded_tiles_and_emerald_cut_equal_the_serial_loop() {
    let planes = StandardGemCuts::emerald_cut();
    let material = GemMaterial::diamond();
    let camera = Camera::new(0.6, 0.8, 2.4, 42.0);
    let r = OpticalImageRequest {
        camera: &camera,
        width: 37,
        height: 29,
        samples: 4,
        projection_size: Some([64, 64]),
        tile_origin: Some([5, 11]),
        geometry: StoneGeometry::planes_only(&planes),
        finishes: &[],
        material: &material,
        environment: LightingPreset::IsoHemisphere.studio(1.0, 0.0, 0.0),
        want_fire: true,
        want_scintillation: true,
        pose: Some([0.6, 0.8, 2.4]),
    };
    let serial = image_bits(&evaluate_optical_image(&r, || false).unwrap());
    for threads in [2, 5, 29, 100] {
        let threaded = evaluate_optical_image_threaded(&r, threads, || false).unwrap();
        assert_eq!(image_bits(&threaded), serial, "threads={threads}");
    }
}

#[test]
fn threaded_pass_reports_cancellation_and_refusals_like_the_serial_one() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let camera = Camera::new(0.0, 1.0, 2.4, 42.0);
    let mut r = OpticalImageRequest {
        camera: &camera,
        width: 40,
        height: 30,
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
    assert!(matches!(
        evaluate_optical_image_threaded(&r, 4, || true),
        Err(OpticalImageError::Cancelled)
    ));
    // A cancel that arrives mid-image stops every worker well before the image is done.
    let calls = AtomicUsize::new(0);
    let result =
        evaluate_optical_image_threaded(&r, 4, || calls.fetch_add(1, Ordering::Relaxed) > 50);
    assert!(matches!(result, Err(OpticalImageError::Cancelled)));
    assert!(
        calls.load(Ordering::Relaxed) < 40 * 30 * 4 / 2,
        "workers kept tracing after the cancel"
    );
    r.width = u32::MAX;
    assert!(matches!(
        evaluate_optical_image_threaded(&r, 4, || false),
        Err(OpticalImageError::ResourceLimit)
    ));
}
