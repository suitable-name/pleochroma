//! What `examples/whitted_gallery` traces and where the sums go (dde32387). The test runs the
//! partition and scatter stage the example runs, from `pleochroma-example-support`.

use std::{
    convert::Infallible,
    num::NonZeroU32,
    sync::{
        Mutex,
        atomic::{AtomicU32, Ordering},
    },
};

use glam::Vec3;
use pleochroma::{
    geometry::StandardGemCuts,
    optics::{
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::{Camera, LightingPreset, build_plane_soa},
    },
    renderer::{
        cpu_frame::trace_pixels_interleaved_geom,
        engine::RayOptions,
        frame_scene::{FrameScene, PixelPartition, SampleRange},
        whitted::{WhittedPrep, whitted_pixels_interleaved_geom},
    },
};
use pleochroma_example_support::gallery_partitions::{
    path_column, ray_column, traced_in_partitions,
};

const fn workers(count: u32) -> NonZeroU32 {
    NonZeroU32::new(count).expect("at least one worker")
}

/// The picture whose every pixel names its own position.
fn value_of(pixel: u32) -> Vec3 {
    let position = f32::from(u16::try_from(pixel).expect("a small frame"));
    Vec3::new(position, position.mul_add(10.0, 1.0), 1.0)
}

/// dde32387: every worker gets its own partition, every pixel of a 7 x 5 frame is traced once
/// and lands in its own place, also with more workers than pixels. Handing every worker
/// partition zero fails on the calls and the visits; dropping the last partition leaves pixels
/// unvisited.
#[test]
fn every_pixel_of_the_gallery_is_traced_once_into_its_own_place() {
    let expected: Vec<Vec3> = (0..35).map(value_of).collect();
    for count in [1, 2, 3, 4, 34, 35, 36, 64] {
        let visits: Vec<AtomicU32> = (0..35).map(|_| AtomicU32::new(0)).collect();
        let calls = Mutex::new(Vec::new());
        let Ok(sums) = traced_in_partitions::<Infallible>(35, workers(count), |first, stride| {
            calls.lock().expect("the call list").push((first, stride));
            Ok((first..35)
                .step_by(usize::try_from(stride).expect("a stride"))
                .map(|pixel| {
                    visits[usize::try_from(pixel).expect("a pixel")]
                        .fetch_add(1, Ordering::Relaxed);
                    value_of(pixel)
                })
                .collect())
        });
        assert_eq!(sums, expected, "{count} workers");
        let visited: Vec<u32> = visits.iter().map(|v| v.load(Ordering::Relaxed)).collect();
        assert_eq!(visited, [1; 35], "{count} workers");
        let mut calls = calls.into_inner().expect("the call list");
        calls.sort_unstable();
        let partitions: Vec<(u32, u32)> = (0..count).map(|first| (first, count)).collect();
        assert_eq!(calls, partitions, "{count} workers");
    }
}

/// dde32387: a partition that fails fails the whole trace.
#[test]
fn a_failed_partition_fails_the_gallery_trace() {
    let traced = traced_in_partitions(4, workers(2), |first, _| {
        if first == 1 {
            Err("partition one")
        } else {
            Ok(vec![Vec3::ONE; 2])
        }
    });
    assert_eq!(traced, Err("partition one"));
}

/// dde32387: both columns of the gallery, on several workers, are the serial trace bit for bit at
/// odd dimensions and a sample offset. A column that hands its tracer partition zero, or drops
/// the offset, differs from the serial picture.
#[test]
fn both_gallery_columns_are_the_serial_trace() {
    let camera = Camera::new(0.6, 0.45, 3.5, 42.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let soa = build_plane_soa(&planes);
    let material = GemMaterial::diamond();
    let scene = FrameScene {
        camera: &camera,
        width: 7,
        height: 5,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 64,
        environment: LightingPreset::RingLights.studio(1.0, 0.85, 0.95),
    };
    let prep = WhittedPrep::new(&scene, Fluorescence::none(), RayOptions::default())
        .expect("a supported scene");
    let samples = SampleRange::new(3, 2);
    let serial_ray = whitted_pixels_interleaved_geom(&scene, &[], &soa, &prep, 0, 1, samples);
    let whole = PixelPartition {
        first_pixel: 0,
        stride: 1,
    };
    let serial_path =
        trace_pixels_interleaved_geom(&scene, &[], Fluorescence::none(), &soa, whole, samples)
            .expect("a valid frame");
    // The picture is not one value, so a repeated partition shows.
    assert!(serial_ray.iter().any(|sum| *sum != serial_ray[0]));
    assert!(serial_path.iter().any(|sum| *sum != serial_path[0]));
    for count in [2, 3, 36] {
        let ray = ray_column(&scene, &soa, &prep, samples, workers(count));
        assert_eq!(ray, serial_ray, "Ray-Traced on {count} workers");
        let path = path_column(&scene, &soa, samples, workers(count)).expect("a valid frame");
        assert_eq!(path, serial_path, "Path-Traced on {count} workers");
    }
}
