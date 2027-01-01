//! Tests of the path cache: the residual share of the
//! per-bin trees, the optics-table mode of the frame key, the saturating size estimate, the pinned
//! key digest, the octahedral seam in merged records and the residual draw.

use glam::Vec3;

use super::{
    build::{
        Covered, DISPERSION_GATE_BG, Leaf, Merge, NodeInfo, Pruned, TraceKit, Tree,
        crosses_oct_seam, per_bin_records,
    },
    estimate::{COMPRESSION_RATIO_DEFAULT, Measurements, SizeEstimate},
    frame::fingerprint_of,
    key::{CacheKey, CacheKeyInputs, StableHasher, canonical_bytes},
    positions::BuildSettings,
    record::{COMB_LEN, DEPTH_LEN, REFERENCE_SLOT, oct_encode},
    shade::{RESIDUAL_FIRE_STREAM, add_product},
    tests_support::{MAX_BOUNCES, Rig, SIZE, centre_ray, glass},
};
use crate::{
    optics::{
        materials::GemMaterial,
        raytracer::{FacetFinish, surface::unit_draw, transport::PreparedMaterial},
        tables::OpticsTables,
    },
    renderer::whitted::CUTOFF,
};

/// A dropped branch of `parent` that is `child_sig`, carrying `hero` in its own channel.
fn pruned(parent: u32, child_sig: u64, hero: f32) -> Pruned {
    Pruned {
        parent,
        child_sig,
        mean: hero,
        hero,
    }
}

/// A bin's prune under a merged parent is in the merged residual only when the reference
/// tree did not follow that child into a branch that is not merged. When it did, neither a record
/// nor the residual holds the bin's share, so the bin counts it itself.
#[test]
fn a_bin_prune_whose_reference_child_is_not_merged_is_counted_by_the_bin() {
    let mut tree = Tree::default();
    tree.nodes.push(NodeInfo {
        sig: 100,
        parent: u32::MAX,
        diverged: false,
        weight: 1.0,
    });
    // The reference tree followed child 7 into a branch that is not merged; child 9 it pruned too
    // (or never reached), so the merged residual holds it.
    tree.pruned.push(pruned(0, 7, 0.8));
    tree.pruned.push(pruned(0, 9, 1.6));
    let comb = COMB_LEN as f32;
    let mut records = Vec::new();

    let merged_parent = Covered {
        leaves: &[],
        nodes: &[100],
        unmerged: &[7],
    };
    let lost = per_bin_records(&tree, 3, merged_parent, &mut records);
    assert!((lost - 0.8 / comb).abs() < 1.0e-7, "only child 7: {lost}");

    let unmerged_parent = Covered {
        leaves: &[],
        nodes: &[],
        unmerged: &[100],
    };
    let lost = per_bin_records(&tree, 3, unmerged_parent, &mut records);
    assert!((lost - 2.4 / comb).abs() < 1.0e-6, "both: {lost}");

    // The gate path merges nothing: every dropped branch is the bin's.
    let lost = per_bin_records(&tree, 3, Covered::default(), &mut records);
    assert!((lost - 2.4 / comb).abs() < 1.0e-6, "both: {lost}");
    assert!(records.is_empty(), "no leaves, no records");
}

/// A dropped branch names its child, which the tree never holds as a node, so the merge can
/// tell the reference's followed children from its dropped ones.
#[test]
fn a_dropped_branch_names_a_child_the_tree_does_not_hold() {
    let rig = Rig::brilliant(glass());
    let prepared = PreparedMaterial::new(&rig.material);
    let coarse = 0.05;
    let kit = TraceKit::new(
        &rig.planes,
        &rig.soa,
        &prepared,
        (MAX_BOUNCES, coarse),
        DISPERSION_GATE_BG,
    )
    .expect("the rig's material is one the cache traces");
    let tree = kit.trace(centre_ray(&rig, (8, 8)), REFERENCE_SLOT);
    let mut dropped = 0;
    for p in &tree.pruned {
        let parent_sig = tree.nodes[p.parent as usize].sig;
        if p.child_sig == parent_sig {
            continue; // a ray that leaked out of the stone: no child
        }
        dropped += 1;
        assert!(!tree.has_node(p.child_sig), "a dropped child is no node");
    }
    assert!(dropped > 0, "a coarse cutoff drops branches");
}

/// The key of a frame names the optics-table mode its prepared material holds (the mode the
/// tiles are traced under, read once), not a second read of the process default.
#[test]
fn the_frame_key_names_the_optics_table_mode_of_the_prepared_material() {
    let rig = Rig::cube_from_above(glass());
    let scene = rig.scene(SIZE, 8);
    let settings = BuildSettings::default();
    let key_with = |mode: OpticsTables| {
        CacheKey::new(&CacheKeyInputs::from_scene(&scene, &settings).with_optics_tables(mode))
    };
    let prepared =
        |mode: OpticsTables| PreparedMaterial::new(&rig.material).with_optics_tables(mode);
    let off = fingerprint_of(&scene, &settings, &prepared(OpticsTables::Off));
    let on = fingerprint_of(&scene, &settings, &prepared(OpticsTables::On));
    assert_eq!(off, key_with(OpticsTables::Off));
    assert_eq!(on, key_with(OpticsTables::On));
    assert_ne!(off, on);
}

/// The size estimate of a frame of the largest dimensions saturates instead of wrapping or
/// panicking on its products.
#[test]
fn the_size_estimate_of_an_enormous_frame_saturates() {
    let measured = Measurements {
        pixels: 1,
        stone_pixels: 1,
        edge_pixels: 0,
        positions: 1,
        records: 1000,
        fire_milli: 0,
    };
    let estimate = SizeEstimate::from_measurements(
        &measured,
        (u32::MAX, u32::MAX),
        &BuildSettings::default(),
        COMPRESSION_RATIO_DEFAULT,
    );
    assert_eq!(
        estimate.frame_pixels,
        u64::from(u32::MAX) * u64::from(u32::MAX)
    );
    assert_eq!(estimate.positions, u64::MAX);
    assert_eq!(estimate.records, u64::MAX);
    assert_eq!(estimate.raw_bytes, u64::MAX);
    assert!(estimate.compressed_bytes > estimate.frame_pixels / 4);
}

fn hex(bytes: [u8; 16]) -> String {
    use std::fmt::Write as _;

    bytes.iter().fold(String::new(), |mut out, byte| {
        write!(out, "{byte:02x}").expect("writing to a String cannot fail");
        out
    })
}

/// The stable 128-bit digest is pinned for fixed inputs, so a change of the hasher (which
/// would rename every cache folder on disk) fails here. The digest values come from the documented
/// steps (FNV-1a 64 for lane A; lane B xors each byte, multiplies by 0xff51afd7ed558ccd and rotates
/// left by 29; the `SplitMix64` finalizer mixes both lanes with the length). Lane A alone is the
/// published FNV-1a 64 vector of "foobar", which ties the first lane to the standard.
#[test]
fn the_stable_digest_of_fixed_bytes_is_pinned() {
    let mut lane = StableHasher::new();
    lane.write(b"foobar");
    assert_eq!(
        lane.lane_a(),
        0x8594_4171_f739_67e8,
        "published FNV-1a 64 vector"
    );
    let digest = |bytes: &[u8]| {
        let mut hasher = StableHasher::new();
        hasher.write(bytes);
        hex(hasher.finish())
    };
    assert_eq!(digest(b""), "aebe53f85cdc3c4cb300ce9cee4c9175");
    assert_eq!(digest(b"foobar"), "ea318c5759ace75e35180d0ca140fdad");
}

/// The three bits of the wavelength bin come back for each of the eight bins.
#[test]
fn a_per_bin_record_reads_back_every_one_of_its_eight_bins() {
    use super::record::{BIN_MASK, BIN_SHIFT, ExitRecord, FLAG_PER_BIN};
    assert_eq!(BIN_MASK, 7);
    for bin in 0..8_u32 {
        let record = ExitRecord {
            flags: FLAG_PER_BIN | (bin << BIN_SHIFT),
            ..bytemuck::Zeroable::zeroed()
        };
        assert!(record.is_per_bin());
        assert_eq!(record.bin(), bin as usize, "bin {bin}");
    }
}

/// The material and the finishes enter the key as their length-prefixed `Debug` text, hashed
/// with the crate's own `StableHasher`: a changed `Debug` format only renames folders (a rebuild),
/// and two different values never share text.
#[test]
fn the_key_carries_the_debug_text_of_the_material_and_the_finishes() {
    let rig = Rig::cube_from_above(glass());
    let mut scene = rig.scene(SIZE, 8);
    let finishes = [FacetFinish::Frosted];
    scene.facet_finishes = &finishes;
    let settings = BuildSettings::default();
    let bytes = canonical_bytes(&CacheKeyInputs::from_scene(&scene, &settings));
    let prefixed = |text: String| {
        let mut needle = u32::try_from(text.len())
            .expect("a short text")
            .to_le_bytes()
            .to_vec();
        needle.extend_from_slice(text.as_bytes());
        needle
    };
    let holds = |needle: &[u8]| bytes.windows(needle.len()).any(|window| window == needle);
    assert!(holds(&prefixed(format!("{:?}", rig.material))));
    assert!(holds(&prefixed(format!("{:?}", FacetFinish::Frosted))));
}

/// A tree of the root and one leaf (`sig` 11) that exits along `dir` with every channel at 0.5.
fn one_leaf_tree(dir: Vec3) -> Tree {
    let mut tree = Tree::default();
    tree.nodes.push(NodeInfo {
        sig: 0,
        parent: u32::MAX,
        diverged: false,
        weight: 1.0,
    });
    tree.nodes.push(NodeInfo {
        sig: 11,
        parent: 0,
        diverged: false,
        weight: 1.0,
    });
    tree.leaves.push(Leaf {
        node: 1,
        sig: 11,
        branch: [1, 2],
        dir: dir.normalize(),
        weight: [0.5; COMB_LEN],
        smooth: [0.5; COMB_LEN],
        depth: [0.0; DEPTH_LEN],
        flags: 0,
    });
    tree.finish();
    tree
}

/// Merges a reference leaf whose neighbours (510 and 610 nm) exit along `lower` and `upper`.
fn merge_pair(lower: Vec3, upper: Vec3) -> Merge {
    let material = GemMaterial::new_custom("seam probe", 1.768, 0.0106, 0.0, [0.0; 3]);
    let rig = Rig::brilliant(material);
    let prepared = PreparedMaterial::new(&rig.material);
    let kit = TraceKit::new(
        &rig.planes,
        &rig.soa,
        &prepared,
        (MAX_BOUNCES, CUTOFF),
        DISPERSION_GATE_BG,
    )
    .expect("the rig's material is one the cache traces");
    let reference = one_leaf_tree(lower + upper);
    let neighbours = (one_leaf_tree(lower), one_leaf_tree(upper));
    kit.merge(&reference, Some(&neighbours))
}

/// A branch whose neighbour exits straddle the fold of the octahedral map (z < 0, x of
/// opposite signs) is not merged, however close the two directions are: the merge keeps it for the
/// per-bin records. The pair is hand-built, so the test meets the fold on purpose. Its octahedral
/// step is about 0.19, between the 0.05 that is already a jump and the 0.25 of `MAX_OCT_STEP`, so
/// the step rule alone would merge it: the test fails when the `crosses_oct_seam` guard of
/// `TraceKit::merge` is removed.
#[test]
fn a_branch_whose_neighbours_straddle_the_octahedral_fold_is_not_merged() {
    let lower = Vec3::new(0.002, 0.99, -0.1);
    let upper = Vec3::new(-0.002, 0.99, -0.1);
    assert!(
        crosses_oct_seam(lower, upper),
        "the premise: the pair straddles the fold"
    );
    let step = (oct_encode(upper.normalize()) - oct_encode(lower.normalize()))
        .abs()
        .max_element();
    assert!(
        (step - 0.187).abs() < 0.002,
        "the premise: a step of {step} passes the step rule"
    );
    let merge = merge_pair(lower, upper);
    assert!(merge.records.is_empty(), "no merged record across the fold");
    assert!(merge.bins_needed, "the branch goes to the per-bin records");
    assert_eq!(merge.ok_leaf_sigs, [] as [u64; 0]);
}

/// The same pair above the equator is continuous and merges, with a derivative whose
/// two ends stay as close as the neighbours are. The bound follows from the geometry: the
/// neighbours' directions differ by `0.004 / |(0.002, 0.99, 0.1)|` = 0.0040 rad (their x differs
/// by 0.004 on a vector of length 0.995); shifts -1 and +1 span twice that separation, 0.0081 rad,
/// plus the half-float quantization of the two octahedral coordinates (steps of 2^-11 in a unit
/// square, under 0.002 rad each), so the ends lie within 1e-3 rad of twice the separation; a
/// record spanning a fold would span far more.
#[test]
fn a_merged_pair_above_the_equator_spans_only_the_neighbour_separation() {
    let lower = Vec3::new(0.002, 0.99, 0.1);
    let upper = Vec3::new(-0.002, 0.99, 0.1);
    assert!(!crosses_oct_seam(lower, upper));
    let separation = lower.normalize().angle_between(upper.normalize());
    assert!(
        (separation - 0.0040).abs() < 1.0e-4,
        "the geometry: {separation}"
    );
    let merge = merge_pair(lower, upper);
    assert_eq!(merge.records.len(), 1, "the continuous pair merges");
    let record = &merge.records[0];
    assert_ne!(
        record.ddir_dlambda,
        [0, 0],
        "the record carries the derivative"
    );
    let ends = record
        .direction_at_shift(-1.0)
        .angle_between(record.direction_at_shift(1.0));
    let twice = 2.0 * separation;
    assert!(
        (ends - twice).abs() < 1.0e-3,
        "{ends} rad between the ends of the derivative, twice the separation is {}",
        2.0 * separation
    );
}

/// The sum of phase B's per-record loop is fused, like `fma(weight, env, radiance)` of
/// `phase_b.wgsl`. For this weight, light and sum the fused result differs from the unfused one in
/// the last bit, so the result pins the fused form bit for bit (it fails on a plain multiply and add).
#[test]
fn the_record_sum_is_fused_like_its_shader_twin() {
    let weight = f32::from_bits(0x3de5_123d);
    let light = f32::from_bits(0x3f5a_8d89);
    let start = f32::from_bits(0x3eaa_b5d8);
    let product = weight * light;
    let unfused = start + product;
    assert_eq!(
        unfused.to_bits(),
        0x3edb_99e4,
        "the premise: the unfused result"
    );
    let mut out = start;
    add_product(&mut out, weight, light);
    assert_eq!(out.to_bits(), 0x3edb_99e3, "the fused result");
}

/// The residual draw is a unit value, so the test `draw > probability` never skips a
/// position whose probability is one, even for the draw at the top of the range.
#[test]
fn the_residual_draw_never_exceeds_one() {
    for seed in 0..100_000_u32 {
        let draw = unit_draw(seed, 0, RESIDUAL_FIRE_STREAM);
        assert!((0.0..=1.0).contains(&draw), "seed {seed}: {draw}");
    }
}
