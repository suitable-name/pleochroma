//! The render physics a fingerprint names: inclusions and play-of-color, the surface finish of
//! the facets and the abraded edge.
//!
//! Each key is `0` for a design that sets nothing, and then adds nothing to the fingerprint
//! text. A key is never `0` for anything set.

use pleochroma::optics::raytracer::surface::FacetingMachine;
use pleochroma_solid::mesh_cache::fnv1a_64;
use pleochroma_vault::model::surface_finish::StoredSurfaceFinish;

/// The three keys a fingerprint can carry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct EffectsKey {
    /// `;incl=<hash>`: the inclusion and play-of-color text the design's file states
    /// ([`Self::with_stored_inclusions`]).
    pub inclusions: u64,
    /// `;surf=<hash>`: the stored tier finishes with the faceting machine ([`Self::of_stored`]).
    pub surfaces: u64,
    /// `;edge=<hash>`: the stored abraded edge ([`Self::of_stored`]).
    pub edge: u64,
}

impl EffectsKey {
    /// A design that sets nothing.
    pub const NONE: Self = Self {
        inclusions: 0,
        surfaces: 0,
        edge: 0,
    };

    /// The keys of a library design's stored surface finish (`diagram_surface_finish` and
    /// `diagram_edge_abrasion`, both read from the design file at import), with the user's
    /// faceting machine: `0` for a design that states none, whatever the machine. A library
    /// scan reads only those rows, never the design file, so this is the key the scan and the
    /// writer of a library picture can both build; the inclusion key stays `0` here
    /// ([`Self::with_stored_inclusions`] adds it).
    #[must_use]
    pub fn of_stored(finish: &StoredSurfaceFinish, machine: &FacetingMachine) -> Self {
        let surfaces = if finish.tiers.is_empty() {
            0
        } else {
            fnv1a_64(format!("{machine:?}|{:?}", finish.tiers).bytes()).max(1)
        };
        let edge = finish
            .edge
            .as_ref()
            .filter(|edge| !edge.is_off())
            .map_or(0, |edge| fnv1a_64(format!("{edge:?}").bytes()).max(1));
        Self {
            inclusions: 0,
            surfaces,
            edge,
        }
    }

    /// `self` with the inclusion key of the choice text a library design's file states
    /// (`Database::diagram_inclusion_effects`); `0` for a design that states none. Like the
    /// surface keys, a library scan and the writer of a library picture both read this one row.
    #[must_use]
    pub fn with_stored_inclusions(mut self, text: Option<&str>) -> Self {
        self.inclusions = text.map_or(0, |text| fnv1a_64(text.bytes()).max(1));
        self
    }

    /// Appends the keys that are set, in the order `;incl=`, `;surf=`, `;edge=`.
    pub(super) fn append_to(&self, part: &mut String) {
        use std::fmt::Write as _;
        if self.inclusions != 0 {
            let _ = write!(part, ";incl={:016x}", self.inclusions);
        }
        if self.surfaces != 0 {
            let _ = write!(part, ";surf={:016x}", self.surfaces);
        }
        if self.edge != 0 {
            let _ = write!(part, ";edge={:016x}", self.edge);
        }
    }
}
