//! The result of merging the reference tree with its neighbours, and the per-bin records of the
//! branches the merge leaves out (a child module of `build`).

use glam::Vec2;

use super::Tree;
use crate::renderer::path_cache::{
    record::{BIN_SHIFT, COMB_LEN, ExitRecord, FLAG_PER_BIN},
    signature::fold_sig,
};

/// What `TraceKit::merge` returns.
pub(in crate::renderer::path_cache) struct Merge {
    pub(in crate::renderer::path_cache) records: Vec<ExitRecord>,
    pub(in crate::renderer::path_cache) residual: f32,
    pub(in crate::renderer::path_cache) ok_leaf_sigs: Vec<u64>,
    pub(in crate::renderer::path_cache) ok_node_sigs: Vec<u64>,
    pub(in crate::renderer::path_cache) unmerged_node_sigs: Vec<u64>,
    pub(in crate::renderer::path_cache) bins_needed: bool,
}

/// What the merged records and the merged residual already cover, as sorted signature lists.
#[derive(Clone, Copy, Default)]
pub(in crate::renderer::path_cache) struct Covered<'a> {
    /// Leaves that became merged records.
    pub(in crate::renderer::path_cache) leaves: &'a [u64],
    /// Reference nodes whose branch is merged.
    pub(in crate::renderer::path_cache) nodes: &'a [u64],
    /// Reference nodes that are not merged (their branch is per-bin).
    pub(in crate::renderer::path_cache) unmerged: &'a [u64],
}

impl Covered<'_> {
    /// `true` when a bin's pruned branch (`parent_sig` to `child_sig`) is part of the merged
    /// residual.
    ///
    /// The parent must be a merged node. The reference tree may have followed the child into a
    /// branch that is not merged (it is pruned by the heaviest channel, the bin tree may prune it
    /// by another weight): then neither a record nor the residual holds the bin's share.
    pub(in crate::renderer::path_cache) fn holds_prune(
        &self,
        parent_sig: u64,
        child_sig: u64,
    ) -> bool {
        self.nodes.binary_search(&parent_sig).is_ok()
            && self.unmerged.binary_search(&child_sig).is_err()
    }
}

/// Appends the per-bin records of `tree` (hero `bin`) that the merged records do not cover, and
/// returns the share of the bin's dropped weight the merged residual does not count.
///
/// A record's weight is the leaf's absorption-free weight in the bin, and the record carries the
/// leaf's optical-depth coefficients.
pub(in crate::renderer::path_cache) fn per_bin_records(
    tree: &Tree,
    bin: usize,
    covered: Covered<'_>,
    records: &mut Vec<ExitRecord>,
) -> f32 {
    for leaf in &tree.leaves {
        let smooth = leaf.smooth[bin];
        if smooth.is_nan() || smooth <= 0.0 || covered.leaves.binary_search(&leaf.sig).is_ok() {
            continue;
        }
        let mut only_bin = [0.0; COMB_LEN];
        only_bin[bin] = smooth;
        let flags = leaf.flags | FLAG_PER_BIN | (u32::try_from(bin).unwrap_or(0) << BIN_SHIFT);
        records.push(
            ExitRecord::new(leaf.dir, Vec2::ZERO, only_bin, flags, fold_sig(leaf.branch))
                .with_depth(leaf.depth),
        );
    }
    tree.pruned
        .iter()
        .filter(|p| !covered.holds_prune(tree.nodes[p.parent as usize].sig, p.child_sig))
        .map(|p| p.hero / COMB_LEN as f32)
        .sum()
}
