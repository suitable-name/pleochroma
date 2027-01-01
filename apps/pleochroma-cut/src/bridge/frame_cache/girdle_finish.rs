//! Cached girdle-facet classification for the frosted (bruted) girdle toggle.
//!
//! `pleochroma::geometry::girdle::girdle_facet_finishes` walks every plane in the active
//! design to decide which ones are the girdle band -- cheap once, but the render loop
//! calls into whichever finish set is active many times per second, and the classified
//! band only ever changes when the design's own geometry does. [`GirdleFinishCache`]
//! recomputes only when `render_thread::hash_planes`'s key differs from the last call, the same
//! identity `bridge::frame_cache::guide_pass::GuideCache` keys on.

use crate::bridge::render_thread::hash_planes;
use pleochroma::{
    geometry::{
        girdle::{facet_finishes_with_frosted, girdle_facet_finishes},
        plane::GpuFacetPlane,
    },
    optics::raytracer::FacetFinish,
};

/// What the finishes of a design with authored frosting depend on.
#[derive(Debug)]
struct AuthoredKey {
    planes: u64,
    girdle_frosted: bool,
    frosted: Vec<u32>,
}

impl AuthoredKey {
    fn is(&self, planes: u64, girdle_frosted: bool, frosted: &[u32]) -> bool {
        self.planes == planes && self.girdle_frosted == girdle_frosted && self.frosted == frosted
    }
}

/// `key` starts `None`, so the first [`Self::ensure`] call populates `finishes` before anything
/// reads it.
#[derive(Debug, Default)]
pub struct GirdleFinishCache {
    key: Option<u64>,
    finishes: Vec<FacetFinish>,
    authored_key: Option<AuthoredKey>,
    /// The finishes for a design with authored frosting (see [`Self::ensure_with_frosted`]).
    authored: Vec<FacetFinish>,
    /// How often the band was classified.
    #[cfg(test)]
    runs: u32,
}

impl GirdleFinishCache {
    /// Creates an empty instance.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            key: None,
            finishes: Vec::new(),
            authored_key: None,
            authored: Vec::new(),
            #[cfg(test)]
            runs: 0,
        }
    }

    /// [`Self::ensure`] for a design with authored frosting: the frosted planes
    /// (`frosted`, indices into `planes`) are `Frosted` too, and the girdle band is
    /// `Frosted` as well when `girdle_frosted` is on. Recomputed only when the planes, the
    /// flag or the list change. A design without authored frosting uses [`Self::ensure`].
    pub fn ensure_with_frosted(
        &mut self,
        planes: &[GpuFacetPlane],
        girdle_frosted: bool,
        frosted: &[u32],
    ) -> &[FacetFinish] {
        let hash = hash_planes(planes);
        if !self
            .authored_key
            .as_ref()
            .is_some_and(|key| key.is(hash, girdle_frosted, frosted))
        {
            self.authored = facet_finishes_with_frosted(planes, girdle_frosted, frosted);
            self.authored_key = Some(AuthoredKey {
                planes: hash,
                girdle_frosted,
                frosted: frosted.to_vec(),
            });
            #[cfg(test)]
            {
                self.runs += 1;
            }
        }
        &self.authored
    }

    /// Returns the per-facet finishes for `planes` (girdle band `Frosted`, everything
    /// else `Polished`), reclassifying only when `planes`'s hash differs from the last
    /// call -- an unchanged design is a cache hit, costing nothing beyond the hash
    /// comparison.
    pub fn ensure(&mut self, planes: &[GpuFacetPlane]) -> &[FacetFinish] {
        let key = hash_planes(planes);
        if self.key != Some(key) {
            self.finishes = girdle_facet_finishes(planes);
            self.key = Some(key);
            #[cfg(test)]
            {
                self.runs += 1;
            }
        }
        &self.finishes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma::geometry::cuts::{STANDARD_ROUND_BRILLIANT_GIRDLE_FACETS, StandardGemCuts};

    #[test]
    fn ensure_matches_the_uncached_classification() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let mut cache = GirdleFinishCache::new();
        let cached = cache.ensure(&planes).to_vec();
        let direct = girdle_facet_finishes(&planes);
        assert_eq!(cached, direct);
        for i in STANDARD_ROUND_BRILLIANT_GIRDLE_FACETS {
            assert_eq!(cached[i], FacetFinish::Frosted, "index {i}");
        }
    }

    #[test]
    fn an_unchanged_stone_is_classified_once() {
        let round = StandardGemCuts::standard_round_brilliant();
        let emerald = StandardGemCuts::emerald_cut();
        let copy = round.clone();
        let mut cache = GirdleFinishCache::new();
        for (planes, runs) in [
            (&round, 1),
            (&round, 1),
            (&round, 1),
            (&copy, 1),
            (&emerald, 2),
            (&round, 3),
        ] {
            assert_eq!(cache.ensure(planes), girdle_facet_finishes(planes));
            assert_eq!(cache.runs, runs);
        }
    }

    #[test]
    fn a_changed_flag_or_frosted_list_classifies_again() {
        let round = StandardGemCuts::standard_round_brilliant();
        let emerald = StandardGemCuts::emerald_cut();
        let calls: [(&[GpuFacetPlane], bool, &[u32], u32); 5] = [
            (&round, false, &[1, 3], 1),
            (&round, false, &[1, 3], 1),
            (&round, true, &[1, 3], 2),
            (&round, true, &[1], 3),
            (&emerald, true, &[1], 4),
        ];
        let mut cache = GirdleFinishCache::new();
        for (call, (planes, girdle_frosted, frosted, runs)) in calls.into_iter().enumerate() {
            let finishes = cache.ensure_with_frosted(planes, girdle_frosted, frosted);
            assert_eq!(
                finishes,
                facet_finishes_with_frosted(planes, girdle_frosted, frosted),
                "call {call}"
            );
            if call == 0 {
                assert_eq!(finishes[1], FacetFinish::Frosted);
                assert_eq!(finishes[3], FacetFinish::Frosted);
            }
            assert_eq!(cache.runs, runs, "call {call}");
        }
        assert_eq!(cache.ensure(&round), girdle_facet_finishes(&round));
        assert_eq!(cache.runs, 5);
    }

    #[test]
    fn a_repeated_frosted_list_is_not_copied() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let mut cache = GirdleFinishCache::new();
        cache.ensure_with_frosted(&planes, true, &[1, 3]);
        let stored = |cache: &GirdleFinishCache| {
            cache
                .authored_key
                .as_ref()
                .expect("a key")
                .frosted
                .as_ptr()
        };
        let list = stored(&cache);
        let finishes = cache.authored.as_ptr();

        let again = Vec::from([1, 3]);
        cache.ensure_with_frosted(&planes, true, &again);
        assert_eq!(stored(&cache), list);
        assert_eq!(cache.authored.as_ptr(), finishes);
        assert_eq!(cache.runs, 1);

        cache.ensure_with_frosted(&planes, true, &[1]);
        assert_eq!(cache.authored_key.as_ref().expect("a key").frosted, [1]);
        assert_eq!(cache.runs, 2);
    }

    /// A design change (different plane set) must reclassify, not keep serving the
    /// previous design's stale finishes.
    #[test]
    fn ensure_reclassifies_when_the_design_changes() {
        let srb = StandardGemCuts::standard_round_brilliant();
        let emerald = StandardGemCuts::emerald_cut();
        let mut cache = GirdleFinishCache::new();
        let srb_finishes = cache.ensure(&srb).to_vec();
        let emerald_finishes = cache.ensure(&emerald).to_vec();
        assert_eq!(emerald_finishes, girdle_facet_finishes(&emerald));
        assert_ne!(
            srb_finishes.len(),
            emerald_finishes.len(),
            "SRB and emerald_cut have different plane counts, so a stale (un-reclassified) \
             result would show up as a length mismatch"
        );
    }
}
