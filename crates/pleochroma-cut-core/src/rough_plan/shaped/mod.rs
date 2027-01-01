//! Multi-stone planning in shaped rough geometries.
//!
//! Provides the once-per-plan model geometry (`ctx`), unit grid sizing (`grid`), spatial
//! piece classification and LP-based scaling (`clip`, `rows`), positional 3-stage
//! guillotine DP (`dp`, with its stone-capped twin `dp_capped` for a binding
//! `PlanSettings::max_stones`), tree placement (`tree`) with empty-piece merging
//! (`compact`), shaped uniform grids (`uniform`), and continuous position refinement
//! (`refine`).
//! The modules are private to the crate; this module exports the names callers use. The
//! runner that the stages share to split their work over threads is `rough_plan::parallel`;
//! only its `set_lane_start` hook is exported here.

pub(crate) mod clip;
pub(crate) mod compact;
pub(crate) mod ctx;
pub(crate) mod dp;
mod dp_capped;
pub(crate) mod grid;
pub(crate) mod refine;
pub(crate) mod rows;
pub(crate) mod rule;
pub(crate) mod tree;
pub(crate) mod uniform;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_brute;
#[cfg(test)]
pub(crate) mod tests_common;
#[cfg(test)]
mod tests_dp;
#[cfg(test)]
mod tests_grid_cap;
#[cfg(test)]
mod tests_hulls;
#[cfg(test)]
mod tests_uniform_pass;
#[cfg(test)]
mod tests_mesh;
#[cfg(test)]
mod tests_mesh_perf;
#[cfg(test)]
mod tests_min_width;
#[cfg(test)]
mod tests_plan;
#[cfg(test)]
mod tests_pose;
#[cfg(test)]
mod tests_rules;
#[cfg(test)]
mod tests_solver_perf;
#[cfg(test)]
mod tests_stone_cap;
#[cfg(test)]
mod tests_timing_uniform;

pub use crate::rough_plan::parallel::set_lane_start;
pub use clip::{
    BuildClipParams, CLASS_EXTERIOR, CLASS_INTERIOR, CLASS_PARTIAL, CLIP_SHORTLIST,
    CLIP_SHORTLIST_MAX, ClippedTable, GRID_POLL_PIECES, PLANE_EPS_MM, a_range_entry_range,
    a_range_jobs, build_clipped_a_range, build_clipped_table, build_clipped_table_jobs,
    classify_box_in, classify_box_into, grid_poll_events, slice_entry_range,
};
pub use ctx::ShapedCtx;
pub use dp::{
    ShapedAltParams, ShapedOrderDp, plan_shaped_alternatives, plan_shaped_design_cap,
    plan_shaped_design_cap_branch, plan_shaped_for_order, plan_shaped_single_designs,
};
pub use grid::{
    SHAPED_MAX_CELLS, SHAPED_MESH_PIECE_CAP, SHAPED_OP_CAP, SHAPED_PIECE_CAP, ShapedGrid,
    choose_shaped_grid_at, choose_shaped_grid_capped, piece_count, shaped_op_estimate,
};
pub use refine::{refine_shaped_cancellable, refine_shaped_capped_cancellable};
pub use tree::layout_from_tree_shaped;
pub use uniform::shaped_uniform_layouts;
