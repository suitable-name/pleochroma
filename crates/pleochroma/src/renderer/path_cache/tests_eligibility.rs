//! Eligibility: a stone the cache cannot reproduce gets no cache, and the render is then the path
//! tracer's, byte for byte.

use glam::Vec3;

use super::{
    CacheOptions, PathCacheFrame, PathCacheOff, StoneTraits, check_eligibility,
    tests_support::{Rig, glass},
};
use crate::{
    geometry::tool::ToolPrimitive,
    optics::{
        absorption::AbsorptionBand,
        fluorescence::{EmissionBand, Fluorescence, FluorescentEmitter},
        inclusions::{FamilyKind, InclusionSet, ResolvedFamily},
        materials::GemMaterial,
        raytracer::{
            FacetFinish,
            environment::{TRAY_SHADOW_BANDS, TrayMirror, TrayShadowKey, TrayShadowMap},
            pixel_rotations,
            surface::{EdgeAbrasion, FacetSurface, SurfaceScene},
            transport::PreparedMaterial,
        },
    },
    renderer::{
        adaptive::ConvergenceMap,
        cpu_frame::{
            trace_live_tiles_surface, trace_live_tiles_surface_cached,
            trace_pixels_interleaved_surface, trace_pixels_interleaved_surface_cached,
        },
        frame_scene::{FrameScene, PixelPartition, SampleRange, StoneExtras},
    },
};

const SIZE: u32 = 8;

fn plain_traits(material: &GemMaterial) -> StoneTraits<'_> {
    StoneTraits {
        material,
        facet_finishes: &[],
        tools: &[],
        fluorescence: Fluorescence::none(),
        surface: SurfaceScene::IDEAL,
    }
}

fn bits(pixels: &[Vec3]) -> Vec<[u32; 3]> {
    pixels
        .iter()
        .map(|pixel| pixel.to_array().map(f32::to_bits))
        .collect()
}

#[test]
fn a_plain_stone_is_eligible() {
    for name in [
        "Diamond", "Sapphire", "Ruby", "Emerald", "Amethyst", "Zircon",
    ] {
        let material = GemMaterial::by_name(name).expect("a built-in material");
        assert_eq!(
            check_eligibility(&plain_traits(&material)),
            Ok(()),
            "{name}"
        );
    }
    assert_eq!(check_eligibility(&plain_traits(&glass())), Ok(()));
}

#[test]
fn the_opal_family_is_not() {
    for name in [
        "Precious Opal (White)",
        "Precious Opal (Black)",
        "Labradorite",
        "Moonstone",
    ] {
        let material = GemMaterial::by_name(name).expect("a built-in material");
        assert!(
            check_eligibility(&plain_traits(&material)).is_err(),
            "{name} has a look the cache cannot reproduce"
        );
    }
}

#[test]
fn a_scattering_medium_is_not() {
    let hazy = glass().with_scattering(0.4, 0.3);
    assert_eq!(
        check_eligibility(&plain_traits(&hazy)),
        Err(PathCacheOff::ScatteringMedium)
    );
}

#[test]
fn every_reason_has_its_own_sentence() {
    let reasons = [
        PathCacheOff::ScatteringMedium,
        PathCacheOff::OrientedInclusions,
        PathCacheOff::MaterialLook,
        PathCacheOff::FrostedFacets,
        PathCacheOff::RoughPolish,
        PathCacheOff::AbradedEdges,
        PathCacheOff::ConcaveTiers,
        PathCacheOff::Fluorescence,
        PathCacheOff::ZonedColor,
        PathCacheOff::TrayReflection,
    ];
    let mut seen = Vec::new();
    for reason in reasons {
        let text = reason.message();
        assert!(text.starts_with("Path cache off: "), "{text}");
        assert_eq!(reason.to_string(), text);
        assert!(!seen.contains(&text), "{text} is used twice");
        seen.push(text);
    }
    assert_eq!(
        PathCacheOff::ScatteringMedium.message(),
        "Path cache off: the material scatters light"
    );
}

#[test]
fn frosted_rough_abraded_and_concave_are_each_named() {
    let material = glass();
    let finishes = [FacetFinish::Polished, FacetFinish::Frosted];
    let frosted = StoneTraits {
        facet_finishes: &finishes,
        ..plain_traits(&material)
    };
    assert_eq!(
        check_eligibility(&frosted),
        Err(PathCacheOff::FrostedFacets)
    );

    let ground = [FacetSurface::IDEAL, FacetSurface::ground(0.3, 1.0)];
    let ground_scene = SurfaceScene {
        facet_surfaces: &ground,
        ..SurfaceScene::IDEAL
    };
    let ground_traits = StoneTraits {
        surface: ground_scene,
        ..plain_traits(&material)
    };
    assert_eq!(
        check_eligibility(&ground_traits),
        Err(PathCacheOff::FrostedFacets)
    );

    let polished = [FacetSurface::polished(4.0, 1.0)];
    let rough_traits = StoneTraits {
        surface: SurfaceScene {
            facet_surfaces: &polished,
            ..SurfaceScene::IDEAL
        },
        ..plain_traits(&material)
    };
    assert_eq!(
        check_eligibility(&rough_traits),
        Err(PathCacheOff::RoughPolish)
    );

    let ideal = [FacetSurface::IDEAL; 4];
    let ideal_traits = StoneTraits {
        surface: SurfaceScene {
            facet_surfaces: &ideal,
            ..SurfaceScene::IDEAL
        },
        ..plain_traits(&material)
    };
    assert_eq!(check_eligibility(&ideal_traits), Ok(()));

    let abraded = StoneTraits {
        surface: SurfaceScene {
            edge: EdgeAbrasion {
                width: 0.05,
                alpha: 0.2,
                halo_rq_nm: 0.0,
            },
            ..SurfaceScene::IDEAL
        },
        ..plain_traits(&material)
    };
    assert_eq!(check_eligibility(&abraded), Err(PathCacheOff::AbradedEdges));

    let tools = [ToolPrimitive::ball(Vec3::new(0.0, 0.5, 0.0), 0.2)];
    let concave = StoneTraits {
        tools: &tools,
        ..plain_traits(&material)
    };
    assert_eq!(check_eligibility(&concave), Err(PathCacheOff::ConcaveTiers));
}

/// Every refusal reason is one a scene can reach. The exhaustive match below fails to
/// compile for a reason nobody lists; the checks reach the reasons a material or a stone sets
/// up here, and `PathCacheFrame::new` refuses a zoned stone through the same rule.
#[test]
fn every_refusal_reason_is_reachable_from_a_scene() {
    let listed = |reason: PathCacheOff| match reason {
        PathCacheOff::ScatteringMedium
        | PathCacheOff::OrientedInclusions
        | PathCacheOff::MaterialLook
        | PathCacheOff::FrostedFacets
        | PathCacheOff::RoughPolish
        | PathCacheOff::AbradedEdges
        | PathCacheOff::ConcaveTiers
        | PathCacheOff::Fluorescence
        | PathCacheOff::StoneShadow
        | PathCacheOff::ZonedColor
        | PathCacheOff::InvalidScene(_)
        | PathCacheOff::SourceMismatch
        | PathCacheOff::TileAllocation
        | PathCacheOff::TrayReflection => reason,
    };
    let hazy = glass().with_scattering(0.4, 0.3);
    assert_eq!(
        listed(check_eligibility(&plain_traits(&hazy)).unwrap_err()),
        PathCacheOff::ScatteringMedium
    );
    let opal = GemMaterial::by_name("Precious Opal (White)").expect("a built-in material");
    assert_eq!(
        check_eligibility(&plain_traits(&opal)),
        Err(PathCacheOff::MaterialLook)
    );
    let zoned = glass().with_zoning(crate::optics::materials::ametrine_zoning());
    assert_eq!(
        check_eligibility(&plain_traits(&zoned)),
        Err(PathCacheOff::ZonedColor)
    );
    assert_eq!(
        super::eligibility::check_material(&zoned),
        Err(PathCacheOff::ZonedColor)
    );

    let rig = Rig::brilliant(zoned);
    let scene = rig.scene(SIZE, 8);
    let none: &[ToolPrimitive] = &[];
    let refused = PathCacheFrame::new(
        &scene,
        &rig.soa,
        StoneExtras {
            tools: none,
            fluorescence: Fluorescence::none(),
            surface: SurfaceScene::IDEAL,
        },
        CacheOptions::default(),
    );
    assert_eq!(refused.err(), Some(PathCacheOff::ZonedColor));
}

/// The frame of the rig with the given finishes.
fn scene_with<'a>(
    rig: &'a Rig,
    finishes: &'a [FacetFinish],
    material: &'a GemMaterial,
) -> FrameScene<'a> {
    FrameScene {
        facet_finishes: finishes,
        material,
        ..rig.scene(SIZE, 8)
    }
}

/// Asserts that the cache build is refused with `expected`, and that the cached entry points with
/// no cache equal the plain ones bit for bit.
fn assert_no_cache_and_identical(
    scene: &FrameScene<'_>,
    rig: &Rig,
    extras: StoneExtras<'_>,
    expected: PathCacheOff,
    label: &str,
) {
    let built = PathCacheFrame::new(scene, &rig.soa, extras, CacheOptions::default());
    assert_eq!(built.as_ref().err(), Some(&expected), "{label}");
    let cache = built.ok();
    assert!(cache.is_none(), "{label}: no frame is built");

    let plain = trace_pixels_interleaved_surface(scene, extras, &rig.soa, 0, 1, 0, 3)
        .expect("a valid frame");
    let off = trace_pixels_interleaved_surface_cached(
        scene,
        extras,
        &rig.soa,
        PixelPartition {
            first_pixel: 0,
            stride: 1,
        },
        SampleRange {
            offset: 0,
            count: 3,
        },
        cache.as_ref(),
    )
    .expect("a valid frame");
    assert_eq!(bits(&plain), bits(&off), "{label}: full-frame samples");
    assert!(
        plain.iter().any(|pixel| pixel.max_element() > 0.0),
        "{label}: a lit frame"
    );
}

#[test]
fn opal_frosted_and_concave_stones_get_no_cache_and_render_as_if_off() {
    let none: &[ToolPrimitive] = &[];
    let fluorescence = Fluorescence::none();

    let opal = GemMaterial::by_name("Precious Opal (White)").expect("a built-in material");
    let rig = Rig::brilliant(opal);
    let scene = rig.scene(SIZE, 8);
    assert_no_cache_and_identical(
        &scene,
        &rig,
        StoneExtras {
            tools: none,
            fluorescence,
            surface: SurfaceScene::IDEAL,
        },
        PathCacheOff::MaterialLook,
        "opal",
    );

    let rig = Rig::brilliant(glass());
    let finishes = vec![FacetFinish::Frosted; rig.planes.len()];
    let material = rig.material.clone();
    let scene = scene_with(&rig, &finishes, &material);
    assert_no_cache_and_identical(
        &scene,
        &rig,
        StoneExtras {
            tools: none,
            fluorescence,
            surface: SurfaceScene::IDEAL,
        },
        PathCacheOff::FrostedFacets,
        "frosted",
    );

    let scene = rig.scene(SIZE, 8);
    let tools = [ToolPrimitive::ball(Vec3::new(0.0, 0.3, 0.0), 0.25)];
    assert_no_cache_and_identical(
        &scene,
        &rig,
        StoneExtras {
            tools: &tools,
            fluorescence,
            surface: SurfaceScene::IDEAL,
        },
        PathCacheOff::ConcaveTiers,
        "concave",
    );
}

/// The reason `PathCacheFrame::new` refuses `scene`, if it does.
fn refusal(rig: &Rig, scene: &FrameScene<'_>, fluorescence: &Fluorescence) -> Option<PathCacheOff> {
    PathCacheFrame::new(
        scene,
        &rig.soa,
        StoneExtras {
            tools: &[],
            fluorescence,
            surface: SurfaceScene::IDEAL,
        },
        CacheOptions::default(),
    )
    .err()
}

/// The rules of the scene and of the material that `check_eligibility` does not read: the stone
/// shadow and the tray reflection of the environment, oriented inclusions, and fluorescence
/// (each is refused through `PathCacheFrame::new`).
#[test]
fn the_frame_refuses_a_stone_shadow_a_tray_reflection_inclusions_and_fluorescence() {
    let rig = Rig::brilliant(glass());
    let none = Fluorescence::none();
    assert_eq!(refusal(&rig, &rig.scene(SIZE, 8), none), None);

    let map = TrayShadowMap::from_parts(
        -1.0,
        [0.0; 2],
        3.0,
        1,
        vec![1.0; TRAY_SHADOW_BANDS],
        vec![[1.0; 3]],
        TrayShadowKey(1),
    );
    let mirror = TrayMirror::new(-1.0, 0.04).expect("a valid mirror");
    let shadowed = FrameScene {
        environment: rig.scene(SIZE, 8).environment.with_tray_shadow(Some(&map)),
        ..rig.scene(SIZE, 8)
    };
    assert_eq!(
        refusal(&rig, &shadowed, none),
        Some(PathCacheOff::StoneShadow)
    );

    let reflecting = FrameScene {
        environment: rig
            .scene(SIZE, 8)
            .environment
            .with_tray_mirror(Some(mirror)),
        ..rig.scene(SIZE, 8)
    };
    assert_eq!(
        refusal(&rig, &reflecting, none),
        Some(PathCacheOff::TrayReflection)
    );

    // With both, the shadow is the first rule that fails.
    let both = FrameScene {
        environment: rig
            .scene(SIZE, 8)
            .environment
            .with_tray_shadow(Some(&map))
            .with_tray_mirror(Some(mirror)),
        ..rig.scene(SIZE, 8)
    };
    assert_eq!(refusal(&rig, &both, none), Some(PathCacheOff::StoneShadow));

    let needles = glass().with_inclusions(InclusionSet::new(&[ResolvedFamily {
        kind: FamilyKind::Needle,
        dir: Vec3::Y,
        sigma: 0.5,
        p: 0,
        lobe: 0.3,
        rho: 0.0,
    }]));
    assert!(needles.oriented_inclusions().is_some(), "the premise");
    let included = scene_with(&rig, &[], &needles);
    assert_eq!(
        refusal(&rig, &included, none),
        Some(PathCacheOff::OrientedInclusions)
    );

    let glowing = Fluorescence::new(vec![FluorescentEmitter {
        excitation: vec![AbsorptionBand::new(400.0, 20.0, 1.0)],
        emission: vec![EmissionBand::new(560.0, 20.0, 1.0)],
        quantum_yield: 0.5,
    }]);
    assert_eq!(
        refusal(&rig, &rig.scene(SIZE, 8), &glowing),
        Some(PathCacheOff::Fluorescence)
    );
}

#[test]
fn with_no_cache_the_live_pass_is_the_plain_pass_bit_for_bit() {
    let rig = Rig::brilliant(glass());
    let scene = rig.scene(12, 8);
    let extras = StoneExtras::plain();
    let live = ConvergenceMap::new(12, 12, 4).live_tiles();
    let pixels = 12 * 12;
    let pass = SampleRange {
        offset: 3,
        count: 4,
    };

    let (mut sum_plain, mut half_plain) = (vec![Vec3::ZERO; pixels], vec![Vec3::ZERO; pixels]);
    trace_live_tiles_surface(
        &scene,
        extras,
        &rig.soa,
        &live,
        pass,
        &mut sum_plain,
        &mut half_plain,
    )
    .expect("a valid frame");
    let (mut sum_off, mut half_off) = (vec![Vec3::ZERO; pixels], vec![Vec3::ZERO; pixels]);
    trace_live_tiles_surface_cached(
        &scene,
        extras,
        &rig.soa,
        &live,
        pass,
        (&mut sum_off, &mut half_off),
        None,
    )
    .expect("a valid frame");
    assert_eq!(bits(&sum_plain), bits(&sum_off));
    assert_eq!(bits(&half_plain), bits(&half_off));

    // A cache built for another frame size is ignored the same way.
    let other = rig.scene(8, 8);
    let wrong = PathCacheFrame::new(&other, &rig.soa, extras, CacheOptions::default())
        .expect("the glass stone is eligible");
    let (mut sum_wrong, mut half_wrong) = (vec![Vec3::ZERO; pixels], vec![Vec3::ZERO; pixels]);
    trace_live_tiles_surface_cached(
        &scene,
        extras,
        &rig.soa,
        &live,
        pass,
        (&mut sum_wrong, &mut half_wrong),
        Some(&wrong),
    )
    .expect("a valid frame");
    assert_eq!(bits(&sum_plain), bits(&sum_wrong));
    assert_eq!(bits(&half_plain), bits(&half_wrong));
}

#[test]
fn an_eligible_stone_builds_tiles_only_when_a_pixel_of_them_is_shaded() {
    let rig = Rig::brilliant(glass());
    let scene = rig.scene(SIZE, 8);
    let extras = StoneExtras::plain();
    let options = CacheOptions {
        budget_bytes: Some(1 << 20),
        ..CacheOptions::default()
    };
    let frame = PathCacheFrame::new(&scene, &rig.soa, extras, options)
        .expect("the glass stone is eligible");
    assert!(frame.matches(SIZE, SIZE));
    assert!(!frame.matches(SIZE + 1, SIZE));
    assert_eq!(frame.budget_bytes(), Some(1 << 20));
    assert_eq!(frame.tile_count(), 1, "an 8 x 8 frame is one 16 x 16 tile");
    assert_eq!(frame.built_tiles(), 0);
    let rot = pixel_rotations(4 * SIZE + 4);
    let shader = frame
        .current_shader(
            &scene,
            &rig.soa,
            extras,
            &PreparedMaterial::new(&rig.material),
        )
        .expect("the cache serves its own scene");
    let _ = frame.shade_sample(&shader, (4, 4), 0, &rot);
    assert_eq!(frame.built_tiles(), 1);
    assert!(frame.built_bytes() > 0);
    // A pixel off the frame is never shaded and builds nothing.
    assert!(frame.shade_sample(&shader, (SIZE, 0), 0, &rot).is_none());
    assert!(frame.tile(1).is_none());
}

/// The frame enforces `budget_bytes` while it builds: once the built tiles exceed the limit
/// no further tile is built (`tile` returns `None`), and tiles already built stay readable.
#[test]
fn the_frame_builds_no_tile_once_the_built_bytes_exceed_the_budget() {
    let rig = Rig::brilliant(glass());
    let scene = rig.scene(SIZE, 8);
    let extras = StoneExtras::plain();
    let options = CacheOptions {
        settings: super::BuildSettings {
            tile: 4,
            ..super::BuildSettings::default()
        },
        budget_bytes: Some(0),
    };
    let frame = PathCacheFrame::new(&scene, &rig.soa, extras, options).expect("eligible");
    assert_eq!(frame.tile_count(), 4, "an 8 x 8 frame is four 4 x 4 tiles");
    assert_eq!(frame.built_bytes(), 0);
    // Nothing is held yet, so the first tile is built and crosses the zero limit.
    assert!(frame.tile(0).is_some());
    assert!(frame.built_bytes() > 0);
    // Every further tile is refused and stays unbuilt; the built one is still handed out.
    for index in 1..4 {
        assert!(frame.tile(index).is_none(), "tile {index}");
    }
    assert_eq!(frame.built_tiles(), 1);
    assert!(frame.tile(0).is_some());
}

/// A byte limit set after the frame is built limits the tiles still to build: the built
/// tile stays, no further tile is built, and a frame set to no limit builds every tile.
#[test]
fn a_budget_set_after_the_frame_is_built_limits_the_tiles() {
    let rig = Rig::brilliant(glass());
    let scene = rig.scene(SIZE, 8);
    let options = || CacheOptions {
        settings: super::BuildSettings {
            tile: 4,
            ..super::BuildSettings::default()
        },
        budget_bytes: None,
    };
    let frame =
        PathCacheFrame::new(&scene, &rig.soa, StoneExtras::plain(), options()).expect("eligible");
    assert_eq!(frame.budget_bytes(), None);
    assert!(frame.tile(0).is_some());
    let first = frame.built_bytes();
    assert!(first > 0);
    let limited = frame.with_budget_bytes(Some(first as u64 / 2));
    assert_eq!(limited.budget_bytes(), Some(first as u64 / 2));
    assert!(limited.tile(0).is_some(), "a built tile stays");
    for index in 1..4 {
        assert!(
            limited.tile(index).is_none(),
            "tile {index} is past the limit"
        );
    }
    assert_eq!(limited.built_tiles(), 1);

    let open = PathCacheFrame::new(&scene, &rig.soa, StoneExtras::plain(), options())
        .expect("eligible")
        .with_budget_bytes(None);
    for index in 0..4 {
        assert!(open.tile(index).is_some(), "tile {index} without a limit");
    }
    assert_eq!(open.built_tiles(), open.tile_count());
}
