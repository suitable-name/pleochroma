//! Refractive-index range tests: the index and stone keys, the bound searches, the text forms
//! and the calibration switch.

use super::*;
use pleochroma::geometry::{GpuFacetPlane, StoneGeometry, cuts::StandardGemCuts};

mod pose_rows;

/// The index key rounds to ten-thousandths: a typed index is exact, a different material
/// differs, and a hair of float noise does not; a NaN index keys as zero.
#[test]
fn the_index_key_is_in_ten_thousandths() {
    assert_eq!(n0_key(1.77), 17_700);
    assert_eq!(n0_key(1.770_000_000_1), n0_key(1.77));
    assert_ne!(n0_key(1.54), n0_key(1.7));
    assert_eq!(n0_key(1.5446), 15_446);
    assert_eq!(n0_key(f64::NAN), 0);
    assert_eq!(n0_key(2.6999), 26_999);
}

/// One plane `x <= 0.5`, whose four words `(1.0, 0.0, 0.0, 0.5)` have known bit patterns.
fn one_plane() -> Vec<GpuFacetPlane> {
    vec![GpuFacetPlane {
        normal: [1.0, 0.0, 0.0],
        d: -0.5,
    }]
}

/// Standard round brilliant, in cutting order. Each row is (nx, ny, nz, mast).
/// Compute in f64 with azimuth 2π * tooth / 96, radial component sin(|angle|)
/// and vertical component ±cos(angle). The eight mains start at 0, stars at 6,
/// breaks at each main ±1 (95 first), and the girdle steps by 6 from 0.
/// Replace magnitudes below 1e-14 with +0 and round each coordinate once to f32.
/// Freeze the words here so the byte pins do not depend on the target's trig.
const BRILLIANT: [[u32; 4]; 74] = [
    // Table
    [0x0000_0000, 0x3f80_0000, 0x0000_0000, 0x3ea3_d70a],
    // Stars, 15°
    [0x3e74_db40, 0x3f77_46ea, 0x3dca_d881, 0x3ee6_6666],
    [0x3dca_d881, 0x3f77_46ea, 0x3e74_db40, 0x3ee6_6666],
    [0xbdca_d881, 0x3f77_46ea, 0x3e74_db40, 0x3ee6_6666],
    [0xbe74_db40, 0x3f77_46ea, 0x3dca_d881, 0x3ee6_6666],
    [0xbe74_db40, 0x3f77_46ea, 0xbdca_d881, 0x3ee6_6666],
    [0xbdca_d881, 0x3f77_46ea, 0xbe74_db40, 0x3ee6_6666],
    [0x3dca_d881, 0x3f77_46ea, 0xbe74_db40, 0x3ee6_6666],
    [0x3e74_db40, 0x3f77_46ea, 0xbdca_d881, 0x3ee6_6666],
    // Crown mains, 34.5°
    [0x3f11_0000, 0x3f52_f9ef, 0x0000_0000, 0x3f17_0a3d],
    [0x3ecd_0f9b, 0x3f52_f9ef, 0x3ecd_0f9b, 0x3f17_0a3d],
    [0x0000_0000, 0x3f52_f9ef, 0x3f11_0000, 0x3f17_0a3d],
    [0xbecd_0f9b, 0x3f52_f9ef, 0x3ecd_0f9b, 0x3f17_0a3d],
    [0xbf11_0000, 0x3f52_f9ef, 0x0000_0000, 0x3f17_0a3d],
    [0xbecd_0f9b, 0x3f52_f9ef, 0xbecd_0f9b, 0x3f17_0a3d],
    [0x0000_0000, 0x3f52_f9ef, 0xbf11_0000, 0x3f17_0a3d],
    [0x3ecd_0f9b, 0x3f52_f9ef, 0xbecd_0f9b, 0x3f17_0a3d],
    // Upper breaks, 41°
    [0x3f27_976e, 0x3f41_34a6, 0xbd2f_c0a1, 0x3f2b_851f],
    [0x3f27_976e, 0x3f41_34a6, 0x3d2f_c0a1, 0x3f2b_851f],
    [0x3efc_8b6f, 0x3f41_34a6, 0x3edd_79c9, 0x3f2b_851f],
    [0x3edd_79c9, 0x3f41_34a6, 0x3efc_8b6f, 0x3f2b_851f],
    [0x3d2f_c0a1, 0x3f41_34a6, 0x3f27_976e, 0x3f2b_851f],
    [0xbd2f_c0a1, 0x3f41_34a6, 0x3f27_976e, 0x3f2b_851f],
    [0xbedd_79c9, 0x3f41_34a6, 0x3efc_8b6f, 0x3f2b_851f],
    [0xbefc_8b6f, 0x3f41_34a6, 0x3edd_79c9, 0x3f2b_851f],
    [0xbf27_976e, 0x3f41_34a6, 0x3d2f_c0a1, 0x3f2b_851f],
    [0xbf27_976e, 0x3f41_34a6, 0xbd2f_c0a1, 0x3f2b_851f],
    [0xbefc_8b6f, 0x3f41_34a6, 0xbedd_79c9, 0x3f2b_851f],
    [0xbedd_79c9, 0x3f41_34a6, 0xbefc_8b6f, 0x3f2b_851f],
    [0xbd2f_c0a1, 0x3f41_34a6, 0xbf27_976e, 0x3f2b_851f],
    [0x3d2f_c0a1, 0x3f41_34a6, 0xbf27_976e, 0x3f2b_851f],
    [0x3edd_79c9, 0x3f41_34a6, 0xbefc_8b6f, 0x3f2b_851f],
    [0x3efc_8b6f, 0x3f41_34a6, 0xbedd_79c9, 0x3f2b_851f],
    // Girdle, 90°
    [0x3f80_0000, 0x0000_0000, 0x0000_0000, 0x3f80_0000],
    [0x3f6c_835e, 0x0000_0000, 0x3ec3_ef15, 0x3f80_0000],
    [0x3f35_04f3, 0x0000_0000, 0x3f35_04f3, 0x3f80_0000],
    [0x3ec3_ef15, 0x0000_0000, 0x3f6c_835e, 0x3f80_0000],
    [0x0000_0000, 0x0000_0000, 0x3f80_0000, 0x3f80_0000],
    [0xbec3_ef15, 0x0000_0000, 0x3f6c_835e, 0x3f80_0000],
    [0xbf35_04f3, 0x0000_0000, 0x3f35_04f3, 0x3f80_0000],
    [0xbf6c_835e, 0x0000_0000, 0x3ec3_ef15, 0x3f80_0000],
    [0xbf80_0000, 0x0000_0000, 0x0000_0000, 0x3f80_0000],
    [0xbf6c_835e, 0x0000_0000, 0xbec3_ef15, 0x3f80_0000],
    [0xbf35_04f3, 0x0000_0000, 0xbf35_04f3, 0x3f80_0000],
    [0xbec3_ef15, 0x0000_0000, 0xbf6c_835e, 0x3f80_0000],
    [0x0000_0000, 0x0000_0000, 0xbf80_0000, 0x3f80_0000],
    [0x3ec3_ef15, 0x0000_0000, 0xbf6c_835e, 0x3f80_0000],
    [0x3f35_04f3, 0x0000_0000, 0xbf35_04f3, 0x3f80_0000],
    [0x3f6c_835e, 0x0000_0000, 0xbec3_ef15, 0x3f80_0000],
    // Pavilion mains, -41°
    [0x3f27_f37c, 0xbf41_34a6, 0x0000_0000, 0x3f2b_851f],
    [0x3eed_84cc, 0xbf41_34a6, 0x3eed_84cc, 0x3f2b_851f],
    [0x0000_0000, 0xbf41_34a6, 0x3f27_f37c, 0x3f2b_851f],
    [0xbeed_84cc, 0xbf41_34a6, 0x3eed_84cc, 0x3f2b_851f],
    [0xbf27_f37c, 0xbf41_34a6, 0x0000_0000, 0x3f2b_851f],
    [0xbeed_84cc, 0xbf41_34a6, 0xbeed_84cc, 0x3f2b_851f],
    [0x0000_0000, 0xbf41_34a6, 0xbf27_f37c, 0x3f2b_851f],
    [0x3eed_84cc, 0xbf41_34a6, 0xbeed_84cc, 0x3f2b_851f],
    // Lower breaks, -42.5°
    [0x3f2c_94af, 0xbf3c_be35, 0xbd34_fc14, 0x3f2e_147b],
    [0x3f2c_94af, 0xbf3c_be35, 0x3d34_fc14, 0x3f2e_147b],
    [0x3f02_0811, 0xbf3c_be35, 0x3ee4_11b4, 0x3f2e_147b],
    [0x3ee4_11b4, 0xbf3c_be35, 0x3f02_0811, 0x3f2e_147b],
    [0x3d34_fc14, 0xbf3c_be35, 0x3f2c_94af, 0x3f2e_147b],
    [0xbd34_fc14, 0xbf3c_be35, 0x3f2c_94af, 0x3f2e_147b],
    [0xbee4_11b4, 0xbf3c_be35, 0x3f02_0811, 0x3f2e_147b],
    [0xbf02_0811, 0xbf3c_be35, 0x3ee4_11b4, 0x3f2e_147b],
    [0xbf2c_94af, 0xbf3c_be35, 0x3d34_fc14, 0x3f2e_147b],
    [0xbf2c_94af, 0xbf3c_be35, 0xbd34_fc14, 0x3f2e_147b],
    [0xbf02_0811, 0xbf3c_be35, 0xbee4_11b4, 0x3f2e_147b],
    [0xbee4_11b4, 0xbf3c_be35, 0xbf02_0811, 0x3f2e_147b],
    [0xbd34_fc14, 0xbf3c_be35, 0xbf2c_94af, 0x3f2e_147b],
    [0x3d34_fc14, 0xbf3c_be35, 0xbf2c_94af, 0x3f2e_147b],
    [0x3ee4_11b4, 0xbf3c_be35, 0xbf02_0811, 0x3f2e_147b],
    [0x3f02_0811, 0xbf3c_be35, 0xbee4_11b4, 0x3f2e_147b],
    // Culet
    [0x0000_0000, 0xbf80_0000, 0x0000_0000, 0x3f61_47ae],
];

fn reference_brilliant() -> [GpuFacetPlane; 74] {
    BRILLIANT.map(|row| {
        let [x, y, z, mast] = row.map(f32::from_bits);
        GpuFacetPlane {
            normal: [x, y, z],
            d: -mast,
        }
    })
}

/// The live cut evaluates angles in f32 and normalizes its normals. With unit
/// roundoff u = EPSILON / 2, three roundings in an azimuth below 2π cost
/// at most 19u radians. Allow another 13u for tilt, trig, products and
/// normalization. Absolute error also covers components close to zero.
#[test]
fn the_live_brilliant_matches_the_reference_in_cutting_order() {
    let live = StandardGemCuts::standard_round_brilliant();
    let reference = reference_brilliant();
    assert_eq!(live.len(), reference.len());
    for (index, (actual, expected)) in live.iter().zip(reference).enumerate() {
        assert_eq!(actual.d.to_bits(), expected.d.to_bits(), "mast {index}");
        for (a, b) in actual.normal.into_iter().zip(expected.normal) {
            assert!(
                (a - b).abs() <= 16.0 * f32::EPSILON,
                "plane {index}: {a} vs {b}"
            );
        }
    }
}

/// FNV-1a 64 from its definition, with the prime `2^40 + 0x1b3` spelled as shifts and adds
/// (mod `2^64`): an independent reference for [`fnv1a_64`].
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

/// The documented key stream written out by hand, independent of the production builder:
/// the tag, the plane and tool counts as little-endian `u64`, every plane's words
/// `(nx, ny, nz, m)` as the little-endian bits of the `f32`s, every tool's words and floats
/// in `ToolPrimitive`'s field order, then the frosted facet indices as little-endian `u64`s
/// (their count, then each index ascending).
fn hand_stream(stone: FinishedStone<'_>) -> Vec<u8> {
    fn count(len: usize) -> [u8; 8] {
        u64::try_from(len)
            .expect("a stone has fewer facets than a u64 can count")
            .to_le_bytes()
    }
    let geom = stone.geometry();
    let mut bytes = b"pleochroma.ri-range.v1".to_vec();
    bytes.extend_from_slice(&count(geom.planes.len()));
    bytes.extend_from_slice(&count(geom.tools.len()));
    for plane in geom.planes {
        for word in [plane.normal[0], plane.normal[1], plane.normal[2], -plane.d] {
            bytes.extend_from_slice(&word.to_bits().to_le_bytes());
        }
    }
    for tool in geom.tools {
        for word in [tool.kind, tool.sweep_kind, tool.pad[0], tool.pad[1]] {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        for value in tool
            .origin
            .into_iter()
            .chain(tool.axis)
            .chain(tool.profile)
            .chain(tool.sweep_dir)
        {
            bytes.extend_from_slice(&value.to_bits().to_le_bytes());
        }
    }
    let frosted: Vec<usize> = stone
        .finishes()
        .iter()
        .enumerate()
        .filter(|(_, finish)| **finish == FacetFinish::Frosted)
        .map(|(index, _)| index)
        .collect();
    bytes.extend_from_slice(&count(frosted.len()));
    for index in frosted {
        bytes.extend_from_slice(&count(index));
    }
    bytes
}

/// The stored key is the FNV-1a 64 of the documented stream: checked against the hand-built
/// stream of the live brilliant and pinned for the reference brilliant and the one-plane stone
/// `x <= 0.5` (tag, plane count 1, tool count 0, the words `1.0`, `0.0`, `0.0`, `0.5`, no
/// frosted facet).
#[test]
fn the_stored_key_is_a_fixed_hash_of_a_known_stream() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let stone = FinishedStone::polished(StoneGeometry::planes_only(&planes));
    let stream = hand_stream(stone);
    assert!(stream.starts_with(b"pleochroma.ri-range.v1"));
    assert_eq!(stored_key(stone), fnv1a_by_shifts(&stream));
    assert_eq!(stored_key(stone), fnv1a_64(stream.iter().copied()));
    let one = one_plane();
    let one_stone = FinishedStone::polished(StoneGeometry::planes_only(&one));
    assert_eq!(stored_key(one_stone), 0x9df3_7809_d497_9c64);

    let mut reference = reference_brilliant();
    let polished = FinishedStone::polished(StoneGeometry::planes_only(&reference));
    let expected = 0x5b02_99b8_c2a6_e512;
    assert_eq!(fnv1a_by_shifts(&hand_stream(polished)), expected);
    assert_eq!(stored_key(polished), expected);

    reference.swap(1, 2);
    let reordered = FinishedStone::polished(StoneGeometry::planes_only(&reference));
    assert_ne!(stored_key(reordered), expected);
}

/// A frosted facet moves the stored key, and only the frosted positions count: a list that
/// stops after the last frosted facet gives the same key.
#[test]
fn frosting_moves_the_stored_key() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let polished = FinishedStone::polished(StoneGeometry::planes_only(&planes));
    let mut finishes = vec![FacetFinish::Polished; planes.len()];
    finishes[3] = FacetFinish::Frosted;
    let frosted = FinishedStone::new(StoneGeometry::planes_only(&planes), &finishes);
    assert_ne!(stored_key(frosted), stored_key(polished));
    let mut same = vec![FacetFinish::Polished; planes.len()];
    same[3] = FacetFinish::Frosted;
    let again = FinishedStone::new(StoneGeometry::planes_only(&planes), &same);
    assert_eq!(stored_key(again), stored_key(frosted));
    let short: Vec<FacetFinish> = finishes.split_at(4).0.to_vec();
    let short_stone = FinishedStone::new(StoneGeometry::planes_only(&planes), &short);
    assert_eq!(stored_key(short_stone), stored_key(frosted));
    let mut other = vec![FacetFinish::Polished; planes.len()];
    other[4] = FacetFinish::Frosted;
    let elsewhere = FinishedStone::new(StoneGeometry::planes_only(&planes), &other);
    assert_ne!(stored_key(elsewhere), stored_key(frosted));
}

/// The cache key is the documented stream, then the index key as little-endian `i64`,
/// then the calibrated threshold version as little-endian `u32`.
#[test]
fn the_threshold_version_moved_with_the_stored_key() {
    assert_eq!(THRESHOLD_VERSION, 4);
    let planes = StandardGemCuts::standard_round_brilliant();
    let stone = FinishedStone::polished(StoneGeometry::planes_only(&planes));
    let mut stream = hand_stream(stone);
    stream.extend_from_slice(&n0_key(1.77).to_le_bytes());
    stream.extend_from_slice(&4_u32.to_le_bytes());
    assert_eq!(cache_key(stone, 1.77), fnv1a_by_shifts(&stream));
    let one = one_plane();
    let one_stone = FinishedStone::polished(StoneGeometry::planes_only(&one));
    let mut one_stream = hand_stream(one_stone);
    one_stream.extend_from_slice(&n0_key(1.77).to_le_bytes());
    one_stream.extend_from_slice(&4_u32.to_le_bytes());
    assert_eq!(cache_key(one_stone, 1.77), fnv1a_by_shifts(&one_stream));

    let reference = reference_brilliant();
    let polished = FinishedStone::polished(StoneGeometry::planes_only(&reference));
    let mut bytes = hand_stream(polished);
    bytes.extend_from_slice(&17_700_i64.to_le_bytes());
    bytes.extend_from_slice(&3_u32.to_le_bytes());
    // By hand from the pin of version 2, 0xe57f_a9d5_8caa_8aef. The version is the last four
    // bytes, and its three zero bytes only multiply by the prime p = 2^40 + 0x1b3, so
    // h(v) = (s ^ v) p^4 for the state s before it. p is odd, so h(2) has the parity of s ^ 2:
    // it is odd, hence s ^ 3 = (s ^ 2) - 1 and h(3) = h(2) - p^4. Modulo 2^64,
    // p^4 = 435^4 + 4 * 435^3 * 2^40 = 0x9ffa_ac08_5635_bc91.
    let expected = 0x4584_fdcd_3674_ce5e;
    assert_eq!(
        0xe57f_a9d5_8caa_8aef_u64.wrapping_sub(0x9ffa_ac08_5635_bc91),
        expected
    );
    assert_eq!(fnv1a_by_shifts(&bytes), expected);
    assert_eq!(key_for_version(polished, 1.77, 3), expected);
    assert_eq!(key_for_version(polished, 1.77, 2), 0xe57f_a9d5_8caa_8aef);
    // Only the version word changes for this calibration.
    bytes.truncate(bytes.len() - size_of::<u32>());
    bytes.extend_from_slice(&4_u32.to_le_bytes());
    let calibrated = cache_key(polished, 1.77);
    assert_eq!(calibrated, fnv1a_by_shifts(&bytes));
    assert_ne!(calibrated, expected);
    assert_ne!(calibrated, cache_key(polished, 1.7701));
}

/// The shared made-up range states its bounds.
#[test]
fn a_made_up_range_states_its_bounds() {
    use super::test_ranges::{range, row};

    let open = range(1.5, Some(1.63), None);
    let statement = open.statement().expect("a low bound");
    assert_eq!(range_text(&statement), "1.63 and up");
    assert_eq!(open.threshold_version, THRESHOLD_VERSION);
    assert_eq!(open.rows.len(), 1);
    assert!((open.own.n - 1.5).abs() < f64::EPSILON);
    assert!(range(1.5, None, None).statement().is_none());
    let zero = RiGridRow {
        n: 1.7,
        windowing_table_up: 0.0,
        windowing_tilt: 0.0,
        brilliance_tilt: 0.0,
        extinction_tilt: 0.0,
    };
    assert_eq!(row(1.7), zero);
}

/// A range with the given bounds and nothing else.
fn range_with(n_low: Option<f64>, n_high: Option<f64>) -> RiRange {
    let row = RiGridRow {
        n: 1.5,
        windowing_table_up: 3.0,
        windowing_tilt: 4.0,
        brilliance_tilt: 60.0,
        extinction_tilt: 20.0,
    };
    RiRange {
        n0: 1.5,
        own: row,
        rows: vec![row],
        n_low,
        n_high,
        threshold_version: THRESHOLD_VERSION,
    }
}

/// A stone whose low limit is known: the index passes from `limit` upward.
fn low_search(n0: f64, limit: f64) -> Bound {
    search_low(n0, &mut |n: f64| Some(n >= limit))
}

/// The low bound lands within 0.01 of a known limit, and a limit between two hundredths is
/// rounded up, never down.
#[test]
fn the_low_bound_is_the_limit_rounded_up() {
    assert_eq!(low_search(2.0, 1.6234), Bound::At(1.63));
    assert_eq!(low_search(2.0, 1.6301), Bound::At(1.64));
    assert_eq!(low_search(1.9, 1.58), Bound::At(1.58));
    assert_eq!(low_search(1.9, 1.5801), Bound::At(1.59));
    assert_eq!(low_search(2.0, 1.40), Bound::At(1.4));
}

/// The low bound is never above the design's own index: when no hundredth beside it works,
/// the bound is the own index itself, not a hundredth rounded above it.
#[test]
fn the_low_bound_never_passes_the_design_index() {
    let Bound::At(low) = low_search(1.768, 1.7679) else {
        panic!("expected a bound");
    };
    assert!(low <= 1.768 + EPS, "{low} is above the design's index");
}

/// A bound is an index that was probed and passed, or the design's own index: a hundredth that
/// failed is never reported, even when it is the nearest hundredth to the design's index.
#[test]
fn a_bound_is_written_with_two_decimals_or_as_the_own_index() {
    let rows = [
        (1.63, "1.63".to_owned()),
        (1.7, "1.70".to_owned()),
        (2.0, "2.00".to_owned()),
        (1.768, "1.768".to_owned()),
        (1.5442, "1.5442".to_owned()),
        (1.54425, format!("{:.4}", 1.54425)),
    ];
    for (n, text) in rows {
        assert_eq!(bound_text(n), text, "{n}");
    }
}

#[test]
fn a_bound_is_never_an_index_that_failed() {
    assert_eq!(low_search(1.5442, 1.5441), Bound::At(1.5442));
    assert_eq!(
        search_high(1.5442, &mut |n: f64| Some(n <= 1.5443)),
        Bound::At(1.5442)
    );
}

/// A raised cancel stops the search.
#[test]
fn a_cancelled_search_reports_it() {
    assert_eq!(search_low(2.0, &mut |_: f64| None), Bound::Cancelled);
    assert_eq!(search_high(2.0, &mut |_: f64| None), Bound::Cancelled);
}

/// The high bound is the last working hundredth rounded down; a stone that never fails has
/// none, and when no hundredth beside the own index works the bound is the own index.
#[test]
fn the_high_bound_is_the_limit_rounded_down() {
    assert_eq!(
        search_high(1.8, &mut |n: f64| Some(n <= 2.3166)),
        Bound::At(2.31)
    );
    assert_eq!(search_high(1.8, &mut |_: f64| Some(true)), Bound::Open);
    let Bound::At(high) = search_high(1.768, &mut |n: f64| Some(n <= 1.7681)) else {
        panic!("expected a bound");
    };
    assert!(high <= 1.768 + EPS, "{high} is above the design's index");
}

/// Both text forms.
#[test]
fn the_range_text_has_two_forms() {
    let open = RiStatement {
        low: 1.63,
        high: None,
        source: RiSource::Estimate,
    };
    let closed = RiStatement {
        low: 1.63,
        high: Some(2.31),
        source: RiSource::Designer,
    };
    assert_eq!(range_text(&open), "1.63 and up");
    assert_eq!(range_text(&closed), "1.63 to 2.31");
    let own_index = RiStatement {
        low: 1.5442,
        high: None,
        source: RiSource::Estimate,
    };
    assert_eq!(range_text(&own_index), "1.5442 and up");
}

/// Both values of the calibration switch give the right statement and the right lists.
#[test]
fn both_calibration_forms_state_and_judge_right() {
    let range = range_with(Some(1.63), Some(2.31));
    let uncalibrated = range.statement_as(false);
    let calibrated = range.statement_as(true);
    assert_eq!(
        uncalibrated.map(|s| range_text(&s)),
        Some("1.63 and up".into())
    );
    assert_eq!(
        calibrated.map(|s| range_text(&s)),
        Some("1.63 to 2.31".into())
    );
    assert_eq!(calibrated.map(|s| s.source), Some(RiSource::Estimate));
    // A material above the high bound: out when judged by both, in by the low bound alone.
    assert!(range.contains_as(2.5, false));
    assert!(!range.contains_as(2.5, true));
    assert!(range.contains_as(1.768, true));
    assert!(!range.contains_as(1.60, false));
    assert!(!range.contains_as(1.60, true));
    // The index is compared exactly with the bounds: a value that rounds onto a bound but
    // sits outside it does not pass.
    assert!(!range.contains_as(1.626, false));
    assert!(!range.contains_as(2.314, true));
    assert!(range.contains_as(1.63, false));
    // No high bound found: both forms accept everything above the low one.
    let open = range_with(Some(1.63), None);
    assert!(open.contains_as(2.6, true));
    assert_eq!(
        open.statement_as(true).map(|s| range_text(&s)),
        Some("1.63 and up".into())
    );
    // No low bound: no statement, nothing works.
    let none = range_with(None, None);
    assert_eq!(none.statement_as(true), None);
    assert!(!none.contains_as(2.0, false));
    // The constant-driven forms follow `HIGH_BOUND_CALIBRATED`.
    assert_eq!(range.statement(), range.statement_as(HIGH_BOUND_CALIBRATED));
    assert_eq!(
        range.contains(2.5),
        range.contains_as(2.5, HIGH_BOUND_CALIBRATED)
    );
}

/// The cache key moves with the threshold version, the index and the geometry.
#[test]
fn the_cache_key_carries_the_threshold_version() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let emerald = StandardGemCuts::emerald_cut();
    let stone = FinishedStone::polished(StoneGeometry::planes_only(&planes));
    let other = FinishedStone::polished(StoneGeometry::planes_only(&emerald));
    assert_ne!(
        key_for_version(stone, 1.77, THRESHOLD_VERSION),
        key_for_version(stone, 1.77, THRESHOLD_VERSION + 1)
    );
    assert_eq!(
        cache_key(stone, 1.77),
        key_for_version(stone, 1.77, THRESHOLD_VERSION)
    );
    assert_ne!(cache_key(stone, 1.54), cache_key(stone, 1.77));
    assert_eq!(cache_key(stone, 1.77), cache_key(stone, 1.770_000_000_1));
    assert_ne!(cache_key(stone, 1.77), cache_key(other, 1.77));
    assert_ne!(stored_key(stone), stored_key(other));
}

/// The design's own row is reused for the grid index at the same index: the tracer is never
/// called for it and the row is listed once.
#[test]
fn the_own_row_is_not_traced_twice_on_a_grid_index() {
    let own = RiGridRow {
        n: 1.55,
        windowing_table_up: 1.0,
        windowing_tilt: 2.0,
        brilliance_tilt: 70.0,
        extinction_tilt: 5.0,
    };
    let calls = std::cell::Cell::new(0_u32);
    let mut tracer = |n: f64| -> Option<(RiGridRow, bool)> {
        calls.set(calls.get() + 1);
        Some((RiGridRow { n, ..own }, true))
    };
    let mut probe = Probe {
        own: (own, true),
        trace: &mut tracer,
        rows: Vec::new(),
    };
    let row = probe.row(1.55).expect("the own row");
    assert_eq!(row, own);
    assert_eq!(calls.get(), 0, "the own row was traced again");
    assert_eq!(probe.rows, vec![(own, true)]);
    // Any other index is traced once and reused from the rows afterwards.
    let other = probe.row(1.60).expect("a traced row");
    assert!((other.n - 1.60).abs() < EPS);
    assert_eq!(calls.get(), 1);
    assert_eq!(probe.row(1.60).expect("the same row again"), other);
    assert_eq!(calls.get(), 1);
}

/// A range row is traced under the rating conditions (`canonical_environment`): the table-up
/// windowing of the polished standard round brilliant at 1.77 is the canonical measurement's,
/// bit for bit.
#[test]
fn a_range_row_is_traced_under_the_rating_conditions() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let stone = FinishedStone::polished(StoneGeometry::planes_only(&planes));
    let material = flat_material(1.77);
    let expected = evaluate_gem_optical_metrics_finished_core(
        stone,
        &material,
        0.0,
        90.0f32.to_radians(),
        pleochroma::color::metrics::canonical_environment(),
    )
    .windowing_pct;
    let (row, _) = row_at(stone, 1.77, &AtomicBool::new(false)).expect("not cancelled");
    assert_eq!(row.windowing_table_up.to_bits(), expected.to_bits());
}

#[test]
fn measured_grid_row_matches_the_canonical_pose_and_all_eight_tilts() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let stone = FinishedStone::polished(StoneGeometry::planes_only(&planes));
    let material = GemMaterial::new_custom("Flat", 2.0, 0.0, 0.0, [0.0; 3]);
    let direct = |(yaw, pitch)| {
        let pose = evaluate_gem_optical_metrics_finished_core(
            stone,
            &material,
            yaw,
            pitch,
            pleochroma::color::metrics::canonical_environment(),
        );
        assert!(pose.measured);
        pose
    };
    let face = direct((0.0, std::f32::consts::FRAC_PI_2));
    let tilted = small_tilt_poses(SMALL_TILT_DEG)
        .map(|(azimuth, tilt)| direct(small_tilt_camera(azimuth, tilt)));
    let expected = RiGridRow {
        n: 2.0,
        windowing_table_up: face.windowing_pct,
        windowing_tilt: small_tilt_mean(&tilted.each_ref().map(|p| p.windowing_pct)),
        brilliance_tilt: small_tilt_mean(&tilted.each_ref().map(|p| p.brilliance_pct)),
        extinction_tilt: small_tilt_mean(&tilted.each_ref().map(|p| p.extinction_pct)),
    };
    let actual = row_at(stone, 2.0, &AtomicBool::new(false)).expect("not cancelled");
    assert_eq!(actual, (expected, true));
}

/// A traced round brilliant: a sorted grid with the bisection points, a low bound that is
/// 0.01-rounded and works, one hundredth below which the limits fail, and a cancel.
#[test]
fn a_traced_stone_has_a_consistent_range() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let stone = FinishedStone::polished(StoneGeometry::planes_only(&planes));
    let never = AtomicBool::new(false);
    let n0 = 2.42;
    let range = compute(stone, n0, &never).expect("not cancelled");
    assert_eq!(range.threshold_version, THRESHOLD_VERSION);
    assert!((range.own.n - n0).abs() < EPS);
    assert!(range.rows.len() >= GRID_STEPS as usize);
    assert!(range.rows.windows(2).all(|pair| pair[0].n < pair[1].n));
    assert!((range.rows[0].n - 1.40).abs() < EPS);
    let last = range.rows.last().expect("rows");
    assert!((last.n - 2.70).abs() < 0.02);
    let low = range.n_low.expect("a low bound");
    assert!((1.40 - EPS..=n0 + EPS).contains(&low));
    assert!(low.mul_add(100.0, -(low * 100.0).round()).abs() < 1e-6);
    let (at_low, measured) = row_at(stone, low, &never).expect("not cancelled");
    assert!(
        measured,
        "a closed stone has a measured trace at every pose"
    );
    assert!(meets_low(&at_low, &range.own));
    let raised = AtomicBool::new(true);
    assert!(compute(stone, n0, &raised).is_none());
}

/// A range with an unmeasured row (the design's own or a traced one) has no rows and no
/// bounds; before the rule the placeholder row set the bounds. A cancelled search is `None`.
#[test]
fn a_range_with_a_placeholder_row_has_no_bounds() {
    let row = |n: f64| RiGridRow {
        n,
        windowing_table_up: 5.0,
        windowing_tilt: 5.0,
        brilliance_tilt: 80.0,
        extinction_tilt: 5.0,
    };
    let traced = vec![(row(2.0), true), (row(1.5), true)];
    let bounds = [Bound::At(1.6), Bound::At(2.3)];

    let measured = assemble(1.77, (row(1.77), true), traced.clone(), bounds).expect("a range");
    assert_eq!((measured.n_low, measured.n_high), (Some(1.6), Some(2.3)));
    assert!(measured.rows.windows(2).all(|pair| pair[0].n < pair[1].n));
    assert_eq!(measured.rows.len(), 2);

    let mut one_placeholder = traced.clone();
    one_placeholder.push((row(1.9), false));
    let range = assemble(1.77, (row(1.77), true), one_placeholder, bounds).expect("a range");
    assert_eq!((range.n_low, range.n_high), (None, None));
    assert_eq!(range.rows, [] as [RiGridRow; 0]);

    let range = assemble(1.77, (row(1.77), false), traced, bounds).expect("a range");
    assert_eq!((range.n_low, range.n_high), (None, None));

    let cancelled = [Bound::Cancelled, Bound::Open];
    assert!(assemble(1.77, (row(1.77), true), Vec::new(), cancelled).is_none());
}

/// The two bounds at and adjacent to each of their calibrated limits. The table-up and tilt
/// windowing readings each have their own margin, and the high bound uses the tilted readings.
#[test]
fn the_bound_limits_are_inclusive_and_belong_to_their_reading() {
    let row = |table_up: f32, tilt: f32, brilliance: f32, extinction: f32| RiGridRow {
        n: 2.0,
        windowing_table_up: table_up,
        windowing_tilt: tilt,
        brilliance_tilt: brilliance,
        extinction_tilt: extinction,
    };
    // At 5 the absolute limit holds. At 20 the same-axis margin sets the limit to 28.
    for (table_own, tilt_own, table_limit, tilt_limit) in [
        (5.0, 20.0, 16.0_f32, 28.0_f32),
        (20.0, 5.0, 28.0, 16.0),
        (8.0, 8.0, 16.0, 16.0),
    ] {
        let base = row(table_own, tilt_own, 80.0, 5.0);
        for (table, tilt, meets) in [
            (table_limit.next_down(), tilt_limit, true),
            (table_limit, tilt_limit, true),
            (table_limit.next_up(), tilt_limit, false),
            (table_limit, tilt_limit.next_down(), true),
            (table_limit, tilt_limit.next_up(), false),
        ] {
            assert_eq!(meets_low(&row(table, tilt, 80.0, 5.0), &base), meets);
        }
    }
    // A rise on one axis and an absolute excess on the other do not combine.
    assert!(meets_low(
        &row(14.0, 20.0, 80.0, 5.0),
        &row(5.0, 20.0, 80.0, 5.0)
    ));
    assert!(meets_low(
        &row(20.0, 14.0, 80.0, 5.0),
        &row(20.0, 5.0, 80.0, 5.0)
    ));

    // Brilliance may fall 8 points below the design's own 80.
    let base = row(5.0, 5.0, 80.0, 5.0);
    for (value, meets) in [
        (72.0_f32.next_down(), false),
        (72.0, true),
        (72.0_f32.next_up(), true),
    ] {
        assert_eq!(
            meets_high(&row(5.0, 5.0, value, 5.0), &base),
            meets,
            "{value}"
        );
    }
    // The floor controls at 5, both clauses meet at 22, and the margin controls at 35.
    for (own, limit) in [(5.0_f32, 32.0_f32), (22.0, 32.0), (35.0, 45.0)] {
        let base = row(5.0, 5.0, 80.0, own);
        for (value, meets) in [
            (limit.next_down(), true),
            (limit, true),
            (limit.next_up(), false),
        ] {
            assert_eq!(
                meets_high(&row(5.0, 5.0, 80.0, value), &base),
                meets,
                "{value}"
            );
        }
    }
}

/// The exported ends of the grid are the ends of the grid that is traced.
#[test]
fn the_exported_ends_are_the_ends_of_the_grid() {
    assert!((grid_n(0) - GRID_FIRST_N).abs() < EPS);
    assert!((grid_n(GRID_STEPS - 1) - GRID_LAST_N).abs() < EPS);
}

/// A stone with no planes has no bounds and costs nothing.
#[test]
fn a_stone_without_planes_has_no_bounds() {
    let stone = FinishedStone::polished(StoneGeometry::planes_only(&[]));
    let range = compute(stone, 1.77, &AtomicBool::new(false)).expect("not cancelled");
    assert_eq!(range.rows, [] as [RiGridRow; 0]);
    assert_eq!(range.n_low, None);
    assert_eq!(range.n_high, None);
    assert_eq!(range.statement(), None);
}
