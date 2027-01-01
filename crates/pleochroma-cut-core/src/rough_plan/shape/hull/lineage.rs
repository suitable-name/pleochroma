//! Which scan a registered hull belongs to.
//!
//! A scan gets its identity when it is imported: the content id of the root hull it was
//! registered as, so the same file bytes give the same identity again. Every hull derived
//! from it (a Fit to weight scale, an inclusion edit) carries that identity unchanged, with
//! the accumulated scale beside it. Layers and reports of a scan are therefore keyed by this
//! pair and never by proportional bounds, which two different scans can share.

use super::{Entry, Registry, RoughBase, registry};

#[cfg(test)]
mod tests;

/// Which scan a hull belongs to and how far it is scaled from that scan as imported.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScanLineage {
    /// The id of the root hull the scan was imported as.
    pub scan: u64,
    /// The factor that takes the scan as imported to this hull.
    pub scale: f64,
}

/// How far two scales of one scan may differ, relative to the larger one, to be the same: a
/// scale and its inverse do not multiply to exactly 1.
const SCALE_TOLERANCE: f64 = 1e-9;

impl ScanLineage {
    /// Whether both hulls have the same outer surface in the same frame: one scan at one scale.
    /// Inclusions may differ.
    #[must_use]
    pub fn same_surface(self, other: Self) -> bool {
        let largest = self.scale.abs().max(other.scale.abs());
        self.scan == other.scan
            && self.scale.is_finite()
            && other.scale.is_finite()
            && (self.scale - other.scale).abs() < SCALE_TOLERANCE * largest
    }
}

/// The scan hull `id` belongs to; an id the registry does not know is its own scan at scale one.
#[must_use]
pub fn scan_of(id: u64) -> ScanLineage {
    scan_lineage(id).unwrap_or(ScanLineage {
        scan: id,
        scale: 1.0,
    })
}

/// The scan hull `id` belongs to and its scale from the scan as imported; `None` when `id`
/// is not registered.
#[must_use]
pub fn scan_lineage(id: u64) -> Option<ScanLineage> {
    lineage_in(&registry(), id)
}

fn lineage_in(reg: &Registry, id: u64) -> Option<ScanLineage> {
    if let Some(found) = reg.derived.get(&id) {
        return Some(*found);
    }
    match reg.entries.get(&id)? {
        Entry::Root(_) | Entry::Edited(_) => Some(ScanLineage {
            scan: id,
            scale: 1.0,
        }),
        Entry::Scaled(copy) => {
            let root = lineage_in(reg, copy.root)?;
            Some(ScanLineage {
                scan: root.scan,
                scale: root.scale * copy.factor,
            })
        }
    }
}

/// Makes hull `new` (made from hull `from` by an inclusion edit) belong to the scan of `from`
/// at the same scale, and hands `new` back. A hull that is the scan itself (the plain hull
/// again) is left alone.
pub(super) fn inherit_scan(new: RoughBase, from: &RoughBase) -> RoughBase {
    let (RoughBase::Hull { id: new_id, .. }, RoughBase::Hull { id: from_id, .. }) = (&new, from)
    else {
        return new;
    };
    let mut reg = registry();
    if let Some(parent) = lineage_in(&reg, *from_id)
        && !(parent.scan == *new_id && (parent.scale - 1.0).abs() < f64::EPSILON)
    {
        reg.derived.entry(*new_id).or_insert(parent);
    }
    drop(reg);
    new
}
