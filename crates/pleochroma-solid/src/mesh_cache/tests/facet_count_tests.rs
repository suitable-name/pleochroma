//! The refusal of a mesh with more facets than a facet id can number, through the build of a
//! cache entry and through the cache's status, with no large allocation: a count is enough.

use super::box_planes;
use crate::mesh_cache::{
    CacheEntry, CachedMesh, FacetCountError, MeshCache, Outcome, build_outcome,
    too_many_facets_sentence,
};
use glam::DVec3;
use pleochroma::geometry::stone_metrics::SolidMesh;

/// One more facet than a `u32` id can number, `None` where `usize` is too small to name it
/// (a 32-bit target, where such a mesh cannot exist); the skip is reported.
fn one_past_u32() -> Option<usize> {
    let count = usize::try_from(u64::from(u32::MAX) + 1).ok();
    if count.is_none() {
        pleochroma_vault::test_designs::report_skip(&format!(
            "{}: usize is too small to count more facets than a u32 id",
            std::thread::current()
                .name()
                .unwrap_or("a facet count test")
        ));
    }
    count
}

/// `CachedMesh::build` refuses a facet count past `u32` (a count that fits is not built here: it
/// would allocate a table per facet).
/// Fails if the check at the head of `build` is removed (the build would succeed).
#[test]
fn the_build_refuses_a_facet_count_past_u32() {
    let Some(too_many) = one_past_u32() else {
        return;
    };
    assert_eq!(
        CachedMesh::build(SolidMesh::default(), too_many).err(),
        Some(FacetCountError { facets: too_many })
    );
}

/// The same refusal when the count comes from a ring's own facet id, through `from_mesh`.
/// Fails if `build` ignored the ids of the rings and looked at the given count alone.
#[test]
fn from_mesh_refuses_a_ring_id_of_u32_max() {
    let Some(too_many) = one_past_u32() else {
        return;
    };
    let id = too_many - 1;
    let mesh = SolidMesh {
        rings: vec![(id, Vec::new())],
        ..SolidMesh::default()
    };
    assert_eq!(
        CachedMesh::from_mesh(mesh).err(),
        Some(FacetCountError { facets: too_many })
    );
}

/// A stone that closes but has more facets than a `u32` id gives the `TooManyFacets` outcome,
/// and the cache then reports the sentence for it and holds no mesh.
/// Fails if `build_outcome` mapped the refusal to anything else, or `status_message` named
/// another sentence for it.
#[test]
fn a_stone_with_too_many_facets_reads_as_the_too_many_facets_sentence() {
    let Some(too_many) = one_past_u32() else {
        return;
    };
    let widened: Vec<(DVec3, f64)> = box_planes(0.6)
        .iter()
        .map(|&(normal, offset)| (normal.as_dvec3(), f64::from(offset)))
        .collect();
    let outcome = build_outcome(&widened, &[], too_many, 0);
    assert!(matches!(outcome, Outcome::TooManyFacets), "{outcome:?}");
    let fitting = build_outcome(&widened, &[], widened.len(), 0);
    assert!(matches!(fitting, Outcome::Closed(_)), "{fitting:?}");

    let mut cache = MeshCache::default();
    cache.install(CacheEntry {
        key: 0,
        identity: Vec::new(),
        outcome,
    });
    assert_eq!(cache.status_message(), too_many_facets_sentence());
    assert_ne!(cache.status_message().len(), 0);
    assert!(cache.last_closed().is_none());
    assert!(cache.status().is_none(), "it is not a solid status");
}
