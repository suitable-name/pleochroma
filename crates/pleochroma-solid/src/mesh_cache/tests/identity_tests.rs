//! The cache's stone identity: the key stream, the hit check, the build-then-store order
//! and the `last_closed` rule.

use super::{box_planes, grooved_box, unbounded_planes};
use crate::{
    mesh_cache::{CachedMesh, MeshCache, fnv1a_64, hash_planes, planar_words, stone_bytes},
    preview::StoneGeometryBuf,
};
use glam::Vec3;
use pleochroma::geometry::ToolPrimitive;

/// FNV-1a 64 written out from its definition on its own: the offset basis, then for each
/// byte `hash ^= byte; hash *= 0x100_0000_01b3`. The prime is `2^40 + 0x1b3` and
/// `0x1b3 = 256 + 128 + 32 + 16 + 2 + 1`, so the product is spelled as shifts and adds
/// (mod `2^64`), not with the multiplication [`fnv1a_64`] uses.
fn fnv1a_by_shifts(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = (hash << 40)
            .wrapping_add(hash << 8)
            .wrapping_add(hash << 7)
            .wrapping_add(hash << 5)
            .wrapping_add(hash << 4)
            .wrapping_add(hash << 1)
            .wrapping_add(hash);
    }
    hash
}

/// The key of a stone is the FNV-1a 64 of an exactly known stream. The reference above is
/// first checked against the published vectors, then the key of the plane `x <= 0.5` is
/// compared with the hash of its stream written out by hand: the plane count `1` and the
/// tool count `0` as little-endian `u64`, then the words `(1.0, 0.0, 0.0, 0.5)` as the
/// little-endian bits of the `f32`s (`1.0 = 0x3f80_0000`, `0.5 = 0x3f00_0000`).
///
/// Fails if the key hashed another stream (a different word order, byte order or counts)
/// or if the hash function changed.
#[test]
fn the_key_of_a_known_stone_is_the_fnv_hash_of_its_hand_written_stream() {
    assert_eq!(fnv1a_by_shifts(b""), 0xcbf2_9ce4_8422_2325);
    assert_eq!(fnv1a_by_shifts(b"a"), 0xaf63_dc4c_8601_ec8c);
    assert_eq!(fnv1a_by_shifts(b"foobar"), 0x8594_4171_f739_67e8);

    let stream: [u8; 32] = [
        1, 0, 0, 0, 0, 0, 0, 0, // one plane
        0, 0, 0, 0, 0, 0, 0, 0, // no tool
        0x00, 0x00, 0x80, 0x3f, // nx = 1.0
        0x00, 0x00, 0x00, 0x00, // ny = 0.0
        0x00, 0x00, 0x00, 0x00, // nz = 0.0
        0x00, 0x00, 0x00, 0x3f, // offset = 0.5
    ];
    let planes = [(Vec3::X, 0.5_f32)];
    let key = hash_planes(&planes, 0);
    assert_eq!(key, fnv1a_by_shifts(&stream));
    assert_eq!(key, fnv1a_64(stream));
    assert_eq!(StoneGeometryBuf::from_halfspaces(&planes).cache_key(), key);
    // The stone with no plane and no tool is sixteen zero bytes.
    assert_eq!(hash_planes(&[], 0), fnv1a_by_shifts(&[0; 16]));
}

/// One tool is 80 bytes, the size of five planes: their words can be the same bytes. The
/// counts at the head of the stream keep the two stones apart. Fails if the key hashed the
/// plane bytes and the tool bytes without the counts.
#[test]
fn five_planes_and_one_tool_of_the_same_bytes_are_different_stones() {
    let zero_tool = ToolPrimitive {
        kind: 0,
        sweep_kind: 0,
        pad: [0; 2],
        origin: [0.0; 4],
        axis: [0.0; 4],
        profile: [0.0; 4],
        sweep_dir: [0.0; 4],
    };
    let planes = StoneGeometryBuf::from_halfspaces(&[(Vec3::ZERO, 0.0); 5]);
    let tool = StoneGeometryBuf {
        tools: vec![zero_tool],
        ..StoneGeometryBuf::from_halfspaces(&[])
    };
    let planes_bytes: Vec<u8> = planes.identity_bytes().collect();
    let tool_bytes: Vec<u8> = tool.identity_bytes().collect();
    assert_eq!(
        planes_bytes[16..],
        tool_bytes[16..],
        "the premise: both are 80 zero bytes after the counts"
    );
    assert_ne!(planes.cache_key(), tool.cache_key());
}

/// The same planes again are a hit by identity: no second build, and the very mesh the first
/// call built. Fails if a hit rebuilt (an equal mesh would pass a vertex count).
#[test]
fn identical_planes_are_a_hit_by_identity() {
    let mut cache = MeshCache::default();
    let planes = box_planes(0.6);
    let first = std::ptr::from_ref(cache.get_or_build(&planes).unwrap());
    assert_eq!(cache.build_count(), 1);
    let second = cache.get_or_build(&planes).unwrap();
    assert!(std::ptr::eq(second, first));
    assert_eq!(cache.build_count(), 1, "the second call built nothing");
    let _ = cache.get_or_build(&box_planes(0.9));
    assert_eq!(cache.build_count(), 2, "other planes build");
}

/// FNV-1a 64 known answers (the published test vectors), so the hash can never drift
/// and silently change every key.
#[test]
fn fnv1a_64_matches_the_published_test_vectors() {
    assert_eq!(fnv1a_64([]), 0xcbf2_9ce4_8422_2325);
    assert_eq!(fnv1a_64(*b"a"), 0xaf63_dc4c_8601_ec8c);
    assert_eq!(fnv1a_64(*b"foobar"), 0x8594_4171_f739_67e8);
}

/// The stream starts with the plane and tool counts: the same words under different
/// counts are different stones.
#[test]
fn the_key_stream_starts_with_the_counts() {
    let planes = box_planes(0.6);
    let bytes: Vec<u8> = stone_bytes(planar_words(&planes), &[], 0).collect();
    assert_eq!(bytes[..8], 6u64.to_le_bytes());
    assert_eq!(bytes[8..16], 0u64.to_le_bytes());
    assert_eq!(bytes.len(), 16 + 6 * 16);

    let grooved = grooved_box();
    let grooved_bytes: Vec<u8> = grooved.identity_bytes().collect();
    assert_eq!(grooved_bytes[8..16], 1u64.to_le_bytes());
    // Dropping the last plane and keeping the rest of the words is another stone.
    let mut fewer = planes.clone();
    fewer.pop();
    assert_ne!(hash_planes(&fewer, 0), hash_planes(&planes, 0));
    assert_eq!(hash_planes(&planes, 0), fnv1a_64(bytes));
}

/// The preform count is part of the stone's identity (it changes which plane owns a
/// shared face), and `0` leaves the stream, so the planar key, unchanged.
#[test]
fn the_preform_count_is_part_of_the_key_and_zero_is_not() {
    let planes = box_planes(0.6);
    let plain: Vec<u8> = stone_bytes(planar_words(&planes), &[], 0).collect();
    let owned: Vec<u8> = stone_bytes(planar_words(&planes), &[], 6).collect();
    assert_eq!(plain.len(), 16 + 6 * 16);
    assert_eq!(owned[..plain.len()], plain[..]);
    assert_eq!(owned[plain.len()..], 6u64.to_le_bytes());
    assert_ne!(hash_planes(&planes, 0), hash_planes(&planes, 6));

    let geometry = StoneGeometryBuf::from_halfspaces(&planes).with_preform_planes(6);
    assert_eq!(geometry.cache_key(), hash_planes(&planes, 6));
    assert_ne!(
        geometry.cache_key(),
        StoneGeometryBuf::from_halfspaces(&planes).cache_key()
    );
}

/// A cut plane lying in a preform wall owns that face when the cache is told the preform
/// count; the same planes under the plain rule give the face to the preform plane, and the
/// two builds do not share a cache slot.
#[test]
fn a_cut_in_a_preform_wall_owns_the_face_only_with_the_preform_count() {
    let mut planes = box_planes(0.6);
    // The +X wall of `box_planes` is at 1.0: the cut lies in it.
    planes.push((Vec3::X, 1.0));
    let ids =
        |mesh: &CachedMesh| -> Vec<usize> { mesh.mesh.rings.iter().map(|(id, _)| *id).collect() };
    let mut cache = MeshCache::default();
    let plain = ids(cache.get_or_build(&planes).unwrap());
    assert!(
        plain.contains(&0) && !plain.contains(&6),
        "plain: {plain:?}"
    );
    let owned = ids(cache.get_or_build_with_preform(&planes, 6).unwrap());
    assert!(
        owned.contains(&6) && !owned.contains(&0),
        "owned: {owned:?}"
    );
    assert_eq!(cache.build_count(), 2, "the count is part of the slot");
    // The geometry path carries the count the same way.
    let geometry = StoneGeometryBuf::from_halfspaces(&planes).with_preform_planes(6);
    let carried = ids(cache.get_or_build_geometry(&geometry).unwrap());
    assert_eq!(carried, owned);
}

/// A hit needs the stored stone, not only the key: a wrong caller key that happens to
/// equal the stored one still rebuilds.
#[test]
fn a_colliding_key_of_another_stone_does_not_return_the_stored_mesh() {
    let mut cache = MeshCache::default();
    let narrow = StoneGeometryBuf::from_halfspaces(&box_planes(0.6));
    let wide = StoneGeometryBuf::from_halfspaces(&box_planes(0.9));
    let narrow_radius = cache
        .get_or_build_geometry_keyed(narrow.cache_key(), &narrow)
        .unwrap()
        .bounding_radius();
    // The wide stone claims the narrow stone's key.
    let wide_radius = cache
        .get_or_build_geometry_keyed(narrow.cache_key(), &wide)
        .unwrap()
        .bounding_radius();
    assert!(
        wide_radius > narrow_radius,
        "the colliding key must not hand back the narrow stone's mesh"
    );
    // And the narrow stone, asked again under its own key, is rebuilt, not mistaken
    // for the wide one the slot now holds.
    let again = cache
        .get_or_build_geometry_keyed(narrow.cache_key(), &narrow)
        .unwrap()
        .bounding_radius();
    assert!((again - narrow_radius).abs() < 1e-12);
}

/// A build that panics must not leave the cache keyed to a stone it never built.
#[test]
fn a_panicking_build_leaves_the_cache_as_it_was() {
    let mut cache = MeshCache::default();
    let planes = box_planes(0.6);
    let before = std::ptr::from_ref(cache.get_or_build(&planes).unwrap());

    let other = box_planes(0.9);
    let attempt = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = cache.lookup_or_build(
            hash_planes(&other, 0),
            stone_bytes(planar_words(&other), &[], 0),
            || panic!("the build failed"),
        );
    }));
    assert!(attempt.is_err(), "the injected build panicked");

    let after = cache.get_or_build(&planes).unwrap();
    assert!(
        std::ptr::eq(after, before),
        "the stored stone is still the current entry, not rebuilt"
    );
    // The stone whose build panicked is built normally on the next call: its own mesh, not
    // the old one under its key (the wide box reaches farther than the narrow one).
    let narrow_radius = cache.get_or_build(&planes).unwrap().bounding_radius();
    let builds = cache.build_count();
    let wide_radius = cache.get_or_build(&other).unwrap().bounding_radius();
    assert!(
        wide_radius > narrow_radius,
        "{wide_radius} vs {narrow_radius}"
    );
    assert_eq!(cache.build_count(), builds + 1, "built again, not a hit");
}

/// `last_closed` is the last mesh that closed, the current one included, and only
/// `clear` forgets it.
#[test]
fn last_closed_is_the_current_mesh_until_one_fails_and_clear_forgets_it() {
    let mut cache = MeshCache::default();
    assert!(cache.last_closed().is_none());
    let current = std::ptr::from_ref(cache.get_or_build(&box_planes(0.6)).unwrap());
    assert!(
        std::ptr::eq(cache.last_closed().unwrap(), current),
        "the current closed mesh is the last closed one"
    );
    // A newer closed build replaces it.
    let newer = std::ptr::from_ref(cache.get_or_build(&box_planes(0.9)).unwrap());
    assert!(std::ptr::eq(cache.last_closed().unwrap(), newer));
    // A failure keeps the newer one, and a second failure still does.
    assert!(cache.get_or_build(&unbounded_planes()).is_none());
    assert!(std::ptr::eq(cache.last_closed().unwrap(), newer));
    let other_unbounded = [(Vec3::Y, 1.0), (Vec3::NEG_Y, 1.0)];
    assert!(cache.get_or_build(&other_unbounded).is_none());
    assert!(std::ptr::eq(cache.last_closed().unwrap(), newer));

    cache.clear();
    assert!(cache.last_closed().is_none());
    assert!(cache.status().is_none());
    assert_eq!(cache.status_message(), "");
    assert!(cache.get_or_build(&box_planes(0.6)).is_some());
}
