//! The zone kernel's allocation count per segment. This file is its own test binary
//! because it installs a counting `#[global_allocator]`, which only one unit may declare per
//! binary; the crate's lib unit-test binary stays on the system allocator.

use glam::DVec3;
use pleochroma::optics::{
    absorption::{AbsorptionBand, AbsorptionTensor},
    zoning::{Zone, ZoneAbsorption, ZoneKernel, ZoneShape, ZonedAbsorption},
};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

thread_local! {
    static ARMED: Cell<bool> = const { Cell::new(false) };
    static COUNT: Cell<usize> = const { Cell::new(0) };
}

/// A global allocator that counts, on the arming thread only, every allocation. Other test
/// threads never touch the counters.
struct Probe;

fn note() {
    let _ = ARMED.try_with(|armed| {
        if armed.get() {
            let _ = COUNT.try_with(|count| count.set(count.get() + 1));
        }
    });
}

// SAFETY: every method forwards to `System` with the caller's own arguments; the probe only
// reads and bumps thread-local counters (no allocation of its own).
unsafe impl GlobalAlloc for Probe {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note();
        // SAFETY: same layout contract as the caller's.
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        note();
        // SAFETY: same layout contract as the caller's.
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` and `layout` come from the caller's matching allocation.
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        note();
        // SAFETY: `ptr`, `layout` and `new_size` come from the caller unchanged.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static PROBE: Probe = Probe;

/// How many allocations `f` made on this thread.
fn count_allocations<T>(f: impl FnOnce() -> T) -> (usize, T) {
    COUNT.set(0);
    ARMED.set(true);
    let out = f();
    ARMED.set(false);
    (COUNT.get(), out)
}

fn absorb(peak: f32) -> ZoneAbsorption {
    ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(vec![AbsorptionBand::new(
        550.0, 1.0e6, peak,
    )]))
}

/// A cube of half width 1 around the origin as a closed, consistently wound triangle shell.
fn cube_shell() -> ZoneShape {
    let vertices = vec![
        [-1.0, -1.0, -1.0],
        [1.0, -1.0, -1.0],
        [1.0, 1.0, -1.0],
        [-1.0, 1.0, -1.0],
        [-1.0, -1.0, 1.0],
        [1.0, -1.0, 1.0],
        [1.0, 1.0, 1.0],
        [-1.0, 1.0, 1.0],
    ];
    let triangles = vec![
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
    ];
    ZoneShape::MeshShell {
        vertices,
        triangles,
    }
}

/// A segment query on a kernel with a mesh shell and an analytic zone allocates nothing
/// (no `Vec` of spans per zone, of breakpoints or of
/// crossings per segment), and the lengths are the shell's: 2 mm of a 6 mm segment inside the
/// cube, the rest in the base.
#[test]
fn a_mesh_shell_segment_query_makes_no_heap_allocation() {
    let mut zoned = ZonedAbsorption::new(absorb(0.1));
    zoned.zones.push(Zone {
        shape: cube_shell(),
        absorption: absorb(0.2),
    });
    zoned.zones.push(Zone {
        shape: ZoneShape::HalfSpace {
            normal: DVec3::Y,
            offset: 0.5,
        },
        absorption: absorb(0.3),
    });
    assert_eq!(zoned.validate(), Ok(()), "fixture must validate");
    let kernel = ZoneKernel::new(&zoned);
    let from = DVec3::new(-3.0, 0.1, 0.2);
    let to = DVec3::new(3.0, 0.1, 0.2);
    let (allocations, lengths) = count_allocations(|| kernel.lengths(from, to));
    assert_eq!(allocations, 0, "one segment query allocated");
    assert!((lengths[0] - 4.0).abs() < 1e-12, "base {lengths:?}");
    assert!((lengths[1] - 2.0).abs() < 1e-12, "cube {lengths:?}");
    assert_eq!(lengths[2], 0.0, "half space {lengths:?}");
    // The kernel's doc states what this test measures: no allocation, with a mesh shell too.
    let kernels = include_str!("../src/optics/zoning/kernels.rs");
    assert!(kernels.contains("querying does no allocation."));
    assert!(
        !kernels.contains("unless a\n/// mesh shell") && !kernels.contains("unless a mesh shell")
    );
}
