use glam::{Mat3, Vec3};

use crate::{
    geometry::StandardGemCuts,
    optics::{
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::{
            Camera, EnvironmentSource, build_plane_soa, color::apply_von_kries_white_balance,
        },
    },
    renderer::{
        cpu_frame::scatter_interleaved,
        env_map::EnvironmentMap,
        frame_scene::{FrameScene, SampleRange},
    },
};

use super::{
    WhittedPrep,
    aa::OFFSETS,
    aa_offset,
    chain::{ChainStart, PRIMARY_INTERSECTIONS, trace_chain},
    frame::{PartitionSink, partition_sums},
    whitted_pixels_interleaved_geom, whitted_pixels_interleaved_prepared, whitted_tap_xyz,
};

/// The radical inverse in f64, so the f32 table is compared with the mathematical value rather
/// than with a second f32 evaluation that rounds in a different order.
fn inverse(mut index: u32, base: u32) -> f64 {
    let mut value = 0.0;
    let mut divisor = f64::from(base);
    while index != 0 {
        value += f64::from(index % base) / divisor;
        index /= base;
        divisor *= f64::from(base);
    }
    value
}

#[test]
fn taps_are_centre_first_and_inside_the_pixel() {
    assert_eq!(aa_offset(16, 0), (0.0, 0.0));
    for (index, &(x, y)) in OFFSETS.iter().enumerate() {
        let index = u32::try_from(index).expect("sixteen offsets fit u32");
        assert!((-0.5..0.5).contains(&x) && (-0.5..0.5).contains(&y));
        for (actual, base) in [(x, 2), (y, 3)] {
            let expected = (inverse(index, base) + 0.5).fract() - 0.5;
            // The f32 table sums at most three `digit * place` terms, `place` being a repeated
            // product of the rounded reciprocal (relative error (k + 1) * 2^-24 at place k).
            // Terms, sum roundings and the `+ 0.5` shift add up to at most 5 * 2^-24.
            assert!((f64::from(actual) - expected).abs() <= 5.0 * 2.0_f64.powi(-24));
        }
        for taps in [1u8, 4, 8, 16] {
            assert_eq!(
                aa_offset(taps, index + u32::from(taps)),
                aa_offset(taps, index)
            );
        }
    }
}

/// The Ray-Traced engine: under both viewer lightings a camera tilted 40 degrees sees
/// the turned stone table up (`renderer::tilt_fixture`). Fails if the sampler, the contrast
/// view's table lookup or a `ShadowTray` of the leaf keeps `+Y`.
#[test]
fn a_tilted_frame_is_the_turned_stone_table_up() {
    crate::renderer::tilt_fixture::assert_a_tilted_frame_is_the_turned_stone(|scene| {
        let ray = crate::renderer::engine::RayOptions::default().sanitized();
        let taps = u32::from(ray.aa_taps);
        let prep = WhittedPrep::new(scene, Fluorescence::none(), ray).expect("prepared");
        let soa = build_plane_soa(scene.planes);
        let range = SampleRange::new(0, taps);
        whitted_pixels_interleaved_geom(scene, &[], &soa, &prep, 0, 1, range)
            .into_iter()
            .map(|sum| sum / taps as f32)
            .collect()
    });
}

#[test]
fn partitions_recombine_bit_exactly() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let camera = Camera::new(0.6, 0.45, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let env = EnvironmentMap::uniform(4, 2, [0.7, 0.5, 0.3]);
    let scene = FrameScene {
        camera: &camera,
        width: 24,
        height: 16,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 64,
        environment: EnvironmentSource::hdr(&env),
    };
    let soa = build_plane_soa(&planes);
    let prep = WhittedPrep::for_tests(
        1.5,
        Vec3::new(0.2, 0.1, 0.3),
        Vec3::new(0.7, 0.5, 0.3),
        64,
        8,
    );
    let full =
        whitted_pixels_interleaved_geom(&scene, &[], &soa, &prep, 0, 1, SampleRange::new(0, 8));
    for stride in [1, 3, 7] {
        let mut reconstructed = vec![Vec3::ZERO; full.len()];
        for first in 0..stride {
            let samples = SampleRange::new(0, 8);
            let owned =
                whitted_pixels_interleaved_geom(&scene, &[], &soa, &prep, first, stride, samples);
            scatter_interleaved(&mut reconstructed, first, stride, &owned);
        }
        assert_eq!(full, reconstructed);
    }
    // Splitting into individual absolute taps retains the same summation order.
    let mut per_tap = vec![Vec3::ZERO; full.len()];
    for tap in 0..8 {
        let samples = SampleRange::new(tap, 1);
        let owned = whitted_pixels_interleaved_geom(&scene, &[], &soa, &prep, 0, 1, samples);
        scatter_interleaved(&mut per_tap, 0, 1, &owned);
    }
    assert_eq!(full, per_tap);
}

/// Runs `check` on the 24 x 16 diamond scene of the partition tests (384 pixels).
fn with_partition_scene<R>(
    check: impl FnOnce(&FrameScene<'_>, &crate::simd::PlanesSoA32, &WhittedPrep<'_>) -> R,
) -> R {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let camera = Camera::new(0.6, 0.45, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let env = EnvironmentMap::uniform(4, 2, [0.7, 0.5, 0.3]);
    let scene = FrameScene {
        camera: &camera,
        width: 24,
        height: 16,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 64,
        environment: EnvironmentSource::hdr(&env),
    };
    let soa = build_plane_soa(&planes);
    let prep = WhittedPrep::for_tests(
        1.5,
        Vec3::new(0.2, 0.1, 0.3),
        Vec3::new(0.7, 0.5, 0.3),
        64,
        8,
    );
    check(&scene, &soa, &prep)
}

/// Tools prepared once by the caller give the sums of the plain call, with and without a tool.
#[test]
fn prepared_tools_give_the_sums_of_the_plain_call() {
    use crate::geometry::tool::{PreparedTools, ToolPrimitive};

    with_partition_scene(|scene, soa, prep| {
        let ball = ToolPrimitive::ball(Vec3::new(0.0, 0.3, 0.0), 0.1);
        let sums = [vec![], vec![ball]].map(|tools| {
            let prepared = PreparedTools::new(&tools);
            [(0, 1), (1, 3)].map(|(first, stride)| {
                let samples = SampleRange::new(0, 8);
                let plain = whitted_pixels_interleaved_geom(
                    scene, &tools, soa, prep, first, stride, samples,
                );
                let own = whitted_pixels_interleaved_prepared(
                    scene,
                    &prepared,
                    soa,
                    prep,
                    first,
                    stride,
                    SampleRange::new(0, 8),
                );
                assert_eq!(own, plain, "{first} {stride}");
                plain
            })
        });
        assert_ne!(sums[0], sums[1], "the tool changes the sums");
    });
}

/// What the partition builder asked of its buffer and which pixels it wrote.
struct Recorded {
    reserved: usize,
    visits: Vec<u32>,
    sums: Vec<Vec3>,
}

impl PartitionSink for Recorded {
    fn reserved(pixels: usize) -> Self {
        Self {
            reserved: pixels,
            visits: Vec::new(),
            sums: Vec::new(),
        }
    }

    fn add(&mut self, pixel: u32, sum: Vec3) {
        self.visits.push(pixel);
        self.sums.push(sum);
    }
}

/// Whitted twin: the partition asks for exactly its length before the first pixel (none
/// when it owns none), visits `first + k * stride` below the frame for any stride, and its
/// buffer does not move while it fills. Asking for no room, or for another length, fails on
/// `reserved`; `Vec::new` as the buffer fails on the capacity; `u32` pixel arithmetic fails on
/// the visits.
#[test]
fn a_whitted_partition_ends_at_the_frame_for_any_stride_and_its_sample_index_wraps() {
    with_partition_scene(|scene, soa, prep| {
        let samples = SampleRange::new(0, 2);
        let run = |first: u32, stride: u32, samples: SampleRange| -> Recorded {
            let none = crate::geometry::tool::PreparedTools::none();
            partition_sums(scene, none, soa, prep, first, stride, samples)
        };
        let full = whitted_pixels_interleaved_geom(scene, &[], soa, prep, 0, 1, samples);
        assert_eq!(full.len(), 384);
        for (first, stride) in [
            (0_u32, 1_u32),
            (1, 7),
            (383, 2),
            (100, 1000),
            (5, u32::MAX),
            (383, u32::MAX - 3),
            (384, 1),
            (u32::MAX, 1),
            (u32::MAX, u32::MAX),
            (0, 0),
        ] {
            // In `u64`, so no step of the reference can wrap.
            let expected: Vec<u32> = (0..384_u64)
                .filter(|&pixel| {
                    stride != 0
                        && pixel >= u64::from(first)
                        && (pixel - u64::from(first)).is_multiple_of(u64::from(stride))
                })
                .map(|pixel| u32::try_from(pixel).expect("a pixel of the frame"))
                .collect();
            let owned = run(first, stride, samples);
            assert_eq!(owned.reserved, expected.len(), "{first} by {stride}");
            assert_eq!(owned.visits, expected, "{first} by {stride}");
            let values: Vec<Vec3> = expected.iter().map(|&p| full[p as usize]).collect();
            assert_eq!(owned.sums, values, "{first} by {stride}");
        }
        assert_the_vector_keeps_its_first_buffer();
        assert_the_sample_index_wraps(scene, soa, prep);
    });
}

/// The production buffer holds the reserved length before the first sum and never moves. An
/// empty partition allocates nothing.
fn assert_the_vector_keeps_its_first_buffer() {
    let mut buffer = <Vec<Vec3> as PartitionSink>::reserved(1000);
    let (start, room) = (buffer.as_ptr(), buffer.capacity());
    assert!(room >= 1000, "room for {room} of 1000 sums");
    for pixel in 0..1000 {
        buffer.add(pixel, Vec3::ONE);
    }
    assert_eq!((buffer.as_ptr(), buffer.capacity()), (start, room));
    assert_eq!(<Vec<Vec3> as PartitionSink>::reserved(0).capacity(), 0);
}

/// Taps `u32::MAX` and `0` are the two taps of the range that starts at `u32::MAX`. The test
/// profile checks overflow, so adding the sample index with `+` panics here; a build without
/// the checks wraps both forms alike and cannot tell them apart.
fn assert_the_sample_index_wraps(
    scene: &FrameScene<'_>,
    soa: &crate::simd::PlanesSoA32,
    prep: &WhittedPrep<'_>,
) {
    if cfg!(debug_assertions) {
        let overflowed =
            std::panic::catch_unwind(|| std::hint::black_box(u32::MAX) + std::hint::black_box(1));
        assert!(overflowed.is_err(), "the test profile must check overflow");
    }
    let range = SampleRange::new(u32::MAX, 2);
    let wrapped = whitted_pixels_interleaved_geom(scene, &[], soa, prep, 0, 1, range);
    let tap = |pixel: u32, index: u32| {
        let tools = crate::geometry::tool::PreparedTools::none();
        whitted_tap_xyz(scene, tools, soa, prep, pixel, index, None)
    };
    let expected: Vec<Vec3> = (0..384)
        .map(|pixel| tap(pixel, u32::MAX) + tap(pixel, 0))
        .collect();
    assert_eq!(wrapped, expected);
}

#[test]
fn a_uniform_environment_gives_a_uniform_picture() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::new_custom("clear", 1.5, 0.0, 0.0, [0.0; 3]);
    let camera = Camera::new(0.6, 0.45, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let env = EnvironmentMap::uniform(4, 2, [0.7, 0.5, 0.3]);
    let scene = FrameScene {
        camera: &camera,
        width: 24,
        height: 16,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 64,
        environment: EnvironmentSource::hdr(&env),
    };
    let prep = WhittedPrep::for_tests(1.5, Vec3::ZERO, Vec3::new(0.7, 0.5, 0.3), 64, 4);
    let expected = prep.rgb_to_xyz * Vec3::new(0.7, 0.5, 0.3);
    let samples = SampleRange::new(0, 4);
    let frame = whitted_pixels_interleaved_geom(
        &scene,
        &[],
        &build_plane_soa(&planes),
        &prep,
        0,
        1,
        samples,
    );
    for xyz in frame {
        assert!(
            ((xyz / 4.0 - expected) / expected).abs().max_element() < 0.002,
            "{xyz:?} vs {expected:?}"
        );
    }
}

#[test]
fn the_primary_hit_is_reported_once_and_a_miss_clears_it() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let camera = Camera::new(0.6, 0.45, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let env = EnvironmentMap::uniform(4, 2, [1.0; 3]);
    let mut scene = FrameScene {
        camera: &camera,
        width: 24,
        height: 16,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 64,
        environment: EnvironmentSource::hdr(&env),
    };
    let soa = build_plane_soa(&planes);
    let prep = WhittedPrep::for_tests(1.5, Vec3::ZERO, Vec3::ONE, 64, 1);
    let mut hit = None;
    let _ = whitted_tap_xyz(
        &scene,
        crate::geometry::tool::PreparedTools::none(),
        &soa,
        &prep,
        8 * 24 + 12,
        0,
        Some(&mut hit),
    );
    assert!(hit.is_some());
    scene.planes = &[];
    let empty = build_plane_soa(&[]);
    let _ = whitted_tap_xyz(
        &scene,
        crate::geometry::tool::PreparedTools::none(),
        &empty,
        &prep,
        0,
        0,
        Some(&mut hit),
    );
    assert!(hit.is_none());
    assert_eq!(
        whitted_pixels_interleaved_geom(&scene, &[], &empty, &prep, 0, 0, SampleRange::new(0, 1)),
        Vec::<Vec3>::new()
    );
}

#[test]
fn fire_splits_the_channels_by_snell() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::new_custom("dispersive clear", 1.7, 0.2, 0.0, [0.0; 3]);
    let camera = Camera::new(0.6, 0.45, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let pixels = (0..32)
        .flat_map(|y| {
            (0..64).map(move |x| {
                let value = (y as f32 / 32.0).mul_add(0.2, (x as f32 / 64.0).mul_add(0.7, 0.1));
                [value; 3]
            })
        })
        .collect();
    let env = EnvironmentMap::from_rgb(64, 32, pixels).expect("directional map");
    let scene = FrameScene {
        camera: &camera,
        width: 24,
        height: 16,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 64,
        environment: EnvironmentSource::hdr(&env),
    };
    let mut prep = WhittedPrep::new(
        &scene,
        Fluorescence::none(),
        crate::renderer::engine::RayOptions {
            aa_taps: 1,
            fire: true,
        },
    )
    .expect("supported scene");
    assert_eq!(prep.chain_count, 3);
    assert!(prep.chains[0].n < prep.chains[2].n);
    // Inspect linear RGB directly: each channel must follow its own scalar
    // Snell path, rather than tinting one shared, green-index path afterward.
    prep.rgb_to_xyz = Mat3::IDENTITY;
    let soa = build_plane_soa(&planes);
    let mut separation = 0.0f32;
    for pixel in 0..24 * 16 {
        let ray = camera.generate_ray(
            (pixel % 24) as f32,
            (pixel / 24) as f32,
            24.0,
            16.0,
            0.0,
            0.0,
        );
        let expected: [f32; 3] = std::array::from_fn(|channel| {
            trace_chain(
                &scene,
                crate::geometry::tool::PreparedTools::none(),
                &soa,
                &prep,
                ChainStart::new(ray, prep.chains[channel].n, -ray.dir),
                None,
            )[channel]
        });
        let actual = whitted_tap_xyz(
            &scene,
            crate::geometry::tool::PreparedTools::none(),
            &soa,
            &prep,
            pixel,
            0,
            None,
        );
        assert!((actual - Vec3::from_array(expected)).abs().max_element() < 1e-6);
        separation = separation.max((actual.x - actual.z).abs());
    }
    assert!(
        separation > 1e-4,
        "dispersion must move the paths in directional light"
    );
}

/// Each tap intersects the camera ray once, outside the chains; the three Fire chains reuse it.
#[test]
fn fire_chains_share_one_primary_intersection_and_sum_bit_exactly() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::new_custom("dispersive clear", 1.7, 0.2, 0.0, [0.0; 3]);
    let camera = Camera::new(0.6, 0.45, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let env = EnvironmentMap::uniform(4, 2, [0.7, 0.5, 0.3]);
    let scene = FrameScene {
        camera: &camera,
        width: 24,
        height: 16,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 64,
        environment: EnvironmentSource::hdr(&env),
    };
    let prep = WhittedPrep::new(
        &scene,
        Fluorescence::none(),
        crate::renderer::engine::RayOptions {
            aa_taps: 4,
            fire: true,
        },
    )
    .expect("supported scene");
    assert_eq!(prep.chain_count, 3);
    let soa = build_plane_soa(&planes);
    for pixel in 0..24 * 16 {
        for tap in 0..2 {
            let before = PRIMARY_INTERSECTIONS.with(std::cell::Cell::get);
            let actual = whitted_tap_xyz(
                &scene,
                crate::geometry::tool::PreparedTools::none(),
                &soa,
                &prep,
                pixel,
                tap,
                None,
            );
            let after = PRIMARY_INTERSECTIONS.with(std::cell::Cell::get);
            assert_eq!(
                after - before,
                0,
                "no chain intersects the camera ray itself"
            );

            // The independent reference: each chain intersects the camera ray on its own.
            let (jx, jy) = aa_offset(prep.taps, tap);
            let ray =
                camera.generate_ray((pixel % 24) as f32, (pixel / 24) as f32, 24.0, 16.0, jx, jy);
            let mut rgb = Vec3::ZERO;
            for chain in prep.chains.iter().take(3) {
                rgb += chain.mask
                    * trace_chain(
                        &scene,
                        crate::geometry::tool::PreparedTools::none(),
                        &soa,
                        &prep,
                        ChainStart::new(ray, chain.n, -ray.dir),
                        None,
                    );
            }
            let mut xyz = prep.rgb_to_xyz * rgb;
            if let Some(scale) = prep.white_balance {
                xyz = apply_von_kries_white_balance(xyz, scale);
            }
            assert_eq!(
                actual,
                xyz.max(Vec3::ZERO),
                "bit-identical to independent chains"
            );
        }
    }
}
