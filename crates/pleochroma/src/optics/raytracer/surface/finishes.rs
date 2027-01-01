//! Reconcile legacy facet finishes with the structured surface words for an immutable scene.

use std::borrow::Cow;

use super::{SurfaceScene, facet_surface::FacetSurface};
use crate::optics::raytracer::camera::FacetFinish;

/// The effective finish list and surface flags for the active facet IDs of a scene.
///
/// Ground surface words and legacy frosting both report `Frosted` to coarse consumers.
/// The original surface words supply the lobe parameters. A legacy frosted finish takes
/// precedence over a rough polish on that facet.
#[derive(Clone, Debug)]
pub struct PreparedSurface<'a, 's> {
    finishes: Cow<'a, [FacetFinish]>,
    surface: SurfaceScene<'s>,
    flags: SurfaceFlags,
}

/// What the resolved scene contains, one bit per fact.
#[derive(Clone, Copy, Debug)]
struct SurfaceFlags(u8);

impl SurfaceFlags {
    /// Some facet uses a ground lobe.
    const FROSTED: u8 = 1;
    /// Some unfrosted facet has rough polish.
    const ROUGH_POLISH: u8 = 2;
    /// The scene lists a structured surface word.
    const SURFACE_WORDS: u8 = 4;
    /// No facet or edge departs from an ideal polish.
    const IDEAL: u8 = 8;

    const fn has(self, bit: u8) -> bool {
        self.0 & bit != 0
    }

    const fn with(self, bit: u8) -> Self {
        Self(self.0 | bit)
    }
}

impl PreparedSurface<'static, 'static> {
    /// The finish policy of a scene that is known to have ideal facets and edges.
    pub(crate) const IDEAL: Self = Self {
        finishes: Cow::Borrowed(&[]),
        surface: SurfaceScene::IDEAL,
        flags: SurfaceFlags(SurfaceFlags::IDEAL),
    };
}

impl<'a, 's> PreparedSurface<'a, 's> {
    /// Resolve the scene once, using only the entries addressable by its planes and tools.
    #[must_use]
    pub fn new(
        finishes: &'a [FacetFinish],
        mut surface: SurfaceScene<'s>,
        facet_count: usize,
    ) -> Self {
        let finishes = &finishes[..finishes.len().min(facet_count)];
        surface.facet_surfaces =
            &surface.facet_surfaces[..surface.facet_surfaces.len().min(facet_count)];
        let mut flags = SurfaceFlags(0);
        let mut merged = None;
        #[cfg(test)]
        let mut legacy_reads = 0;
        for finish in finishes {
            #[cfg(test)]
            {
                legacy_reads += 1;
            }
            if *finish == FacetFinish::Frosted {
                flags = flags.with(SurfaceFlags::FROSTED);
                break;
            }
        }
        for (index, word) in surface.facet_surfaces.iter().enumerate() {
            if word.is_ideal() {
                continue;
            }
            flags = flags.with(SurfaceFlags::SURFACE_WORDS);
            let legacy_frost = finishes.get(index) == Some(&FacetFinish::Frosted);
            if word.is_ground() {
                flags = flags.with(SurfaceFlags::FROSTED);
                if !legacy_frost {
                    let entries = merged.get_or_insert_with(|| {
                        let len = finishes.len().max(surface.facet_surfaces.len());
                        let mut entries = Vec::with_capacity(len);
                        entries.extend_from_slice(finishes);
                        entries.resize(len, FacetFinish::default());
                        entries
                    });
                    entries[index] = FacetFinish::Frosted;
                }
            } else if !legacy_frost {
                flags = flags.with(SurfaceFlags::ROUGH_POLISH);
            }
        }
        if !flags.has(SurfaceFlags::FROSTED | SurfaceFlags::ROUGH_POLISH) && !surface.edge.active()
        {
            flags = flags.with(SurfaceFlags::IDEAL);
        }
        #[cfg(test)]
        record_resolution(
            legacy_reads + surface.facet_surfaces.len(),
            merged.as_ref().map(Vec::capacity),
        );
        Self {
            finishes: merged.map_or(Cow::Borrowed(finishes), Cow::Owned),
            surface,
            flags,
        }
    }

    /// The canonical coarse finishes, indexed by facet ID.
    #[must_use]
    pub fn finishes(&self) -> &[FacetFinish] {
        &self.finishes
    }

    /// The structured surface settings, with the table clipped to active facets.
    #[must_use]
    pub const fn surface(&self) -> SurfaceScene<'s> {
        self.surface
    }

    /// Whether any facet uses a ground lobe.
    #[must_use]
    pub const fn has_frosted(&self) -> bool {
        self.flags.has(SurfaceFlags::FROSTED)
    }

    /// Whether any unfrosted facet has rough polish.
    #[must_use]
    pub const fn has_rough_polish(&self) -> bool {
        self.flags.has(SurfaceFlags::ROUGH_POLISH)
    }

    /// Whether any facet or edge departs from an ideal polish.
    #[must_use]
    pub const fn is_ideal(&self) -> bool {
        self.flags.has(SurfaceFlags::IDEAL)
    }

    /// Whether the edge or the structured table can use GPU material surface parameters.
    #[must_use]
    pub fn uses_surface_parameters(&self) -> bool {
        self.flags.has(SurfaceFlags::SURFACE_WORDS) || self.surface.edge.active()
    }

    /// Whether any facet or edge can use the ground event kernel.
    #[must_use]
    pub fn needs_ground_arm(&self) -> bool {
        self.flags.has(SurfaceFlags::FROSTED) || self.surface.edge.ground_active()
    }

    pub(crate) fn into_finishes(self) -> Cow<'a, [FacetFinish]> {
        self.finishes
    }
}

/// Report all ground surface words as `FacetFinish::Frosted` while retaining the other finishes.
/// Returns a borrow when the coarse finishes already describe every ground facet.
#[must_use]
pub fn merged_facet_finishes<'a>(
    finishes: &'a [FacetFinish],
    surfaces: &[FacetSurface],
) -> Cow<'a, [FacetFinish]> {
    PreparedSurface::new(
        finishes,
        SurfaceScene {
            facet_surfaces: surfaces,
            ..SurfaceScene::IDEAL
        },
        usize::MAX,
    )
    .into_finishes()
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct FinishWork {
    pub(crate) resolutions: usize,
    pub(crate) scanned_entries: usize,
    pub(crate) allocations: usize,
    pub(crate) peak_bytes: usize,
}

#[cfg(test)]
thread_local! {
    static FINISH_WORK: std::cell::Cell<FinishWork> = const {
        std::cell::Cell::new(FinishWork { resolutions: 0, scanned_entries: 0, allocations: 0, peak_bytes: 0 })
    };
}

#[cfg(test)]
fn record_resolution(scanned_entries: usize, merged_capacity: Option<usize>) {
    FINISH_WORK.with(|cell| {
        let mut work = cell.get();
        work.resolutions += 1;
        work.scanned_entries += scanned_entries;
        if let Some(capacity) = merged_capacity {
            work.allocations += 1;
            work.peak_bytes = work
                .peak_bytes
                .max(capacity * std::mem::size_of::<FacetFinish>());
        }
        cell.set(work);
    });
}

#[cfg(test)]
pub(crate) fn take_finish_work() -> FinishWork {
    FINISH_WORK.with(std::cell::Cell::take)
}
