//! Test probe for the actual work behind the solid builders.

use std::cell::RefCell;

use glam::DVec3;

/// Construction attempts on the selected input, including incomplete solids.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SolidBuildCounts {
    /// Arrangements started by mesh, measurement and combined calls.
    pub arrangements: usize,
    /// Triangulations of the flat solid.
    pub meshes: usize,
    /// Reductions of the arrangement to metrics.
    pub measurements: usize,
    /// Tool-carved meshes built from the flat solid.
    pub carves: usize,
    /// Volume passes over any carved mesh on the watched thread. The mesh
    /// carries piece normals but no record of the original input planes.
    pub volumes: usize,
}

struct Watch {
    planes: Vec<[u64; 4]>,
    counts: SolidBuildCounts,
}

thread_local! {
    static WATCH: RefCell<Option<Watch>> = const { RefCell::new(None) };
}

struct Restore(Option<Watch>);

impl Drop for Restore {
    fn drop(&mut self) {
        WATCH.set(self.0.take());
    }
}

fn bits(&(normal, offset): &(DVec3, f64)) -> [u64; 4] {
    normal.extend(offset).to_array().map(f64::to_bits)
}

/// Count work on this thread during `run`.
///
/// Match the given ordered planes before deduplication to exclude other cutting steps and tool
/// polytopes. [`SolidBuildCounts::volumes`] counts all carved meshes in the scope.
/// A nested call temporarily replaces the outer watch.
pub fn count_solid_builds<T>(
    planes: &[(DVec3, f64)],
    run: impl FnOnce() -> T,
) -> (T, SolidBuildCounts) {
    let watch = Watch {
        planes: planes.iter().map(bits).collect(),
        counts: SolidBuildCounts::default(),
    };
    let _restore = Restore(WATCH.replace(Some(watch)));
    let result = run();
    let counts = WATCH.with_borrow(|slot| {
        slot.as_ref()
            .map_or_else(SolidBuildCounts::default, |watch| watch.counts)
    });
    (result, counts)
}

pub(super) fn observes(planes: &[(DVec3, f64)]) -> bool {
    WATCH.with_borrow(|slot| {
        slot.as_ref().is_some_and(|watch| {
            watch.planes.len() == planes.len()
                && watch.planes.iter().copied().eq(planes.iter().map(bits))
        })
    })
}

pub(super) fn record(add: impl FnOnce(&mut SolidBuildCounts)) {
    WATCH.with_borrow_mut(|slot| {
        if let Some(watch) = slot {
            add(&mut watch.counts);
        }
    });
}
