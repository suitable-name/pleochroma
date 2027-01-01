//! The Tune view as plain data: the order of the tiers, the small sweep of the picked tier, the
//! chart and the texts, for the desktop and the browser.
//!
//! - [`order`]: the tier list: which tiers are listed, the tuning order they come in, the order
//!   the cutter gave them, what Next Tier picks and the Baseline's angle of each tier.
//! - [`mini_sweep`]: the small sweep's plan, its basis and cache, and the reading of a drawn
//!   sweep: the best row, the plateau and Jump to Best.
//! - [`present`]: the tier rows, the chart's marks, the readout and the visible figures.
//! - [`text`]: the timer values and the sentences the view and its actions show.
//!
//! Each front end keeps its own window state, timer, worker thread and the mapping of these
//! plain views onto its own row types.

pub mod mini_sweep;
pub mod order;
pub mod present;
pub mod text;

#[cfg(test)]
mod tests;

pub use mini_sweep::{
    ANGLE_EPSILON_DEG, Basis, CACHE_SIZE, Cache, FIGURES, HALF_RANGE_DEG, InputsCache, Refusals,
    STEP_DEG, basis_is_current, best_row, inputs_digest, jump_reason, jump_target, plan,
    plateau_rows,
};
pub use order::{
    Side, TierInfo, accept, accepted_positions, apply_custom_order, baseline_angles, move_tier,
    next_untuned, order_ids, positions_of, side_of, step_target, tier_infos, tunable_at,
    tuning_order,
};
pub use present::{
    ChartMarks, FLAT_SPAN, ListInput, MARGIN_X, MARGIN_Y, MetricRowView, PLOT_HEIGHT, PLOT_WIDTH,
    TierMoves, TuneTierRowView, Visibility, angle_display, angle_extent, angle_field, angle_x,
    change_text, chart_marks, figure_names, format_angle, listed_tier, metric_row_views, note_of,
    plateau_bands, readout, row_at, tier_row_views, title_text, value_at, value_extent, value_y,
};
pub use text::{
    ACCEPT_NOT_RECORDED, CHART_NOT_READY, EDITOR_BUSY, NO_ANGLE_GIVES_STONE, NO_BASELINE,
    NO_BASELINE_TIER, NO_CHANGE, NO_STONE, NO_TUNABLE_TIER, OPEN_DESIGN, PAIR_HEADING, SETTLE_MS, TICK_MS, TIER_AT_BASELINE,
    TIER_AT_BEST, TIER_GONE, accepted_text, back_text, now_text,
};
