//! What a warm hit of the combo's list copies, counted at the allocator.
//!
//! A deep copy of an absorption tensor anywhere on the way, also one made before the cache is
//! asked, shows up as bytes allocated by the calling thread. This file owns the allocator of
//! the crate's unit-test binary.

use super::*;
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

thread_local! {
    /// Bytes this thread allocated since [`allocated_by`] started to count; `None` outside it.
    static ALLOCATED: Cell<Option<usize>> = const { Cell::new(None) };
}

struct Probe;

#[global_allocator]
static PROBE: Probe = Probe;

/// Adds `bytes` to the count of the calling thread, while it counts.
fn record(bytes: usize) {
    // `try_with`: the allocator also serves a thread whose locals are being torn down.
    let _ = ALLOCATED.try_with(|allocated| {
        if let Some(total) = allocated.get() {
            allocated.set(Some(total.saturating_add(bytes)));
        }
    });
}

// SAFETY: every method forwards its pointer and layout unchanged to `System`.
unsafe impl GlobalAlloc for Probe {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        record(layout.size());
        // SAFETY: the caller supplies a valid layout, as `System` requires.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        record(layout.size());
        // SAFETY: the caller supplies a valid layout, as `System` requires.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: the caller hands back an allocation of this allocator with its layout.
        unsafe { System.dealloc(ptr, layout) };
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        record(size);
        // SAFETY: the caller supplies an allocation of this allocator and a valid new size.
        unsafe { System.realloc(ptr, layout, size) }
    }
}

/// Runs `work` and returns how many bytes the calling thread allocated meanwhile.
fn allocated_by<R>(work: impl FnOnce() -> R) -> (R, usize) {
    ALLOCATED.set(Some(0));
    let result = work();
    let bytes = ALLOCATED.replace(None).unwrap_or_default();
    (result, bytes)
}

/// How many absorption bands each ray of the large host has.
const BANDS: usize = 20_000;

/// A uniaxial tensor of [`BANDS`] equal bands per ray, `peak` strong all together.
fn large_tensor(center_nm: f32, peak: f32) -> AbsorptionTensor {
    let each = peak / 20_000.0;
    let ray = |center| vec![AbsorptionBand::new(center, 20.0, each); BANDS];
    AbsorptionTensor::uniaxial(ray(center_nm), ray(center_nm + 60.0))
}

/// A warm hit copies no tensor. Fails when the host is cloned on
/// the way to the cache check (by the lookup, or by a clone added before the comparison), or
/// when a changed tensor keeps the old list.
#[test]
fn a_warm_hit_of_a_large_custom_host_copies_no_tensor() {
    let ray_bytes = BANDS * size_of::<AbsorptionBand>();
    let mut host = GemMaterial::new_custom("Large host", 1.77, 0.0, 0.0, [0.0; 3]);
    host.absorption = large_tensor(450.0, 0.04);
    host.absorption_unit = AbsorptionUnit::PerMm;
    let mut custom = vec![host];
    let design = design_with(MaterialSelection {
        name: Some("Large host".to_owned()),
        ..MaterialSelection::none()
    });
    let list = ShownList::default();
    let first = shown_colors(&list, &design, &custom, &[]);
    assert_eq!(counters(&list), (1, 0), "the list is primed");

    // The probe sees a copy of the host: this is what a clone before the check costs.
    let (copy, bytes) = allocated_by(|| custom[0].clone());
    assert!(
        bytes >= 2 * ray_bytes,
        "a host copy allocated {bytes} bytes"
    );
    drop(copy);

    for hit in 1..=3 {
        let (again, bytes) = allocated_by(|| shown_colors(&list, &design, &custom, &[]));
        assert!(
            bytes < ray_bytes,
            "warm hit {hit} allocated {bytes} bytes, a ray of the tensor is {ray_bytes}"
        );
        assert_eq!(counters(&list), (1, hit));
        assert!(Rc::ptr_eq(&first.items, &again.items));
        assert_eq!(first.across, again.across);
        assert_eq!(first.selected, again.selected);
    }

    custom[0].absorption = large_tensor(550.0, 0.2);
    let changed = shown_colors(&list, &design, &custom, &[]);
    assert_eq!(counters(&list), (2, 0), "a changed tensor rebuilds");
    assert_ne!(first.across, changed.across, "the swatches follow it");
}
