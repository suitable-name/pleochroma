//! The Optimize tab's Tune view: the design's tiers tuned by hand, one at a time
//! (`ui/components/editor_inspector/tune_tab.slint`, state in `ui/models/tune.slint`).
//!
//! Tune is the hand-driven partner of Optimize. It lists the tiers in a tuning order (pavilion
//! main, crown main, then the other crown tiers, the other pavilion tiers and the girdle tiers;
//! the cutter can reorder them for the session), and for the picked tier it draws a mini sweep of
//! the tier's angle, offers the nudge buttons, Pair With (the Angle Sweep dialog in Two Tiers
//! mode, prefilled), Accept, Revert This Tier and Next Tier. The view exists in the Advanced
//! interface only.
//!
//! The tier list and its order, "Next Tier", the Baseline's angles, the mini sweep's plan, cache
//! and reading, the rows, the chart's marks and the sentences are
//! `pleochroma_editor::tune_view`'s, which the browser uses too.
//!
//! - [`drive`] -- what a look of the timer does with the editor and the mini sweep.
//! - [`mini_sweep`] -- the worker thread of the coarse one-tier sweep.
//! - [`present`] -- the pushes into `TuneModel`.
//! - [`rules`] -- whether the view is on screen and what to do about the small sweep.
//! - [`actions`] -- the answers to the model's callbacks: every angle change goes through the
//!   same edit path the tier table and the Angle Sweep dialog use, one undo step each.
//! - [`selection`] -- the shared design-tier selection, mirrored from the editor and updated
//!   by Tune row clicks and Next Tier without changing the active inspector tab.
//!
//! # Threads and state
//!
//! Everything runs on the UI thread except the mini sweep's worker, which a timer polls. The
//! state is one [`Hub`] per window in a window holder, like the Baseline's and the Trials';
//! no borrow of it is held across a call into the editor or into Slint, except the timer's own
//! pushes, which call nothing that comes back here.
//!
//! The mini sweep is drawn for a `tune_view::Basis`: the design without the picked tier's own
//! angle. A nudge of the picked tier keeps the chart valid (its ring moves along the line); an
//! edit of any other tier makes it stale, and it is drawn again once the design has stayed
//! still for [`SETTLE`]. All sweeps run under the Grading tray, never the viewport's lighting.
//! A sweep holds a job ticket while it runs and waits while another job holds the cores. While
//! the view cannot be seen, no sweep runs.

mod actions;
pub(in crate::gui::editor) use actions::saved_angle;
mod drive;
mod metrics;
mod mini_sweep;
mod present;
mod rules;
mod selection;
#[cfg(test)]
mod tests;

use self::{
    drive::{Seen, SweepShown},
    rules::{Place, tune_visible},
};
use crate::{
    EditorModel, MainWindow, ParametersModel, TuneModel, ViewportModel,
    bridge::render_thread::RenderContext,
    gui::{
        background::PolledJob,
        editor::{
            callbacks::{baseline_marker, snapshot_for_compare},
            state::{EditorState, flat_tier_identity},
            trials::window_catalogue,
        },
        long_jobs::JobTicket,
        model_sync::set_options,
        solid_preview::preview_state::{SolidLastSolved, SolidPreviewState},
    },
};
use pleochroma_cut_core::{Design, TierId};
use pleochroma_editor::{
    sweep::{SweepOutcome, sweepable_tiers},
    tune_view::{
        ANGLE_EPSILON_DEG, Basis, Cache, ListInput, NO_TUNABLE_TIER, OPEN_DESIGN, PAIR_HEADING,
        Refusals, SETTLE_MS, TICK_MS, TierInfo, Visibility, accepted_positions, angle_display,
        apply_custom_order, baseline_angles, figure_names, listed_tier, move_tier, next_untuned,
        order_ids, positions_of, step_target, tier_infos, tier_row_views, title_text,
        tuning_order,
    },
};
use slint::{ComponentHandle, ModelRc, SharedString, Timer, TimerMode, VecModel, Weak};
use std::{
    cell::RefCell,
    collections::BTreeSet,
    rc::Rc,
    sync::{Arc, Mutex, atomic::Ordering},
    time::{Duration, Instant},
};

/// How often the timer looks at the editor, the Tune view and the running mini sweep.
const TICK: Duration = Duration::from_millis(TICK_MS);

/// How long the design must stay still before a stale mini sweep is drawn again.
const SETTLE: Duration = Duration::from_millis(SETTLE_MS);

/// How long after a refused thread the sweep is tried again.
const RETRY_AFTER: Duration = Duration::from_secs(5);

crate::gui::window_local::window_local! {
    /// The window's Tune state.
    static HUB: Hub, holds: |hub| hub.deps.is_some();
}

/// The handles the actions and the timer need.
struct Deps {
    state: Rc<RefCell<EditorState>>,
    render_ctx: Arc<Mutex<RenderContext>>,
    preview_state: Arc<SolidPreviewState>,
    solid_last_solved: SolidLastSolved,
}

/// What the editor looked like at the last rebuild of the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ListKey {
    epoch: u64,
    generation: u64,
    /// The Baseline's epoch and whether one is held.
    baseline: (u64, bool),
    /// The shared selection, in design order (never a position in Tune's reordered list).
    selected: i32,
}

/// The mini sweep chart as last pushed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ChartKey {
    /// Counts the sweeps shown.
    version: u64,
    figure: usize,
    /// The tier's angle, as a bit pattern.
    angle: u64,
}

/// The mini sweep chart on screen: what it was drawn for, and whether one is drawn at all.
#[derive(Debug, Default)]
struct ChartOnScreen {
    key: Option<ChartKey>,
    drawn: bool,
}

impl ChartOnScreen {
    /// Whether the chart of `key` must be pushed. It counts as drawn from now on.
    fn show(&mut self, key: ChartKey) -> bool {
        self.drawn = true;
        self.key.replace(key) != Some(key)
    }

    /// Whether a drawn chart must be taken away. Nothing is drawn from now on.
    fn clear(&mut self) -> bool {
        self.key = None;
        std::mem::take(&mut self.drawn)
    }

    /// The sweeps were dropped: the next chart is pushed whatever its key. The old one is still
    /// on screen.
    const fn forget_sweeps(&mut self) {
        self.key = None;
    }
}

/// What the window's Tune view knows.
struct Hub {
    ui: Option<Weak<MainWindow>>,
    deps: Option<Rc<Deps>>,
    /// Calls [`tick_now`]; stopped (dropped) with the window.
    timer: Timer,
    /// The design epoch last seen.
    epoch: u64,
    /// The design generation last seen, and when it last moved.
    generation: u64,
    changed_at: Instant,
    /// The listed tiers, in design order.
    infos: Vec<TierInfo>,
    /// Their design positions in the order they are listed.
    order: Vec<usize>,
    /// The order the cutter gave them, by stable tier ID (empty: the tuning order), kept for the
    /// design's session.
    custom_order: Vec<TierId>,
    /// The Baseline's angle of every tier of the design.
    baseline: Vec<Option<f64>>,
    /// The tiers accepted in this session, by stable tier ID: a reorder, a rename or a removal
    /// elsewhere never moves a tick to another tier.
    accepted: BTreeSet<TierId>,
    /// The design positions of [`Hub::accepted`] in the design now; refreshed by every rebuild.
    accepted_at: BTreeSet<usize>,
    /// The shared editor selection, when that design tier is present in the Tune list; its
    /// position at the last look, for drawing the list.
    selected: Option<usize>,
    /// The picked tier by stable ID: what every action acts on.
    picked: Option<TierId>,
    /// The other tiers Pair With offers, as the combo lists them after its heading.
    partners: Vec<TierId>,
    /// The list or the selected panel has to be built again.
    dirty: bool,
    list_key: Option<ListKey>,
    // --- The mini sweep ---
    cache: Cache,
    /// The design of the last look.
    seen: Option<Seen>,
    /// The basis of the picked tier for the design of the last look.
    basis: Option<Basis>,
    /// The sweep's state as last pushed.
    sweep_shown: Option<SweepShown>,
    /// How often the design was copied (tests).
    #[cfg(test)]
    designs_taken: u32,
    /// How often a basis was built (tests).
    #[cfg(test)]
    bases_built: u32,
    /// The sweep on show (possibly stale) and what it is a sweep of.
    shown: Option<(Basis, SweepOutcome)>,
    /// Counts the sweeps shown.
    shown_version: u64,
    /// The running sweep, its basis and the ticket that says it runs (`None` in a test, which
    /// has no window).
    run: Option<(PolledJob<SweepOutcome>, Basis, Option<JobTicket>)>,
    /// The sentence of the job the sweep waits for, set at the look that was refused.
    waits_for: Option<String>,
    /// The bases whose sweep could not run, each with why: not tried again.
    refused: Refusals,
    /// When a sweep whose thread was refused may be started again.
    retry_at: Option<Instant>,
    /// The sentence of the refused thread, until a start succeeds.
    no_thread: Option<String>,
    chart: ChartOnScreen,
    /// The chart row under the pointer.
    hover: Option<usize>,
    /// Presentation only: independent of the objective, sweep basis and cache.
    visible_metrics: Visibility,
}

impl Default for Hub {
    fn default() -> Self {
        Self {
            ui: None,
            deps: None,
            timer: Timer::default(),
            epoch: 0,
            generation: 0,
            changed_at: Instant::now(),
            infos: Vec::new(),
            order: Vec::new(),
            custom_order: Vec::new(),
            baseline: Vec::new(),
            accepted: BTreeSet::new(),
            accepted_at: BTreeSet::new(),
            selected: None,
            picked: None,
            partners: Vec::new(),
            dirty: true,
            list_key: None,
            cache: Cache::default(),
            seen: None,
            basis: None,
            sweep_shown: None,
            #[cfg(test)]
            designs_taken: 0,
            #[cfg(test)]
            bases_built: 0,
            shown: None,
            shown_version: 0,
            run: None,
            waits_for: None,
            refused: Refusals::default(),
            retry_at: None,
            no_thread: None,
            chart: ChartOnScreen::default(),
            hover: None,
            visible_metrics: Visibility::default(),
        }
    }
}

impl Hub {
    /// Another design opened: nothing of the one before applies.
    fn reset_for_design(&mut self, epoch: u64) {
        self.epoch = epoch;
        self.infos.clear();
        self.order.clear();
        self.custom_order.clear();
        self.baseline.clear();
        self.accepted.clear();
        self.accepted_at.clear();
        self.selected = None;
        self.picked = None;
        self.partners.clear();
        self.dirty = true;
        self.list_key = None;
        self.seen = None;
        self.basis = None;
        self.forget_sweeps();
    }

    /// Moves the tier at design position `at` one place in the listed order and keeps the
    /// result by ID; `false`, and nothing changed, when it cannot move.
    fn move_in_order(&mut self, at: usize, up: bool) -> bool {
        let mut order = self.order.clone();
        if !move_tier(&mut order, at, up) {
            return false;
        }
        self.custom_order = order_ids(&order, &self.infos);
        self.dirty = true;
        true
    }

    /// The identity of the listed tier at design position `tier`, `None` when it is not listed.
    fn identity_at(&self, tier: usize) -> Option<String> {
        let id = self.infos.iter().find(|info| info.index == tier)?.id?;
        Some(flat_tier_identity(self.epoch, id))
    }

    /// The identity of the tier an arrow picks from the row of `identity`: the next row in
    /// `delta`'s direction that can be tuned.
    fn neighbour(&self, identity: &str, delta: i32) -> Option<String> {
        let position = self
            .order
            .iter()
            .position(|&tier| self.identity_at(tier).as_deref() == Some(identity))?;
        let target = step_target(&self.order, position, delta, &|tier| {
            is_tunable(&self.infos, tier)
        })?;
        self.identity_at(target)
    }

    /// Shows or hides the curve `index`; `false` when there is no such curve. Nothing else of
    /// the view changes.
    fn toggle_curve(&mut self, index: i32) -> bool {
        self.visible_metrics.toggle(index)
    }

    /// The tier of Pair With's entry `index` (after the combo's heading).
    fn partner(&self, index: i32) -> Option<TierId> {
        self.partners.get(usize::try_from(index).ok()?).copied()
    }

    /// Drops every drawn sweep and the running one.
    fn forget_sweeps(&mut self) {
        self.cache.clear();
        self.shown = None;
        self.run = None;
        self.refused.clear();
        self.chart.forget_sweeps();
        self.sweep_shown = None;
        self.hover = None;
    }

    /// One look at everything; see the module doc comment.
    fn tick(&mut self, now: Instant) {
        let Some(ui) = self.ui.as_ref().and_then(Weak::upgrade) else {
            return;
        };
        let Some(deps) = self.deps.clone() else {
            return;
        };
        if !tune_showing(&ui) {
            self.rest();
            return;
        }
        let materials = window_catalogue().held_revision();
        let (epoch, generation, has_design) = {
            let Ok(state) = deps.state.try_borrow() else {
                return;
            };
            self.look(&state, materials);
            (
                state.design_epoch.load(Ordering::Relaxed),
                state.current_generation(),
                state.has_design,
            )
        };
        if generation != self.generation {
            self.generation = generation;
            self.changed_at = now;
        }
        let key = ListKey {
            epoch,
            generation,
            baseline: baseline_marker(),
            selected: ui.global::<EditorModel>().get_selected_tier_index(),
        };
        if (self.dirty || self.list_key != Some(key))
            && let Some(design) = self.kept_design()
        {
            self.rebuild(&ui, &design, has_design);
            self.list_key = Some(key);
            self.dirty = false;
        }
        self.drive_sweep(&ui, &deps, now);
    }

    /// Nobody looks: the worker stops and gives its ticket back, the cache stays.
    fn rest(&mut self) {
        self.run = None;
    }

    /// Builds the tier list and the selected tier's panel again.
    fn rebuild(&mut self, ui: &MainWindow, design: &Design, has_design: bool) {
        let model = ui.global::<TuneModel>();
        model.set_has_design(has_design);
        if !has_design {
            self.infos.clear();
            self.order.clear();
            self.selected = None;
            self.show_selection(ui, design);
            present::push_tiers(ui, self.epoch, Vec::new());
            model.set_status_text(OPEN_DESIGN.into());
            return;
        }
        self.infos = tier_infos(design);
        self.accepted_at = accepted_positions(&self.accepted, design);
        let default_order = tuning_order(&self.infos);
        self.order = apply_custom_order(&default_order, &positions_of(&self.custom_order, design));
        let selected = listed_tier(
            &self.infos,
            ui.global::<EditorModel>().get_selected_tier_index(),
        );
        if self.selected != selected {
            self.selected = selected;
            self.hover = None;
        }
        self.baseline = snapshot_for_compare().map_or_else(
            || vec![None; design.tiers.len()],
            |(before, _label)| baseline_angles(&before, design),
        );
        present::push_tiers(
            ui,
            self.epoch,
            tier_row_views(&ListInput {
                infos: &self.infos,
                order: &self.order,
                baseline: &self.baseline,
                accepted: &self.accepted_at,
                selected: self.selected,
            }),
        );
        let status = if self.infos.iter().any(TierInfo::tunable) {
            ""
        } else {
            NO_TUNABLE_TIER
        };
        model.set_status_text(status.into());
        self.show_selection(ui, design);
    }

    /// Fills the selected tier's panel: its title, angle box, buttons and Pair With entries.
    fn show_selection(&mut self, ui: &MainWindow, design: &Design) {
        let model = ui.global::<TuneModel>();
        let info = self
            .selected
            .and_then(|tier| self.infos.iter().find(|info| info.index == tier))
            .filter(|info| info.tunable());
        let Some(info) = info else {
            model.set_has_selection(false);
            model.set_title("".into());
            model.set_angle_text("".into());
            model.set_can_accept(false);
            model.set_can_revert(false);
            model.set_can_next(false);
            self.picked = None;
            model.set_tier_id("".into());
            self.partners.clear();
            set_options(&model.get_pair_names(), &[], |new| model.set_pair_names(new));
            return;
        };
        let angle = design
            .tiers
            .get(info.index)
            .map_or(info.angle_deg, |tier| tier.angle_deg);
        model.set_has_selection(true);
        model.set_title(title_text(info).into());
        model.set_angle_text(angle_display(angle).into());
        model.set_can_accept(true);
        let start = self.baseline.get(info.index).copied().flatten();
        model.set_can_revert(start.is_some_and(|start| (start - angle).abs() > ANGLE_EPSILON_DEG));
        let infos = &self.infos;
        model.set_can_next(
            next_untuned(
                &self.order,
                self.selected,
                &|tier| is_tunable(infos, tier),
                &self.accepted_at,
            )
            .is_some(),
        );
        let selected = info.index;
        self.picked = design.tier_id_at(selected);
        model.set_tier_id(
            self.picked
                .map_or_else(Default::default, |id| flat_tier_identity(self.epoch, id))
                .into(),
        );
        // A tier without an ID is in neither list, so an entry and its partner keep one place.
        let others: Vec<(usize, TierId)> = sweepable_tiers(design)
            .into_iter()
            .filter(|&tier| tier != selected)
            .filter_map(|tier| Some((tier, design.tier_id_at(tier)?)))
            .collect();
        self.partners = others.iter().map(|&(_, id)| id).collect();
        let mut names = vec![SharedString::from(PAIR_HEADING)];
        names.extend(others.iter().map(|&(tier, _)| {
            self.infos
                .iter()
                .find(|other| other.index == tier)
                .map_or_else(
                    || SharedString::from(format!("Tier {}", tier + 1)),
                    |other| {
                        if other.name == other.code || other.code.is_empty() {
                            SharedString::from(other.name.as_str())
                        } else {
                            SharedString::from(format!("{} {}", other.code, other.name))
                        }
                    },
                )
        }));
        set_options(&model.get_pair_names(), &names, |new| model.set_pair_names(new));
        model.set_pair_index(0);
    }
}

/// The line over the chart: why this basis has no sweep, else which run it waits for, else why
/// no thread could be started; empty when none of these holds.
fn note_text<'a>(
    refused: Option<&'a str>,
    waits_for: Option<&'a str>,
    no_thread: Option<&'a str>,
) -> &'a str {
    refused.or(waits_for).or(no_thread).unwrap_or("")
}

/// Whether a sweep may be started at `now` after the refusal that set `retry_at`.
fn may_try_again(retry_at: Option<Instant>, now: Instant) -> bool {
    retry_at.is_none_or(|at| now >= at)
}

/// Whether `tier` is a listed tier the cutter can tune.
fn is_tunable(infos: &[TierInfo], tier: usize) -> bool {
    infos
        .iter()
        .any(|info| info.index == tier && info.tunable())
}

/// Whether the Tune view is on screen; see [`tune_visible`].
fn tune_showing(ui: &MainWindow) -> bool {
    let editor = ui.global::<EditorModel>();
    let parameters = ui.global::<ParametersModel>();
    tune_visible(Place {
        chosen: ui.global::<TuneModel>().get_chosen(),
        active_tab: ui.get_active_tab(),
        pane_shown: editor.get_pane_shown(),
        panel_open: parameters.get_open(),
        inspector_tab: editor.get_inspector_tab(),
        collapsed: editor.get_inspector_collapsed(),
        panel_tab: parameters.get_panel_tab(),
        view_owner: ui.global::<ViewportModel>().get_view_owner(),
    })
}

/// Runs `action` on the hub; `None` when the hub is borrowed (a callback of ours pumped the
/// event loop).
fn with_hub<R>(action: impl FnOnce(&mut Hub) -> R) -> Option<R> {
    HUB.try_with_mut(action)
}

/// The timer's callback, and the actions' way to show what they changed at once.
fn tick_now() {
    let _ = with_hub(|hub| hub.tick(Instant::now()));
}

/// The editor table, Solid and Diagram share a selection; update Tune after the normal handler.
pub(super) fn selection_changed() {
    tick_now();
}

/// The window and the handles of the hub, for an action; the hub is not borrowed afterwards.
fn handles() -> Option<(MainWindow, Rc<Deps>)> {
    with_hub(|hub| {
        let ui = hub.ui.as_ref().and_then(Weak::upgrade)?;
        Some((ui, hub.deps.clone()?))
    })
    .flatten()
}

/// Wires the Tune view's callbacks and starts the timer that watches the editor and the mini
/// sweep.
pub(super) fn setup_tune(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
) {
    let _ = with_hub(|hub| {
        *hub = Hub::default();
        hub.ui = Some(ui.as_weak());
        hub.deps = Some(Rc::new(Deps {
            state: Rc::clone(state),
            render_ctx: Arc::clone(render_ctx),
            preview_state: Arc::clone(preview_state),
            solid_last_solved: Arc::clone(solid_last_solved),
        }));
        hub.timer.start(TimerMode::Repeated, TICK, tick_now);
    });
    let model = ui.global::<TuneModel>();
    let names: Vec<SharedString> = figure_names().into_iter().map(SharedString::from).collect();
    model.set_figure_names(ModelRc::new(VecModel::from(names)));
    metrics::push(ui, &[], Visibility::default());
    actions::wire(ui);
}

