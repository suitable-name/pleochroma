//! The threaded diagnostic image against the serial loop: every bench pass kind, the size matrix,
//! the size limit, cancellation and tiles.

use super::{
    MAX_DIAGNOSTIC_PIXELS, OpticalImage, OpticalImageError, OpticalImageRequest,
    evaluate_optical_image, evaluate_optical_image_threaded,
};
use crate::{
    geometry::{cuts::StandardGemCuts, tool::StoneGeometry},
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, LightingPreset},
    },
};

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
    let camera =
        Camera::new(pose[0], pose[1], pose[2], 42.0).expect("a fixed pose is a valid camera");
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
pub(super) fn image_bits(image: &OpticalImage) -> String {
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
    let camera =
        Camera::new(pose[0], pose[1], pose[2], 42.0).expect("a fixed pose is a valid camera");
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

/// Single-row, single-column, tall, wide and odd sizes give the serial buffer at every thread
/// count, and the pixel buffer is the one preallocated allocation (its capacity is the pixel
/// count whatever the height: no row buffer is appended and regrown).
#[test]
fn the_size_matrix_equals_the_serial_buffer_at_every_thread_count() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let pose = [0.60_f32, 0.45, 2.4];
    let camera =
        Camera::new(pose[0], pose[1], pose[2], 42.0).expect("a fixed pose is a valid camera");
    for (width, height) in [(1, 1), (1, 37), (41, 1), (5, 64), (64, 5), (13, 11), (7, 9)] {
        let r = OpticalImageRequest {
            camera: &camera,
            width,
            height,
            samples: 2,
            projection_size: Some([1920, 1080]),
            tile_origin: None,
            geometry: StoneGeometry::planes_only(&planes),
            finishes: &[],
            material: &material,
            environment: LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95),
            want_fire: true,
            want_scintillation: true,
            pose: Some(pose),
        };
        let serial = evaluate_optical_image(&r, || false).unwrap();
        let expected = image_bits(&serial);
        let count = (width * height) as usize;
        assert_eq!(serial.pixels.capacity(), count, "{width}x{height}");
        for threads in [1, 2, 3, 8, 64] {
            let threaded = evaluate_optical_image_threaded(&r, threads, || false).unwrap();
            assert_eq!(
                image_bits(&threaded),
                expected,
                "{width}x{height} threads={threads}"
            );
            assert_eq!(
                threaded.pixels.capacity(),
                count,
                "{width}x{height} threads={threads}"
            );
        }
    }
}

/// The largest size a test can afford and the limit itself. `MAX_DIAGNOSTIC_PIXELS` (1 Mi
/// pixels) is refused one pixel past it, by width times height or by an overflowing product,
/// before anything is traced; a full pass at the limit would trace a million rays per thread count
/// (minutes in a debug build), so the largest pass run is 256 x 256 (65 536 pixels, 1/16 of the
/// limit) with one preallocated buffer at every thread count.
#[test]
fn the_largest_affordable_size_matches_serial_and_the_limit_is_refused_past_it() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let camera = Camera::new(0.6, 0.45, 2.4, 42.0).expect("a fixed pose is a valid camera");
    let request = |width: u32, height: u32| OpticalImageRequest {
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
    let side = 1024_u32;
    for (width, height) in [
        (side, side + 1),
        (
            1,
            u32::try_from(MAX_DIAGNOSTIC_PIXELS).expect("the pixel limit fits u32") + 1,
        ),
        (u32::MAX, 2),
    ] {
        assert!(
            matches!(
                evaluate_optical_image_threaded(&request(width, height), 4, || false),
                Err(OpticalImageError::ResourceLimit)
            ),
            "{width}x{height}"
        );
    }
    let serial = evaluate_optical_image(&request(256, 256), || false).unwrap();
    let expected = image_bits(&serial);
    for threads in [2, 8] {
        let threaded =
            evaluate_optical_image_threaded(&request(256, 256), threads, || false).unwrap();
        assert_eq!(image_bits(&threaded), expected, "threads={threads}");
        assert_eq!(threaded.pixels.capacity(), 256 * 256, "threads={threads}");
    }
}

/// A cancelled threaded pass returns the error and no image.
#[test]
fn a_cancelled_threaded_pass_exposes_no_partial_image() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let camera = Camera::new(0.6, 0.45, 2.4, 42.0).expect("a fixed pose is a valid camera");
    let r = OpticalImageRequest {
        camera: &camera,
        width: 40,
        height: 40,
        samples: 2,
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
    let calls = std::sync::atomic::AtomicUsize::new(0);
    let result = evaluate_optical_image_threaded(&r, 4, || {
        calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed) > 300
    });
    assert!(
        matches!(result, Err(OpticalImageError::Cancelled)),
        "{result:?}"
    );
}

#[test]
fn threaded_tiles_and_emerald_cut_equal_the_serial_loop() {
    let planes = StandardGemCuts::emerald_cut();
    let material = GemMaterial::diamond();
    let camera = Camera::new(0.6, 0.8, 2.4, 42.0).expect("a fixed pose is a valid camera");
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
fn a_refused_helper_changes_no_result() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let camera = Camera::new(0.6, 0.45, 2.4, 42.0).expect("a fixed pose is a valid camera");
    let r = OpticalImageRequest {
        camera: &camera,
        width: 40,
        height: 30,
        samples: 2,
        projection_size: None,
        tile_origin: None,
        geometry: StoneGeometry::planes_only(&planes),
        finishes: &[],
        material: &material,
        environment: LightingPreset::IsoHemisphere.studio(1.0, 0.0, 0.0),
        want_fire: true,
        want_scintillation: true,
        pose: Some([0.6, 0.45, 2.4]),
    };
    let run = || image_bits(&evaluate_optical_image_threaded(&r, 4, || false).expect("a pass"));
    let expected = run();
    let refused = crate::share_out::refuse_helpers(0);
    assert_eq!(run(), expected);
    // Raised behind the question ahead of the trace, so the workers are the ones that see it.
    let asked = std::sync::atomic::AtomicBool::new(false);
    assert!(matches!(
        evaluate_optical_image_threaded(&r, 4, || asked
            .swap(true, std::sync::atomic::Ordering::SeqCst)),
        Err(OpticalImageError::Cancelled)
    ));
    assert_eq!(refused.refused(), 2);
}

#[test]
fn threaded_pass_reports_cancellation_and_refusals_like_the_serial_one() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let camera = Camera::new(0.0, 1.0, 2.4, 42.0).expect("a fixed pose is a valid camera");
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
