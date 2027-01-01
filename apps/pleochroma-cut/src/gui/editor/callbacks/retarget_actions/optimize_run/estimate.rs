//! The Optimize tab's line on how long a search may take.
//!
//! What belongs to the shown plan is kept in [`SCOPE`]; what depends on a setting is asked for
//! again each time, from the same [`SearchSettings::search_budget`] the search uses.

use super::{STEP_MS, probe, settings_from_ui};
use crate::{
    MainWindow, RetargetModel,
    gui::{
        editor::retarget::{
            RetargetPlan,
            search::{SearchSettings, estimate_text},
        },
        window_local::window_local,
    },
};
use pleochroma_cut_core::Design;
use slint::ComponentHandle;
use std::sync::Arc;

/// Shown when no crown or pavilion facet could vary.
pub(super) const NOTHING_TO_SEARCH: &str =
    "Nothing to search: no crown or pavilion facet has an angle of its own to vary.";

/// What the shown plan says about a search, whatever the settings are.
#[derive(Clone, Copy)]
pub(super) struct SearchScope {
    /// How many angles may vary.
    pub(super) free: usize,
    /// The part of the change the Shift makes.
    pub(super) part: f64,
}

window_local! {
    /// The scope of the plan in the table; `None` while no plan is shown.
    pub(super) static SCOPE: Option<SearchScope>, holds: |_| false;
}

/// The estimate line for the plan of `scope` under `settings`; empty without a plan.
/// `step_ms` is the measured cost of one step, `None` before it is known.
#[must_use]
pub(super) fn estimate_line(
    scope: Option<SearchScope>,
    settings: &SearchSettings,
    step_ms: Option<f64>,
) -> String {
    match scope {
        None => String::new(),
        Some(SearchScope { free: 0, .. }) => NOTHING_TO_SEARCH.to_string(),
        Some(scope) => estimate_text(settings.search_budget(scope.free, scope.part), step_ms),
    }
}

/// Re-reads the three combo boxes: the objective's description, the number of angles that
/// may vary and the time estimate.
pub(in super::super) fn refresh_estimate(ui: &MainWindow) {
    let model = ui.global::<RetargetModel>();
    let settings = settings_from_ui(ui);
    let scope = SCOPE.with(|scope| *scope);
    model.set_objective_description(settings.preset.description().into());
    model.set_free_tier_count(
        scope.map_or(0, |scope| i32::try_from(scope.free).unwrap_or(i32::MAX)),
    );
    let text = estimate_line(scope, &settings, STEP_MS.with(|timing| *timing));
    model.set_estimate_text(text.into());
}

/// Called whenever Optimize mode has (re)built the Shift plan it starts from: shows how many
/// angles can vary and starts timing one evaluation.
pub(in super::super) fn prepare_for_plan(
    ui: &MainWindow,
    design: &Arc<Design>,
    plan: &Arc<RetargetPlan>,
    generation: u64,
) {
    let settings = settings_from_ui(ui);
    let key = probe::key(generation, settings, plan.n_to());
    probe::begin_probe(ui, design, plan, settings, key);
    let free = probe::free_tiers(key, plan.moving_count());
    SCOPE.set(Some(SearchScope {
        free,
        part: plan.part,
    }));
    refresh_estimate(ui);
}

/// Clear stale counts and supersede the worker when no plan is shown.
pub(in super::super) fn clear_probe(ui: &MainWindow) {
    probe::invalidate();
    SCOPE.set(None);
    let model = ui.global::<RetargetModel>();
    model.set_free_tier_count(0);
    model.set_estimate_text("".into());
}
