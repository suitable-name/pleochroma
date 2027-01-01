use glam::Vec3;

use crate::{
    geometry::{GpuFacetPlane, cuts::StandardGemCuts, tool::ToolPrimitive},
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, FacetFinish, LightingPreset, build_plane_soa},
    },
    renderer::{
        adaptive::LiveTiles,
        cpu_frame::{
            trace_live_tiles_surface, trace_live_tiles_surface_cached, trace_pixels_interleaved,
            trace_pixels_interleaved_geom, trace_pixels_interleaved_surface,
            trace_pixels_interleaved_surface_cached,
        },
        frame_scene::{FrameScene, PixelPartition, SampleRange, SceneError, StoneExtras},
        path_cache::{CacheOptions, PathCacheFrame, PathCacheOff},
    },
};

struct Stone {
    camera: Camera,
    planes: Vec<GpuFacetPlane>,
    material: GemMaterial,
}

impl Stone {
    fn new() -> Self {
        Self {
            camera: Camera::new(0.35, 0.28, 5.0, 18.0).expect("fixed camera"),
            planes: StandardGemCuts::standard_round_brilliant(),
            material: GemMaterial::diamond(),
        }
    }

    fn scene(&self) -> FrameScene<'_> {
        FrameScene {
            camera: &self.camera,
            width: 2,
            height: 2,
            planes: &self.planes,
            facet_finishes: &[],
            material: &self.material,
            max_bounces: 8,
            environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
        }
    }
}

/// The CPU frame path prepares the material through `PreparedMaterial::try_new`, so a
/// material the preparation refuses is a `SceneError` the frame declines with, not a panic;
/// the mapping keeps the material problem and folds both zoning causes into `Zoning`.
#[test]
fn a_material_the_preparation_refuses_maps_to_a_scene_error() {
    use crate::optics::{
        materials::MaterialProblem,
        raytracer::transport::{PreparedMaterial, PreparedMaterialError},
    };

    let mut invalid = GemMaterial::diamond();
    invalid.scattering_g = f32::NAN;
    let error = PreparedMaterial::try_new(&invalid)
        .err()
        .expect("the material is refused");
    assert_eq!(
        error,
        PreparedMaterialError::Material(MaterialProblem::ScatteringAsymmetry)
    );
    assert_eq!(
        SceneError::from(error),
        SceneError::Material(MaterialProblem::ScatteringAsymmetry)
    );
    assert_eq!(
        SceneError::from(PreparedMaterialError::ZonedPathScale),
        SceneError::Zoning
    );
    assert_eq!(
        PathCacheOff::from(PreparedMaterialError::ZonedPathScale),
        PathCacheOff::InvalidScene(SceneError::Zoning)
    );
}

/// Every public CPU entry answers a refused frame with the typed
/// `SceneError` of the rule it breaks, never an empty or untouched result: the fixed-sample
/// entries (plain, geom, surface, cached) and both live-tile entries, for an invalid camera,
/// frame size, plane, material and tool.
#[test]
fn every_public_cpu_entry_returns_the_typed_decline() {
    let stone = Stone::new();
    let mut camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("fixed camera");
    camera.right = camera.forward;
    let bad_plane = [GpuFacetPlane {
        normal: [2.0, 0.0, 0.0],
        d: -1.0,
    }];
    let mut invalid_material = GemMaterial::diamond();
    invalid_material.scattering_g = f32::NAN;
    let invalid_tool = [ToolPrimitive::ball(Vec3::ZERO, -1.0)];
    let cases = [
        (
            FrameScene {
                camera: &camera,
                ..stone.scene()
            },
            &[][..],
            SceneError::Camera,
        ),
        (
            FrameScene {
                width: u32::MAX,
                ..stone.scene()
            },
            &[][..],
            SceneError::FrameSize,
        ),
        (
            FrameScene {
                planes: &bad_plane,
                ..stone.scene()
            },
            &[][..],
            SceneError::Plane(0),
        ),
        (
            FrameScene {
                material: &invalid_material,
                ..stone.scene()
            },
            &[][..],
            SceneError::Material(crate::optics::materials::MaterialProblem::ScatteringAsymmetry),
        ),
        (stone.scene(), &invalid_tool[..], SceneError::Tool(0)),
    ];
    let whole = PixelPartition {
        first_pixel: 0,
        stride: 1,
    };
    let samples = SampleRange::new(3, 2);
    for (scene, tools, reason) in cases {
        let extras = StoneExtras {
            tools,
            ..StoneExtras::plain()
        };
        let soa = build_plane_soa(scene.planes);
        let live = LiveTiles::from_indices(scene.width, scene.height, 8, vec![0]);
        let (mut sum, mut odd) = ([Vec3::ZERO; 4], [Vec3::ZERO; 4]);
        let fluorescence = crate::optics::fluorescence::Fluorescence::none();
        assert_eq!(
            trace_pixels_interleaved_surface(&scene, extras, &soa, 0, 1, 3, 2),
            Err(reason)
        );
        assert_eq!(
            trace_pixels_interleaved_geom(&scene, tools, fluorescence, &soa, whole, samples),
            Err(reason)
        );
        assert_eq!(
            trace_pixels_interleaved_surface_cached(&scene, extras, &soa, whole, samples, None),
            Err(reason)
        );
        assert_eq!(
            trace_live_tiles_surface(&scene, extras, &soa, &live, samples, &mut sum, &mut odd),
            Err(reason)
        );
        assert_eq!(
            trace_live_tiles_surface_cached(
                &scene,
                extras,
                &soa,
                &live,
                samples,
                (&mut sum, &mut odd),
                None,
            ),
            Err(reason)
        );
        if tools.is_empty() {
            assert_eq!(
                trace_pixels_interleaved(&scene, &soa, 0, 1, 3, 2),
                Err(reason)
            );
        }
    }
}

/// A stride of 0 owns no pixels and a buffer or live-tile set of another frame is no frame
/// buffer: each is its own typed refusal at the CPU entries, nothing written.
#[test]
fn a_zero_stride_and_a_foreign_buffer_are_typed_refusals() {
    let stone = Stone::new();
    let scene = stone.scene();
    let soa = build_plane_soa(scene.planes);
    let extras = StoneExtras::plain();
    assert_eq!(
        trace_pixels_interleaved_surface(&scene, extras, &soa, 0, 0, 0, 1),
        Err(SceneError::Partition)
    );
    let sentinel = Vec3::splat(5.0);
    let samples = SampleRange::new(0, 1);
    let live = LiveTiles::all(2, 2, 8);
    let (mut short, mut odd) = ([sentinel; 3], [sentinel; 4]);
    assert_eq!(
        trace_live_tiles_surface(&scene, extras, &soa, &live, samples, &mut short, &mut odd),
        Err(SceneError::Buffer)
    );
    assert_eq!((short, odd), ([sentinel; 3], [sentinel; 4]));
    let foreign = LiveTiles::all(4, 4, 8);
    let (mut sum, mut odd) = ([sentinel; 4], [sentinel; 4]);
    assert_eq!(
        trace_live_tiles_surface_cached(
            &scene,
            extras,
            &soa,
            &foreign,
            samples,
            (&mut sum, &mut odd),
            None,
        ),
        Err(SceneError::Buffer)
    );
    assert_eq!((sum, odd), ([sentinel; 4], [sentinel; 4]));
}

#[test]
fn invalid_frames_leave_cpu_live_sentinels_and_decline_cache_construction() {
    let stone = Stone::new();
    let mut camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("fixed camera");
    camera.right = camera.forward;
    let bad_plane = [GpuFacetPlane {
        normal: [2.0, 0.0, 0.0],
        d: -1.0,
    }];
    let mut invalid_material = GemMaterial::diamond();
    invalid_material.scattering_g = f32::NAN;
    let invalid_tool = [ToolPrimitive::ball(Vec3::ZERO, -1.0)];
    let cases = [
        (
            FrameScene {
                camera: &camera,
                ..stone.scene()
            },
            &[][..],
            SceneError::Camera,
        ),
        (
            FrameScene {
                width: u32::MAX,
                ..stone.scene()
            },
            &[][..],
            SceneError::FrameSize,
        ),
        (
            FrameScene {
                planes: &bad_plane,
                ..stone.scene()
            },
            &[][..],
            SceneError::Plane(0),
        ),
        (
            FrameScene {
                material: &invalid_material,
                ..stone.scene()
            },
            &[][..],
            SceneError::Material(crate::optics::materials::MaterialProblem::ScatteringAsymmetry),
        ),
        (stone.scene(), &invalid_tool[..], SceneError::Tool(0)),
    ];
    let sentinel = Vec3::new(9.0, 8.0, 7.0);
    for (scene, tools, reason) in cases {
        let extras = StoneExtras {
            tools,
            ..StoneExtras::plain()
        };
        let soa = build_plane_soa(scene.planes);
        let live = LiveTiles::from_indices(scene.width, scene.height, 8, vec![0]);
        let (mut sum, mut odd) = ([sentinel; 4], [sentinel; 4]);
        assert_eq!(scene.validate(extras), Err(reason));
        assert_eq!(
            trace_live_tiles_surface(
                &scene,
                extras,
                &soa,
                &live,
                SampleRange::new(3, 2),
                &mut sum,
                &mut odd
            ),
            Err(reason)
        );
        assert_eq!(sum, [sentinel; 4]);
        assert_eq!(odd, [sentinel; 4]);
        assert_eq!(
            PathCacheFrame::new(&scene, &soa, extras, CacheOptions::default()).err(),
            Some(PathCacheOff::InvalidScene(reason))
        );
    }
}

#[test]
fn same_size_ineligible_cache_request_falls_back_to_the_complete_current_pass() {
    let stone = Stone::new();
    let source = stone.scene();
    let soa = build_plane_soa(source.planes);
    let extras = StoneExtras::plain();
    let cache = PathCacheFrame::new(&source, &soa, extras, CacheOptions::default())
        .expect("a plain convex stone accepts a cache");
    let finishes = [FacetFinish::Frosted];
    let request = FrameScene {
        facet_finishes: &finishes,
        ..stone.scene()
    };
    let expected = trace_pixels_interleaved_surface(&request, extras, &soa, 0, 1, 7, 3)
        .expect("a valid frame");
    let actual = trace_pixels_interleaved_surface_cached(
        &request,
        extras,
        &soa,
        PixelPartition {
            first_pixel: 0,
            stride: 1,
        },
        SampleRange::new(7, 3),
        Some(&cache),
    )
    .expect("a valid frame");
    assert_eq!(actual, expected);
    assert_eq!(actual.len(), 4);
    assert_eq!(
        cache.built_tiles(),
        0,
        "the declined cache must not build any partial work"
    );
}

#[test]
fn the_effective_bounce_budget_and_active_finishes_are_canonical() {
    use crate::optics::raytracer::MAX_TRACER_BOUNCES;

    let stone = Stone::new();
    let mut finishes = vec![FacetFinish::default(); stone.planes.len() + 1];
    let last = finishes.last_mut().expect("surplus finish");
    *last = FacetFinish::Frosted;
    let scene = FrameScene {
        max_bounces: u32::MAX,
        facet_finishes: &finishes,
        ..stone.scene()
    };
    let validated = super::ValidatedScene::new(&scene, StoneExtras::plain()).expect("valid scene");
    assert_eq!(validated.bounce_budget(), MAX_TRACER_BOUNCES);
    assert_eq!(validated.layout().pixels(), 4);
    assert!(!validated.prepare_surface().has_frosted());
}

#[test]
fn same_length_foreign_plane_arena_declines_without_touching_live_sums() {
    let stone = Stone::new();
    let scene = stone.scene();
    let extras = StoneExtras::plain();
    let mut displaced = stone.planes.clone();
    displaced[0].d *= 0.8;
    let wrong = build_plane_soa(&displaced);
    assert_eq!(
        scene.validate_with_plane_arena(extras, &wrong),
        Err(SceneError::PlaneArena)
    );
    assert_eq!(
        PathCacheFrame::new(&scene, &wrong, extras, CacheOptions::default()).err(),
        Some(PathCacheOff::InvalidScene(SceneError::PlaneArena))
    );
    let live = LiveTiles::all(2, 2, 8);
    let sentinel = Vec3::new(1.0, 2.0, 3.0);
    let (mut sum, mut odd) = ([sentinel; 4], [sentinel; 4]);
    assert_eq!(
        trace_live_tiles_surface(
            &scene,
            extras,
            &wrong,
            &live,
            SampleRange::new(3, 2),
            &mut sum,
            &mut odd
        ),
        Err(SceneError::PlaneArena)
    );
    assert_eq!(sum, [sentinel; 4]);
    assert_eq!(odd, [sentinel; 4]);
    let matching = build_plane_soa(scene.planes);
    assert_eq!(scene.validate_with_plane_arena(extras, &matching), Ok(()));
    assert!(PathCacheFrame::new(&scene, &matching, extras, CacheOptions::default()).is_ok());
}

#[test]
fn plane_arenas_preserve_the_exact_binary32_source_including_signed_zero() {
    let positive = [GpuFacetPlane {
        normal: [1.0, 0.0, 0.0],
        d: 0.0,
    }];
    let negative = [GpuFacetPlane {
        d: -0.0,
        ..positive[0]
    }];
    let matching = build_plane_soa(&negative);
    assert!(matching.matches_planes(&negative));
    assert!(!matching.matches_planes(&positive));
}

#[test]
fn cached_sampling_of_relighting_matches_a_cache_created_under_the_new_lighting() {
    let stone = Stone::new();
    let source = stone.scene();
    let lit = FrameScene {
        environment: LightingPreset::Daylight.studio(2.0, 0.4, 0.35),
        ..stone.scene()
    };
    let soa = build_plane_soa(&stone.planes);
    let extras = StoneExtras::plain();
    let source_cache =
        PathCacheFrame::new(&source, &soa, extras, CacheOptions::default()).expect("source cache");
    let new_cache = PathCacheFrame::new(&lit, &soa, extras, CacheOptions::default())
        .expect("cache under relighting");
    let shade = |scene: &FrameScene<'_>, cache: &PathCacheFrame<'_, '_>| {
        trace_pixels_interleaved_surface_cached(
            scene,
            extras,
            &soa,
            PixelPartition {
                first_pixel: 0,
                stride: 1,
            },
            SampleRange::new(7, 3),
            Some(cache),
        )
        .expect("a valid frame")
    };
    let before = shade(&source, &source_cache);
    let builds = source_cache.built_tiles();
    let relit = shade(&lit, &source_cache);
    assert_eq!(relit, shade(&lit, &new_cache));
    assert_ne!(before, relit);
    assert_eq!(source_cache.built_tiles(), builds);
}

#[test]
fn raster_and_tile_layouts_have_independent_checked_limits() {
    use super::FrameLayout;

    let last_exact = 1 << f32::MANTISSA_DIGITS;
    assert_eq!(
        FrameLayout::new(last_exact, 1)
            .expect("exact coordinates")
            .pixels(),
        last_exact as usize
    );
    assert_eq!(
        FrameLayout::new(last_exact + 1, 1),
        Err(SceneError::RasterPrecision)
    );
    assert_eq!(FrameLayout::new(65_536, 65_536), Err(SceneError::FrameSize));
    assert_eq!(FrameLayout::tile_count(524_288, 524_288, 8), None);
    assert_eq!(
        FrameLayout::tile_count(524_288, 524_280, 8),
        Some(65_536 * 65_535)
    );
    assert_eq!(
        LiveTiles::from_indices(524_288, 524_288, 8, vec![0]).indices(),
        &[0]
    );
}

#[test]
fn frame_layout_matches_a_wide_oracle_before_the_allocator_is_called() {
    use super::FrameLayout;

    let cases = [
        (0u32, u32::MAX),
        (1, 1),
        (16_777_216, 1),
        (16_777_217, 1),
        (16_777_216, 10),
        (16_777_216, 11),
        (16_777_216, 255),
        (16_777_216, 256),
        (524_288, 524_288),
        (u32::MAX, u32::MAX),
    ];
    for bits in [32, 64] {
        let host_max = (1u128 << (bits - 1)) - 1;
        for (width, height) in cases {
            let area = u128::from(width) * u128::from(height);
            let bytes = area * 12;
            let expected = if area > 4_294_967_295 {
                Err(SceneError::FrameSize)
            } else if area != 0 && width.max(height) > 16_777_216 {
                Err(SceneError::RasterPrecision)
            } else if bytes > host_max {
                Err(SceneError::FrameSize)
            } else {
                Ok(area)
            };
            // The allocation seam is exercised by the stream test
            // `admitted_frame_layouts_request_exactly_their_pixels_from_the_scratch_seam`.
            let observed = FrameLayout::for_host_limit(
                width,
                height,
                u64::try_from(host_max).expect("a host limit fits u64"),
            )
            .map(|layout| layout.pixels() as u128);
            assert_eq!(observed, expected, "{width}×{height}, {bits}-bit host");
        }
    }
}

#[test]
fn the_wide_sparse_tile_grid_keeps_both_extreme_indices() {
    use crate::renderer::adaptive::{AdaptiveSettingsError, ConvergenceMap};
    let side = 524_288;
    let live = LiveTiles::from_indices(side, side, 8, vec![u32::MAX, 0, 0]);
    assert_eq!(live.indices(), &[0, u32::MAX]);
    assert_eq!(live.tile_rect(0), (0, 0, 8, 8));
    assert_eq!(live.tile_rect(u32::MAX), (side - 8, side - 8, side, side));
    assert_eq!(live.pixel_count(), 128);
    assert!(matches!(
        LiveTiles::try_all(side, side, 8),
        Err(AdaptiveSettingsError::Scene(SceneError::FrameSize))
    ));
    assert!(matches!(
        ConvergenceMap::try_new(side, side, 8),
        Err(AdaptiveSettingsError::Scene(SceneError::FrameSize))
    ));
}

#[test]
fn cpu_admission_refuses_inapplicable_zoning_before_touching_sums() {
    use crate::optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        materials::AbsorptionUnit,
        zoning::{Zone, ZoneAbsorption, ZoneFrame, ZoneShape, ZonedAbsorption},
    };

    let stone = Stone::new();
    let bands = |peak| {
        ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(vec![AbsorptionBand::new(
            560.0, 60.0, peak,
        )]))
    };
    let mut material = stone.material.clone().with_zoning(ZonedAbsorption {
        frame: ZoneFrame::IDENTITY,
        base: bands(0.1),
        zones: vec![Zone {
            shape: ZoneShape::HalfSpace {
                normal: glam::DVec3::X,
                offset: 0.0,
            },
            absorption: bands(0.2),
        }],
        boundary_softness_mm: 0.0,
        follows_axis: false,
    });
    let accepted = FrameScene {
        material: &material,
        ..stone.scene()
    };
    assert!(accepted.validate(StoneExtras::plain()).is_ok());
    let live = LiveTiles::all(2, 2, 8);
    let soa = build_plane_soa(&stone.planes);
    let sentinel = Vec3::splat(1.0);
    for (unit, scale) in [
        (AbsorptionUnit::ModelUnit, 1.0),
        (AbsorptionUnit::PerMm, 0.0),
    ] {
        material.absorption_unit = unit;
        material.absorption_path_scale = scale;
        let scene = FrameScene {
            material: &material,
            ..stone.scene()
        };
        let (mut sum, mut odd) = ([sentinel; 4], [sentinel; 4]);
        assert_eq!(
            scene.validate(StoneExtras::plain()),
            Err(SceneError::Zoning)
        );
        assert_eq!(
            trace_live_tiles_surface(
                &scene,
                StoneExtras::plain(),
                &soa,
                &live,
                SampleRange::new(1, 2),
                &mut sum,
                &mut odd
            ),
            Err(SceneError::Zoning)
        );
        assert_eq!((sum, odd), ([sentinel; 4], [sentinel; 4]));
    }
}

/// The material check and the scene admission give one outcome for a crystal axis. A
/// finite axis whose squared length overflows is refused, never normalised to zero or to `+Y`
/// by a later reader. A finite-and-not-short check would accept it (and `+Y * 2`).
#[test]
fn a_crystal_axis_no_engine_can_read_as_stored_is_refused_by_both_admissions() {
    use crate::optics::materials::MaterialProblem;

    let huge = Vec3::new(1.0e20, 0.0, 0.0);
    assert!(huge.is_finite(), "premise: finite components");
    assert!(
        !huge.length_squared().is_finite(),
        "premise: the square overflows"
    );

    let stone = Stone::new();
    let outcome = |axis: Vec3| {
        let mut material = GemMaterial::sapphire();
        material.c_axis = axis;
        let scene = FrameScene {
            material: &material,
            ..stone.scene()
        };
        (material.validate(), scene.validate(StoneExtras::plain()))
    };
    let refused = (
        Err(MaterialProblem::CrystalAxis),
        Err(SceneError::Material(MaterialProblem::CrystalAxis)),
    );
    for axis in [
        huge,
        Vec3::new(1.0e20, 1.0e20, 0.0),
        Vec3::ZERO,
        Vec3::new(1.0e-7, 0.0, 0.0),
        Vec3::new(0.0, 2.0, 0.0),
        Vec3::new(f32::NAN, 0.0, 1.0),
        Vec3::new(f32::INFINITY, 0.0, 0.0),
    ] {
        assert_eq!(outcome(axis), refused, "{axis}");
    }
    for axis in [Vec3::X, Vec3::Y, -Vec3::Z, Vec3::new(0.6, 0.0, 0.8)] {
        assert_eq!(outcome(axis), (Ok(()), Ok(())), "{axis}");
    }

    // The second axis is projected by its readers: any finite length passes, one whose square
    // overflows does not.
    let mut biaxial = GemMaterial::by_name("Andalusite").expect("built-in");
    biaxial.alpha_axis = Some(Vec3::new(3.0, 0.0, 0.0));
    assert_eq!(biaxial.validate(), Ok(()));
    biaxial.alpha_axis = Some(huge);
    assert_eq!(biaxial.validate(), Err(MaterialProblem::CrystalAxis));
}

#[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
mod gpu;
mod sky_axis;
