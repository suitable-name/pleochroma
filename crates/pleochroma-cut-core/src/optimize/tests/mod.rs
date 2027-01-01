//! Tests for [`super`], split by topic.
//!
//! The topics are shared fixtures, the objective score,
//! which tiers/angles are free to move, per-candidate search machinery, the
//! coordinate/polish search stages themselves, the anchored-tier geometry and angle
//! bounds, the girdle guard and candidate pool, the named presets, the extended
//! request/result end to end, and the ignored timing cost probe.

pub(super) mod fixtures;

mod anchored;
mod apply_label;
mod apply_stamped;
mod candidate_search;
mod clean_code;
mod concave_scoring;
mod cost_probe;
mod driven;
mod free_tiers;
mod frosted_scoring;
mod guard_pool;
mod look;
mod materialize_edits;
mod multistart;
mod objective_weights;
pub(super) mod open_carve;
mod optimize_design;
mod option_rules;
mod pair_survivors;
mod pinned_small_budget;
mod polish;
mod preservation;
mod presets;
mod projection_report;
mod retarget_stretch;
mod rich_quartz;
mod rows;
mod search_helpers;
mod search_results;
mod shape_target;
mod stamp_identity;
mod stamp_survivors;
mod stamped;
pub(super) mod stand_ins;
mod sweep;
mod tier_selection_geometry;
pub(super) mod timing_axial;
mod timing_concave;
mod tone;
pub(super) mod trace;
