//! Tests for [`super`], split by topic.
//!
//! The topics are shared fixtures, the objective score,
//! which tiers/angles are free to move, per-candidate search machinery, the
//! coordinate/polish search stages themselves, the anchored-tier geometry and angle
//! bounds, the girdle guard and candidate pool, the named presets, the extended
//! request/result end to end, and the ignored timing cost probe.

pub(super) mod fixtures;

mod anchored;
mod candidate_search;
mod concave_scoring;
mod cost_probe;
mod driven;
mod free_tiers;
mod frosted_scoring;
mod guard_pool;
mod look;
mod multistart;
mod objective_weights;
mod optimize_design;
mod polish;
mod preservation;
mod presets;
mod projection_report;
mod rich_quartz;
mod rows;
mod search_helpers;
mod search_results;
mod shape_target;
mod sweep;
pub(super) mod timing_axial;
mod timing_concave;
mod tone;
pub(super) mod trace;
