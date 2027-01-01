//! `PreparedMaterial` / `trace_spectral_ray_prepared`: the zone kernels are built once per frame,
//! and the radiance is bit-identical to the unprepared entry point (which prepares per call).

use super::{
    super::{
        environment::LightingPreset, intersect::build_plane_soa, surface::SurfaceScene,
        zoned::KERNEL_BUILDS,
    },
    PreparedMaterial, TraceRay, TraceRequest,
    test_support::{bits, ray_for, seeded},
    trace_spectral_ray_prepared, trace_spectral_ray_with_finish_soa_geom_surface,
};
use crate::{
    geometry::{cuts::StandardGemCuts, tool::StoneGeometry},
    optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::Camera,
        zoning::{Zone, ZoneAbsorption, ZoneShape, ZonedAbsorption},
    },
    renderer::{cpu_frame::trace_pixels_interleaved, frame_scene::FrameScene},
};
use glam::{DVec3, Vec3};

/// Model-to-millimetre scale of every test material (zones are in millimetres).
const PATH_SCALE: f32 = 3.0;

/// First seed of this file's sample sequence.
const SEED_BASE: u32 = 52_000;

fn band_zone(center_nm: f32, width_nm: f32, peak_per_mm: f32) -> ZoneAbsorption {
    ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(vec![AbsorptionBand::new(
        center_nm,
        width_nm,
        peak_per_mm,
    )]))
}

/// A base zone plus one colored zone per `shapes` entry.
fn zoning_of(shapes: Vec<ZoneShape>) -> ZonedAbsorption {
    let mut zoning = ZonedAbsorption::new(band_zone(520.0, 60.0, 0.4));
    for (i, shape) in shapes.into_iter().enumerate() {
        zoning.zones.push(Zone {
            shape,
            absorption: band_zone((-40.0_f32).mul_add(i as f32, 620.0), 50.0, 0.9),
        });
    }
    zoning
}

fn half_space() -> ZoneShape {
    ZoneShape::HalfSpace {
        normal: DVec3::X,
        offset: 0.0,
    }
}

/// A closed, consistently wound cube shell of half-width `half` mm centred on the origin.
fn cube_shell(half: f64) -> ZoneShape {
    let h = half;
    ZoneShape::MeshShell {
        vertices: vec![
            [-h, -h, -h],
            [h, -h, -h],
            [h, h, -h],
            [-h, h, -h],
            [-h, -h, h],
            [h, -h, h],
            [h, h, h],
            [-h, h, h],
        ],
        triangles: vec![
            [0, 3, 2],
            [0, 2, 1],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 5],
            [0, 5, 4],
            [3, 7, 6],
            [3, 6, 2],
            [0, 4, 7],
            [0, 7, 3],
            [1, 2, 6],
            [1, 6, 5],
        ],
    }
}

/// A cubic probe stone with the given zoning installed.
fn zoned_probe(zoning: ZonedAbsorption) -> GemMaterial {
    GemMaterial::new_custom("zoned probe", 1.76, 0.0, 0.0, [0.0, 0.0, 0.0])
        .with_zoning(zoning)
        .with_absorption_path_scale(PATH_SCALE)
}

/// How many `PreparedZoneKernels` this thread built while `work` ran.
///
/// The counter is per thread, so `work` must trace on the calling thread. Every call in this
/// file does: `trace_spectral_ray_prepared` is a plain call, and `trace_pixels_interleaved` loops
/// over its pixels and samples on the thread that calls it (a build on another thread would not be
/// counted).
fn kernel_builds_during(work: impl FnOnce()) -> usize {
    let before = KERNEL_BUILDS.with(std::cell::Cell::get);
    work();
    KERNEL_BUILDS.with(std::cell::Cell::get) - before
}

/// 64 `(seed, hero_rand)` pairs on a brilliant: the prepared entry point and the unprepared one
/// agree to the bit, per component, and the prepared loop builds no kernel at all.
fn assert_prepared_is_bit_identical(material: &GemMaterial, label: &str) {
    let planes = StandardGemCuts::standard_round_brilliant();
    let plane_soa = build_plane_soa(&planes);
    let geom = StoneGeometry::planes_only(&planes);
    let environment = LightingPreset::RingLights.studio(1.0, 0.85, 0.95);
    let fluorescence = Fluorescence::none();
    let prepared = PreparedMaterial::new(material);
    let mut lit = 0;
    for i in 0..64 {
        let (seed, hero) = seeded(SEED_BASE, i);
        let mut with_prepared = Vec3::ZERO;
        let request = TraceRequest {
            ray: TraceRay {
                initial_ray: ray_for(i),
                max_bounces: 12,
                environment,
                rng_seed: seed,
                hero_rand: hero,
            },
            geom,
            plane_soa: &plane_soa,
            prepared_tools: crate::geometry::tool::PreparedTools::none(),
            facet_finishes: &[],
            fluorescence,
            studio_lights: None,
        };
        let builds = kernel_builds_during(|| {
            with_prepared =
                trace_spectral_ray_prepared(request, &prepared, None, SurfaceScene::IDEAL);
        });
        assert_eq!(builds, 0, "{label}: sample {i} rebuilt the zone kernels");
        let unprepared = trace_spectral_ray_with_finish_soa_geom_surface(
            request,
            material,
            None,
            SurfaceScene::IDEAL,
        );
        assert_eq!(bits(with_prepared), bits(unprepared), "{label}: sample {i}");
        lit += usize::from(with_prepared.max_element() > 0.0);
    }
    assert!(lit > 0, "{label}: no sample returned any light");
}

#[test]
fn prepared_matches_unprepared_for_analytic_zones() {
    let material = zoned_probe(zoning_of(vec![half_space()]));
    assert_prepared_is_bit_identical(&material, "analytic zones");
}

#[test]
fn prepared_matches_unprepared_for_a_mesh_shell_zone() {
    let material = zoned_probe(zoning_of(vec![cube_shell(1.2)]));
    assert_prepared_is_bit_identical(&material, "mesh shell");
}

#[test]
fn prepared_matches_unprepared_on_a_biaxial_host() {
    let host = GemMaterial::by_name("Tanzanite").expect("built-in material");
    assert!(host.biaxial_indicatrix(550.0).is_some(), "a biaxial host");
    let material = host
        .with_zoning(zoning_of(vec![half_space()]))
        .with_absorption_path_scale(PATH_SCALE);
    assert_prepared_is_bit_identical(&material, "biaxial host");
}

#[test]
fn prepared_matches_unprepared_for_empty_zones() {
    let material = zoned_probe(zoning_of(Vec::new()));
    assert_prepared_is_bit_identical(&material, "empty zones");
}

/// A 4x4 frame at 4 spp is 64 traced samples; a mesh-shell material builds its kernels once.
#[test]
fn a_frame_builds_the_mesh_shell_kernels_once() {
    let material = zoned_probe(zoning_of(vec![cube_shell(1.2)]));
    let builds = frame_kernel_builds(&material);
    assert_eq!(builds, 1, "one build per frame, not one per sample");
}

#[test]
fn a_frame_of_an_unzoned_material_builds_no_kernel() {
    let material = GemMaterial::new_custom("plain probe", 1.76, 0.0, 0.0, [0.0, 0.0, 0.0]);
    assert_eq!(frame_kernel_builds(&material), 0);
}

/// The bits of 16 traced samples of `material` on a brilliant, with `fluorescence`.
fn sample_bits(material: &GemMaterial, fluorescence: &Fluorescence) -> Vec<[u32; 3]> {
    let planes = StandardGemCuts::standard_round_brilliant();
    let plane_soa = build_plane_soa(&planes);
    let geom = StoneGeometry::planes_only(&planes);
    let environment = LightingPreset::RingLights.studio(1.0, 0.85, 0.95);
    (0..16)
        .map(|i| {
            let (seed, hero) = seeded(SEED_BASE, i);
            bits(trace_spectral_ray_with_finish_soa_geom_surface(
                TraceRequest {
                    fluorescence,
                    studio_lights: None,
                    ..TraceRequest::new(
                        TraceRay {
                            initial_ray: ray_for(i),
                            max_bounces: 12,
                            environment,
                            rng_seed: seed,
                            hero_rand: hero,
                        },
                        geom,
                        &plane_soa,
                        crate::geometry::tool::PreparedTools::none(),
                        &[],
                    )
                },
                material,
                None,
                SurfaceScene::IDEAL,
            ))
        })
        .collect()
}

/// Preparation refuses what the trace would otherwise drop silently: a zoning
/// installed without the installers' validation (a mesh zone with a triangle index outside its
/// vertex list) is refused by [`PreparedMaterial::try_new`] and by `validate_for_transport`,
/// naming the zone and the problem. The same stone without the zoning prepares and traces.
#[test]
fn an_invalid_zoning_is_refused_at_preparation() {
    use super::PreparedMaterialError;
    use crate::optics::zoning::{MeshProblem, ZoningError};
    // `with_zoning` makes the material per-millimetre, which preparation checks before the
    // zones; the zoning itself skips the installers' validation.
    let invalid = GemMaterial::new_custom("zoned probe", 1.76, 0.0, 0.0, [0.0, 0.0, 0.0])
        .with_zoning(invalid_zoning())
        .with_absorption_path_scale(PATH_SCALE);
    assert!(matches!(
        PreparedMaterial::try_new(&invalid),
        Err(PreparedMaterialError::Zoning(ZoningError::BadMesh {
            zone: 1,
            problem: MeshProblem::IndexOutOfRange
        }))
    ));
    assert!(PreparedMaterial::validate_for_transport(&invalid).is_err());
    let mut plain = invalid;
    plain.zoning = None;
    assert!(PreparedMaterial::try_new(&plain).is_ok());
    assert!(
        sample_bits(&plain, Fluorescence::none())
            .iter()
            .any(|b| b.iter().any(|&v| f32::from_bits(v) > 0.0))
    );
}

/// A zoned material whose absorption is not per millimetre is refused
/// with `ZonedPathScale` (the zones are in millimetres), instead of being scaled wrongly or
/// dropped. The zoning removed, the same material prepares.
#[test]
fn a_zoned_material_that_is_not_per_millimetre_is_refused_at_preparation() {
    use super::PreparedMaterialError;
    let none = Fluorescence::none();
    let per_mm = zoned_probe(zoning_of(vec![half_space()]));
    let mut per_mm_unzoned = per_mm.clone();
    per_mm_unzoned.zoning = None;
    assert_ne!(
        sample_bits(&per_mm, none),
        sample_bits(&per_mm_unzoned, none),
        "test premise: enabled zones change the trace"
    );
    let zoned = per_mm.with_absorption_unit(crate::optics::materials::AbsorptionUnit::ModelUnit);
    assert!(
        zoned.zoning.is_some(),
        "test premise: the zoning stays installed"
    );
    assert!(matches!(
        PreparedMaterial::try_new(&zoned),
        Err(PreparedMaterialError::ZonedPathScale)
    ));
    let mut plain = zoned;
    plain.zoning = None;
    assert!(PreparedMaterial::try_new(&plain).is_ok());
}

/// A zoned material with emitters traces without fluorescence in every build (the vertex
/// sampler assumes a homogeneous medium): the result is the one of the same zoned stone without
/// emitters.
#[test]
fn a_zoned_material_traces_without_fluorescence_even_with_emitters() {
    let material = zoned_probe(zoning_of(vec![half_space()]));
    let emitting = emitters();
    assert!(!emitting.is_empty(), "test premise: emitters are set");
    assert_eq!(
        sample_bits(&material, &emitting),
        sample_bits(&material, Fluorescence::none())
    );
}

/// One blue-excited, orange-emitting emitter.
fn emitters() -> Fluorescence {
    use crate::optics::fluorescence::{EmissionBand, FluorescentEmitter};
    Fluorescence::new(vec![FluorescentEmitter {
        excitation: vec![AbsorptionBand::new(450.0, 40.0, 0.5)],
        emission: vec![EmissionBand::new(620.0, 20.0, 1.0)],
        quantum_yield: 0.8,
    }])
}

/// The invalid zoning of `an_invalid_zoning_is_refused_at_preparation`: a mesh zone with a
/// triangle index outside its vertex list.
fn invalid_zoning() -> ZonedAbsorption {
    let mut zoning = zoning_of(vec![cube_shell(1.2)]);
    if let ZoneShape::MeshShell { triangles, .. } = &mut zoning.zones[0].shape {
        triangles.push([0, 1, 99]);
    }
    assert!(
        zoning.validate().is_err(),
        "test premise: the zoning is invalid"
    );
    zoning
}

/// Fluorescence follows the zoning. The stone without the
/// zoning field fluoresces; an invalid zoning is refused at preparation (no stone is traced
/// that drops it); a zoning in effect still traces without fluorescence.
#[test]
fn an_invalid_zoning_is_refused_and_a_valid_one_keeps_fluorescence_off() {
    let emitting = emitters();
    let mut base = zoned_probe(zoning_of(vec![half_space()]));
    base.zoning = None;
    let mut invalid = base.clone();
    invalid.zoning = Some(invalid_zoning());
    let with_emitters = sample_bits(&base, &emitting);
    assert_ne!(
        with_emitters,
        sample_bits(&base, Fluorescence::none()),
        "test premise: the emitters fire in this probe"
    );
    assert!(PreparedMaterial::try_new(&invalid).is_err());
    let valid = zoned_probe(zoning_of(vec![half_space()]));
    assert_eq!(
        sample_bits(&valid, &emitting),
        sample_bits(&valid, Fluorescence::none())
    );
}

/// Emitters on a `ModelUnit` material with a path scale other
/// than one are declined in every build profile. With a zoning the material is refused at
/// preparation; without one it prepares and traces without fluorescence.
#[test]
fn emitters_on_a_scaled_model_unit_material_are_declined_in_every_profile() {
    use crate::optics::materials::AbsorptionUnit;
    let emitting = emitters();
    let zoned =
        zoned_probe(zoning_of(vec![half_space()])).with_absorption_unit(AbsorptionUnit::ModelUnit);
    let mut unzoned = zoned.clone();
    unzoned.zoning = None;
    for (label, scaled) in [("zoned", &zoned), ("unzoned", &unzoned)] {
        assert!(
            scaled.absorption_path_scale.to_bits() != 1.0_f32.to_bits(),
            "{label}: test premise: the path scale is not one"
        );
    }
    assert!(PreparedMaterial::try_new(&zoned).is_err());
    assert_eq!(
        sample_bits(&unzoned, &emitting),
        sample_bits(&unzoned, Fluorescence::none())
    );
}

/// Kernel builds of one `trace_pixels_interleaved` call over a 4x4 frame at 4 spp.
fn frame_kernel_builds(material: &GemMaterial) -> usize {
    let planes = StandardGemCuts::standard_round_brilliant();
    let plane_soa = build_plane_soa(&planes);
    let camera = Camera::new(0.0, std::f32::consts::FRAC_PI_2 - 0.01, 3.2, 42.0)
        .expect("a fixed pose is a valid camera");
    let scene = FrameScene {
        camera: &camera,
        width: 4,
        height: 4,
        planes: &planes,
        facet_finishes: &[],
        material,
        max_bounces: 12,
        environment: LightingPreset::RingLights.studio(1.0, 0.85, 0.95),
    };
    let mut pixels = 0;
    let builds = kernel_builds_during(|| {
        pixels = trace_pixels_interleaved(&scene, &plane_soa, 0, 1, 0, 4)
            .expect("a valid frame")
            .len();
    });
    assert_eq!(pixels, 16, "every pixel of the 4x4 frame was traced");
    builds
}

#[test]
fn same_count_zone_and_dispersion_rebuild_matches_fresh_preparation() {
    use crate::optics::{
        dispersion::DispersionModel,
        raytracer::{estimator::Estimator, zoned::PreparedZoneSource},
        tables::OpticsTables,
    };
    let a = zoned_probe(zoning_of(vec![half_space()]));
    let mut b = a.clone();
    b.dispersion = DispersionModel::Cauchy {
        a: 1.65,
        b: 0.003,
        c: 0.0,
    };
    let zone = b.zoning.as_mut().expect("zoning");
    zone.zones[0].shape = ZoneShape::HalfSpace {
        normal: DVec3::X,
        offset: 0.25,
    };
    zone.frame.translation = DVec3::new(0.1, 0.0, 0.0);
    zone.boundary_softness_mm = 0.01;
    let original = PreparedMaterial::try_new(&a)
        .expect("valid a")
        .with_optics_tables(OpticsTables::On)
        .with_estimator(Estimator::ExitCollection);
    let rebuilt = original.try_rebuild(&b).expect("valid b");
    let cold = PreparedMaterial::try_new(&b)
        .expect("valid b")
        .with_optics_tables(OpticsTables::On);
    assert_eq!(rebuilt.optics_tables(), OpticsTables::On);
    assert_eq!(rebuilt.estimator(), Estimator::ExitCollection);
    let spectrum = [535.0; crate::optics::raytracer::NUM_CHANNELS];
    let lengths = |p: &PreparedMaterial<'_>| {
        let (_, cache) = p.ray_context(spectrum, 0);
        cache
            .zoned
            .expect("zone cache")
            .lengths_mm(-Vec3::X, Vec3::X, 0.0, 2.0, 1.0)
    };
    let expected = lengths(&cold);
    assert_eq!(lengths(&rebuilt), expected);
    assert_eq!(lengths(&rebuilt.clone()), expected);
    assert_ne!(lengths(&original), expected);
    let fresh_table = cold.optics_table_set().expect("table enabled");
    let rebuilt_table = rebuilt.optics_table_set().expect("table enabled");
    let original_table = original.optics_table_set().expect("table enabled");
    assert_eq!(rebuilt_table.entry(), fresh_table.entry());
    assert_ne!(rebuilt_table.entry(), original_table.entry());
    assert_eq!(
        rebuilt
            .with_optics_tables(OpticsTables::Off)
            .optics_tables(),
        OpticsTables::Off
    );

    // Directly inject the old kernel at the internal seam. A same-count pairing
    // must rebuild the replacement source rather than reuse the stale geometry.
    let old = PreparedZoneSource::new(a.zoning.as_ref().expect("zoning")).expect("old source");
    let (_, cache) = super::inner::build_ray_context(&b, spectrum, 0, true, Some(&old), None);
    assert_eq!(
        cache
            .zoned
            .expect("validated b")
            .lengths_mm(-Vec3::X, Vec3::X, 0.0, 2.0, 1.0),
        expected
    );
}

#[test]
fn invalid_nested_zones_and_optical_inputs_fail_preparation() {
    use super::PreparedMaterialError;
    use crate::optics::{materials::MaterialProblem, zoning::ZoningError};
    let a = zoned_probe(zoning_of(vec![half_space()]));
    let good = PreparedMaterial::try_new(&a).expect("valid control");
    let mut b = a.clone();
    b.zoning.as_mut().expect("zoning").zones[0].shape = ZoneShape::Slab {
        normal: DVec3::X,
        offset_min: 1.0,
        offset_max: 0.0,
    };
    assert!(matches!(
        good.try_rebuild(&b),
        Err(PreparedMaterialError::Zoning(ZoningError::BadSlab {
            zone: 1
        }))
    ));
    assert!(matches!(
        PreparedMaterial::try_new(&b),
        Err(PreparedMaterialError::Zoning(_))
    ));
    assert!(std::ptr::eq(good.material(), &raw const a));
    let mut bad_scale = a.clone();
    bad_scale.absorption_path_scale = f32::NAN;
    assert!(matches!(
        PreparedMaterial::try_new(&bad_scale),
        Err(PreparedMaterialError::ZonedPathScale)
    ));
    let mut bad_scatter = a.clone();
    bad_scatter.scattering_g = -1.0;
    assert!(matches!(
        PreparedMaterial::try_new(&bad_scatter),
        Err(PreparedMaterialError::Material(
            MaterialProblem::ScatteringAsymmetry
        ))
    ));
}
