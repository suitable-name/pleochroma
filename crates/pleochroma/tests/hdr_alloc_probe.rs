//! The HDR loader's allocation count. This file is its own test binary because it
//! installs a counting `#[global_allocator]`, which only one unit may declare per binary;
//! keeping it here leaves the crate's lib unit-test binary on the system allocator.

use pleochroma::renderer::env_map::{EnvironmentMap, HdrLimits, environment_from_hdr_bytes};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

thread_local! {
    static THRESHOLD: Cell<usize> = const { Cell::new(usize::MAX) };
    static BIG: Cell<usize> = const { Cell::new(0) };
}

/// A global allocator that counts, on the arming thread only, the allocations of at least a
/// threshold size. Other test threads never touch the counters.
struct Probe;

fn note(size: usize) {
    let _ = THRESHOLD.try_with(|threshold| {
        if size >= threshold.get() {
            let _ = BIG.try_with(|big| big.set(big.get() + 1));
        }
    });
}

// SAFETY: every method forwards to `System` with the caller's own arguments; the probe only
// reads and bumps thread-local counters (no allocation of its own).
unsafe impl GlobalAlloc for Probe {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note(layout.size());
        // SAFETY: same layout contract as the caller's.
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        note(layout.size());
        // SAFETY: same layout contract as the caller's.
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` and `layout` come from the caller's matching allocation.
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        note(new_size);
        // SAFETY: `ptr`, `layout` and `new_size` come from the caller unchanged.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static PROBE: Probe = Probe;

/// How many allocations of at least `threshold` bytes `f` made on this thread.
fn count_big(threshold: usize, f: impl FnOnce()) -> usize {
    BIG.set(0);
    THRESHOLD.set(threshold);
    f();
    THRESHOLD.set(usize::MAX);
    BIG.get()
}

/// A small, genuinely non-uniform Radiance `.hdr` file, encoded by the `image` crate.
fn synthetic_hdr(width: u32, height: u32) -> Vec<u8> {
    let pixels: Vec<image::Rgb<f32>> = (0..height)
        .flat_map(|y| {
            (0..width).map(move |x| {
                let u = x as f32 / width as f32;
                let v = y as f32 / height as f32;
                image::Rgb([
                    (4.0 * u).mul_add(u, 0.05),
                    v.mul_add(2.0, 0.1),
                    (u * 7.0).sin().abs(),
                ])
            })
        })
        .collect();
    let mut out = Vec::new();
    image::codecs::hdr::HdrEncoder::new(&mut out)
        .encode(&pixels, width as usize, height as usize)
        .expect("encoding a synthetic HDR image into a Vec cannot fail");
    out
}

/// Building the map from HDR bytes holds exactly ONE image-sized `[r, g, b]` buffer
/// (the texel `Vec` the map keeps). The previous loader (`image` buffer, then a collected
/// copy) made one more allocation of that size; whatever the decoder allocates internally
/// is the same on both paths, so the new path must allocate exactly one buffer fewer.
/// The texels still equal the `image` loader's bit for bit.
#[test]
fn hdr_build_allocates_one_image_sized_buffer_less_than_the_image_loader() {
    let (w, h) = (640_usize, 320_usize);
    let bytes = synthetic_hdr(640, 320);
    let image_bytes = w * h * std::mem::size_of::<[f32; 3]>();
    let mut built: Option<EnvironmentMap> = None;
    let new_big = count_big(image_bytes, || {
        built = Some(environment_from_hdr_bytes(&bytes, HdrLimits::DEFAULT).unwrap());
    });
    let mut legacy = Vec::new();
    let old_big = count_big(image_bytes, || {
        let rgb = image::load_from_memory_with_format(&bytes, image::ImageFormat::Hdr)
            .unwrap()
            .into_rgb32f();
        legacy = rgb.pixels().map(|p| p.0).collect::<Vec<[f32; 3]>>();
    });
    assert!(
        new_big >= 1,
        "the map keeps one texel buffer, got {new_big}"
    );
    assert_eq!(
        new_big + 1,
        old_big,
        "new {new_big} vs image loader + collect {old_big}"
    );
    let map = built.unwrap();
    assert_eq!(map.texels().len(), legacy.len());
    for (got, want) in map.texels().iter().zip(&legacy) {
        for (g, w) in got.iter().zip(want) {
            assert_eq!(g.to_bits(), w.to_bits());
        }
    }
}
