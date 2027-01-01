//! The optical image allocates no scratch per row.
//!
//! This file is its own test binary because it installs a counting `#[global_allocator]`,
//! which only one unit may declare per binary. It holds one test: the probe counts every
//! thread, so that the workers of the threaded evaluation are seen.

use std::{
    alloc::{GlobalAlloc, Layout, System},
    hint::black_box,
    sync::atomic::{AtomicUsize, Ordering},
};

use pleochroma::{
    color::metrics::{
        OpticalImage, OpticalImageRequest, evaluate_optical_image, evaluate_optical_image_threaded,
    },
    geometry::{cuts::StandardGemCuts, tool::StoneGeometry},
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, LightingPreset},
    },
};

/// Counts, while armed, the allocations of at least `threshold` bytes on every thread.
struct Probe {
    threshold: AtomicUsize,
    count: AtomicUsize,
}

impl Probe {
    fn note(&self, size: usize) {
        if size >= self.threshold.load(Ordering::SeqCst) {
            self.count.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// How many allocations of at least `threshold` bytes `run` made, and its value.
    fn count_in<T>(&self, threshold: usize, run: impl FnOnce() -> T) -> (T, usize) {
        self.count.store(0, Ordering::SeqCst);
        self.threshold.store(threshold, Ordering::SeqCst);
        let value = run();
        self.threshold.store(usize::MAX, Ordering::SeqCst);
        (value, self.count.load(Ordering::SeqCst))
    }
}

// SAFETY: every method forwards to `System` with the caller's own arguments; the probe only
// reads and bumps its atomics.
unsafe impl GlobalAlloc for Probe {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        self.note(layout.size());
        // SAFETY: same layout contract as the caller's.
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        self.note(layout.size());
        // SAFETY: same layout contract as the caller's.
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` and `layout` come from the caller's matching allocation.
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        self.note(new_size);
        // SAFETY: `ptr`, `layout` and `new_size` come from the caller unchanged.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static PROBE: Probe = Probe {
    threshold: AtomicUsize::new(usize::MAX),
    count: AtomicUsize::new(0),
};

const NARROW: u32 = 16;
const LONG: u32 = 64;
const THREADS: usize = 4;

/// Evaluates a `width` by `height` image on `threads` threads, with the scintillation layer
/// when `scintillation`.
fn evaluate(width: u32, height: u32, threads: usize, scintillation: bool) -> OpticalImage {
    let planes = StandardGemCuts::standard_round_brilliant();
    let camera = Camera::new(0.6, 0.45, 2.4, 42.0).expect("a fixed pose is a valid camera");
    let material = GemMaterial::diamond();
    let request = OpticalImageRequest {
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
        want_fire: true,
        want_scintillation: scintillation,
        pose: scintillation.then_some([0.6, 0.45, 2.4]),
    };
    if threads == 1 {
        evaluate_optical_image(&request, || false)
    } else {
        evaluate_optical_image_threaded(&request, threads, || false)
    }
    .expect("a valid request")
}

/// Images of one area, 16 and 64 rows high, make the same allocations of a narrow row or more,
/// serially and on a fixed team, with and without scintillation. Fails if an iteration over the
/// rows allocates scratch of its own, through a helper too: the tall image then counts more.
#[test]
fn row_count_does_not_change_the_image_allocations() {
    let probe_row = evaluate(NARROW, 1, 1, false);
    let row_bytes = NARROW as usize * std::mem::size_of_val(&probe_row.pixels[0]);

    // Control: the probe sees one scratch row per row, also from a helper thread.
    let scratch_rows = |rows: u32| {
        std::thread::scope(|scope| {
            scope.spawn(move || {
                for _ in 0..rows {
                    black_box(Vec::<u8>::with_capacity(row_bytes));
                }
            });
        });
    };
    let ((), short) = PROBE.count_in(row_bytes, || scratch_rows(NARROW));
    let ((), tall) = PROBE.count_in(row_bytes, || scratch_rows(LONG));
    assert_eq!(
        tall - short,
        (LONG - NARROW) as usize,
        "the probe counts rows"
    );

    for scintillation in [false, true] {
        for threads in [1, THREADS] {
            let (wide, wide_count) =
                PROBE.count_in(row_bytes, || evaluate(LONG, NARROW, threads, scintillation));
            let (high, high_count) =
                PROBE.count_in(row_bytes, || evaluate(NARROW, LONG, threads, scintillation));
            assert_eq!(wide.pixels.len(), high.pixels.len(), "equal areas");
            assert!(
                wide.total.hits > 0 && high.total.hits > 0,
                "the stone is seen"
            );
            assert!(wide_count >= 1, "the image buffer itself is counted");
            assert_eq!(
                high_count, wide_count,
                "scintillation {scintillation}, {threads} threads: 64 rows against 16"
            );
        }
        // The team gives the serial image at both shapes.
        for (width, height) in [(LONG, NARROW), (NARROW, LONG)] {
            assert_eq!(
                format!("{:?}", evaluate(width, height, 1, scintillation).pixels),
                format!(
                    "{:?}",
                    evaluate(width, height, THREADS, scintillation).pixels
                )
            );
        }
    }
}
