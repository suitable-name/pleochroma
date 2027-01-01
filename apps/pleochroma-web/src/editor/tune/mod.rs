//! The Optimize tab's Tune view in the browser: the design's tiers tuned by hand, one at a
//! time (`ui/editor/tune_tab.slint`, `tune_chart.slint` and `tune_metric_legend.slint`, state in
//! `ui/editor/tune_model.slint`).
//!
//! # Flow
//!
//! The rules and the plain views come from `pleochroma_editor::tune_view`: the tier list
//! (`order`), the small sweep's basis, cache and reading (`mini_sweep`), the chart marks, the
//! readout and the sentences (`present`, `text`). This module keeps the page's own window
//! state for them, one [`Hub`] in a `thread_local!`:
//!
//! - The tier list follows the open design. `design_changed`, called by
//!   `editor::edit::finish_edit_after_solve` beside `table::sync`, refreshes the list and the
//!   picked tier's panel at once, marks the chart stale when its basis no longer matches the
//!   design, and restarts a single-shot timer of `SETTLE_MS`.
//! - A repeating timer of `TICK_MS` looks at the editor, the Tune view and the running small
//!   sweep, as the desktop's does: a change of the shared selection, of the Baseline or of the
//!   running sweep reaches the view within a tick. The view exists in the Advanced interface
//!   only; while it is not the chosen view (`TuneModel.chosen`), no sweep runs.
//! - The small sweep runs in the analysis Worker as `SolveRequest::AngleSweep` under
//!   `JobKey::TuneSweep` (`chart`): it waits there while the Angle Sweep, Design Paths or the
//!   Tilt Performance sweep holds that Worker. Its sweep is the design without the picked
//!   tier's own angle ([`Basis`]), so a nudge of the picked tier keeps the chart valid and an
//!   edit of another tier makes it stale; a newer basis replaces it, and the lane's answer, a
//!   cache hit or the epoch decides which answer is shown.
//!
//! Every angle change goes through the edit path the tier table and the Angle Sweep dialog use
//! (`actions`), so each is one undo step and the tiers that follow a relation follow in the
//! same step. No borrow of the hub is held across a call into the editor or into Slint.

mod actions;
mod chart;
mod push;

pub(in crate::editor) use actions::settle_angle;

use self::push::{figure_names, figure_of};
use super::baseline;
use crate::{
    AppWindow, TuneModel,
    app::{
        Ctx,
        push::{MessageKind, show_message},
    },
    workers,
};
use pleochroma_cut_core::{Design, TierId};
use pleochroma_editor::{
    sweep::{SweepOutcome, SweepRow, sweepable_tiers},
    tune_view::{
        ANGLE_EPSILON_DEG, Basis, Cache, ChartMarks, InputsCache, ListInput, NO_TUNABLE_TIER,
        OPEN_DESIGN, PAIR_HEADING, Refusals, SETTLE_MS, TICK_MS, TierInfo, TuneTierRowView,
        Visibility, accepted_positions, angle_display, apply_custom_order, baseline_angles, chart_marks,
        jump_target, listed_tier, move_tier, next_untuned, order_ids, positions_of,
        tier_infos, tier_row_views, title_text, tuning_order,
    },
};
use pleochroma_web_core::{
    jobs::JobKey,
    tier_text::{ANGLE_DROPPED, Target, TierText, shown_text, target_of},
    typed_draft::TypedDraft,
};
use slint::{ComponentHandle as _, Timer, TimerMode};
use std::{cell::RefCell, collections::BTreeSet, time::Duration};

thread_local! {
    /// The window's Tune state; see the module doc comment for why it is a `thread_local!`.
    static HUB: RefCell<Hub> = RefCell::new(Hub::new());
    /// Looks at the editor, the Tune view and the running small sweep every `TICK_MS`.
    static TICK_TIMER: Timer = Timer::default();
    /// Fires `SETTLE_MS` after the last `design_changed` that was not followed by another one.
    static SETTLE_TIMER: Timer = Timer::default();
}

/// Runs `f` on the window's Tune state when the thread-local is accessible.
fn with_hub<R>(f: impl FnOnce(&mut Hub) -> R) -> Option<R> {
    HUB.try_with(|cell| f(&mut cell.borrow_mut())).ok()
}

/// What the editor looked like at the last rebuild of the tier list.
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
    /// The picked tier's angle, as a bit pattern.
    angle: u64,
}

/// What a rebuild of the tier list and the picked tier's panel pushes into `TuneModel`.
struct RebuildOut {
    has_design: bool,
    tiers: Vec<TuneTierRowView>,
    status: String,
    selection: SelectionOut,
}

/// What the small sweep's state pushes into `TuneModel`.
struct SweepOut {
    state: i32,
    progress: f32,
    stale: bool,
    can_jump: bool,
    clear_chart: bool,
    visible: Visibility,
    chart: Option<ChartOut>,
}

/// The chart, the legend and the readout of a freshly presented sweep.
struct ChartOut {
    marks: ChartMarks,
    rows: Vec<SweepRow>,
    visible: Visibility,
}

/// The picked tier's panel as plain data.
#[derive(Default)]
struct SelectionOut {
    has_selection: bool,
    title: String,
    angle_text: String,
    buttons: SelectionButtons,
    pair_names: Vec<String>,
}

/// Which of the picked tier's action buttons can be pressed.
#[derive(Default)]
struct SelectionButtons {
    can_accept: bool,
    can_revert: bool,
    can_next: bool,
}

impl SelectionOut {
    /// No picked tier: the panel stays hidden and Pair With empty.
    fn none() -> Self {
        Self::default()
    }
}

/// What the window's Tune view knows.
struct Hub {
    /// The design epoch last seen.
    epoch: u64,
    /// The design generation last seen.
    generation: u64,
    /// The listed tiers, in design order.
    infos: Vec<TierInfo>,
    /// Their design positions in the order they are listed.
    order: Vec<usize>,
    /// The order the cutter gave them, by stable tier ID (empty: the tuning order), kept for the
    /// design's session.
    custom_order: Vec<TierId>,
    /// The Baseline's angle of every tier of the design.
    baseline: Vec<Option<f64>>,
    /// The tiers accepted in this session, by stable tier ID.
    accepted: BTreeSet<TierId>,
    /// The design positions of [`Hub::accepted`] in the design now; refreshed by every rebuild.
    accepted_at: BTreeSet<usize>,
    /// The shared editor selection, when that design tier is present in the Tune list.
    selected: Option<usize>,
    /// The other tiers Pair With offers, as the combo lists them after its heading.
    partners: Vec<usize>,
    /// The list or the picked tier's panel has to be built again.
    dirty: bool,
    list_key: Option<ListKey>,
    // --- The small sweep ---
    cache: Cache,
    /// The digest of the design's inputs, walked when the design moved and not every tick.
    inputs: InputsCache,
    /// The sweep on show (possibly stale) and what it is a sweep of.
    shown: Option<(Basis, SweepOutcome)>,
    /// Counts the sweeps shown.
    shown_version: u64,
    /// The sweep running in the analysis Worker: its basis and its token.
    run: Option<(Basis, u64)>,
    /// Bumped by every submitted or stopped sweep; an answer of another token is dropped.
    token: u64,
    /// 0..1 of the running sweep.
    progress: f32,
    /// The bases whose sweep could not run, each with why: not tried again.
    refused: Refusals,
    chart_key: Option<ChartKey>,
    /// The chart row under the pointer.
    hover: Option<usize>,
    /// Presentation only: independent of the objective, sweep basis and cache.
    visible_metrics: Visibility,
    /// Counts restarts of the settle timer; an older timer callback is ignored.
    settle_serial: u64,
    /// The design changed and has not settled yet: a stale chart waits for the timer.
    settle_waiting: bool,
    /// Whether the Tune view was showing at the last tick.
    was_active: bool,
    /// The angle typed into the box and not applied yet.
    angle: TypedDraft<TierText>,
    /// What the angle box shows now.
    angle_owner: Option<TierText>,
}

impl Hub {
    fn new() -> Self {
        Self {
            epoch: 0,
            generation: 0,
            infos: Vec::new(),
            order: Vec::new(),
            custom_order: Vec::new(),
            baseline: Vec::new(),
            accepted: BTreeSet::new(),
            accepted_at: BTreeSet::new(),
            selected: None,
            partners: Vec::new(),
            dirty: true,
            list_key: None,
            cache: Cache::default(),
            inputs: InputsCache::default(),
            shown: None,
            shown_version: 0,
            run: None,
            token: 0,
            progress: 0.0,
            refused: Refusals::default(),
            chart_key: None,
            hover: None,
            visible_metrics: Visibility::default(),
            settle_serial: 0,
            settle_waiting: false,
            was_active: false,
            angle: TypedDraft::default(),
            angle_owner: None,
        }
    }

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
        self.partners.clear();
        self.dirty = true;
        self.list_key = None;
        self.angle.discard();
        self.angle_owner = None;
        self.forget_sweeps();
    }

    /// Drops every drawn sweep and the running one.
    fn forget_sweeps(&mut self) {
        self.cache.clear();
        self.shown = None;
        self.run = None;
        self.refused.clear();
        self.chart_key = None;
        self.hover = None;
        self.progress = 0.0;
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
}

/// Whether `tier` is a listed tier the cutter can tune.
fn is_tunable(infos: &[TierInfo], tier: usize) -> bool {
    infos
        .iter()
        .any(|info| info.index == tier && info.tunable())
}

/// Stops a running small sweep: it is no longer wanted, and its answer is dropped.
pub(super) fn stop_running() {
    let had_run = with_hub(|hub| {
        let had_run = hub.run.take().is_some();
        if had_run {
            hub.token = hub.token.wrapping_add(1);
        }
        had_run
    })
    .unwrap_or(false);
    if had_run && let Ok(pool) = workers::pool() {
        pool.cancel_job(JobKey::TuneSweep);
    }
}

/// The window and the timer: wires the callbacks, fills the figure combo, starts the tick and
/// looks at the editor once.
pub fn wire(ui: &AppWindow, ctx: &Ctx) {
    let model = ui.global::<TuneModel>();
    model.set_figure_names(push::model_of(figure_names()));
    push::push_metrics(ui, &[], Visibility::default());
    actions::wire(ui, ctx);
    let c = ctx.clone();
    TICK_TIMER.with(|timer| {
        timer.start(
            TimerMode::Repeated,
            Duration::from_millis(TICK_MS),
            move || tick(&c),
        );
    });
    tick(ctx);
}

/// Looks at the editor, the Tune view and the running small sweep once.
pub fn tick(ctx: &Ctx) {
    tick_with(ctx, None);
}

/// [`tick`] with the basis the settle timer already worked out (`Basis::of`), when it is still
/// the picked tier's basis of this design.
fn tick_with(ctx: &Ctx, basis_once: Option<Basis>) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<TuneModel>();
    if !model.get_chosen() {
        // Nobody looks: the worker stops, the cache stays.
        let _ = with_hub(|hub| hub.was_active = false);
        stop_running();
        return;
    }
    let became_active = with_hub(|hub| {
        let was = hub.was_active;
        hub.was_active = true;
        if !was {
            hub.dirty = true;
            hub.hover = None;
        }
        !was
    })
    .unwrap_or(false);
    let (epoch, generation, selected_index, design) = {
        let app = ctx.state.borrow();
        let selected = app
            .selected_tier
            .and_then(|tier| i32::try_from(tier).ok())
            .unwrap_or(-1);
        match app.design.as_ref() {
            Some(state) => (
                app.design_epoch,
                state.session.current_generation(),
                selected,
                Some(state.session.design.clone()),
            ),
            None => (app.design_epoch, 0, selected, None),
        }
    };
    let previous_epoch = with_hub(|hub| hub.epoch).unwrap_or(epoch);
    if previous_epoch != epoch {
        stop_running();
        let _ = with_hub(|hub| hub.reset_for_design(epoch));
    }
    let key = ListKey {
        epoch,
        generation,
        baseline: baseline::marker(),
        selected: selected_index,
    };
    let need_rebuild = with_hub(|hub| {
        hub.generation = generation;
        hub.dirty || hub.list_key.as_ref() != Some(&key)
    })
    .unwrap_or(false);
    if need_rebuild {
        let rebuilt = with_hub(|hub| {
            let out = build_rebuild(hub, design.as_ref(), selected_index);
            hub.list_key = Some(key);
            hub.dirty = false;
            out
        });
        if let Some(out) = rebuilt {
            push::apply_rebuild(&ui, out);
        }
    }
    if became_active {
        select_initial(ctx);
    }
    drive_sweep(&ui, ctx, design.as_ref(), basis_once);
}

/// The first open of the Tune view: when the editor has no selected tier yet, picks the first
/// tier in the tuning order that can be tuned.
fn select_initial(ctx: &Ctx) {
    let selected = ctx
        .state
        .try_borrow()
        .ok()
        .is_none_or(|app| app.selected_tier.is_some());
    if selected {
        return;
    }
    let first = with_hub(|hub| {
        hub.order
            .iter()
            .copied()
            .find(|&tier| is_tunable(&hub.infos, tier))
    })
    .flatten();
    if let Some(tier) = first.and_then(|tier| i32::try_from(tier).ok()) {
        actions::select_tier(ctx, tier);
    }
}

/// Builds the tier list and the picked tier's panel from `design`.
fn build_rebuild(hub: &mut Hub, design: Option<&Design>, selected_index: i32) -> RebuildOut {
    let Some(design) = design else {
        hub.infos.clear();
        hub.order.clear();
        hub.selected = None;
        hub.partners.clear();
        return RebuildOut {
            has_design: false,
            tiers: Vec::new(),
            status: OPEN_DESIGN.to_owned(),
            selection: SelectionOut::none(),
        };
    };
    hub.infos = tier_infos(design);
    hub.accepted_at = accepted_positions(&hub.accepted, design);
    let default_order = tuning_order(&hub.infos);
    hub.order = apply_custom_order(&default_order, &positions_of(&hub.custom_order, design));
    let selected = listed_tier(&hub.infos, selected_index);
    if hub.selected != selected {
        hub.selected = selected;
        hub.hover = None;
    }
    hub.baseline = baseline::current().map_or_else(
        || vec![None; design.tiers.len()],
        |(_, snapshot)| baseline_angles(&snapshot.design, design),
    );
    let tiers = tier_row_views(&ListInput {
        infos: &hub.infos,
        order: &hub.order,
        baseline: &hub.baseline,
        accepted: &hub.accepted_at,
        selected: hub.selected,
    });
    let status = if hub.infos.iter().any(TierInfo::tunable) {
        String::new()
    } else {
        NO_TUNABLE_TIER.to_owned()
    };
    let epoch = hub.epoch;
    let selection = selection_view(hub, design, epoch);
    RebuildOut {
        has_design: true,
        tiers,
        status,
        selection,
    }
}

/// The picked tier's panel: its title, angle box, button states and Pair With entries.
fn selection_view(hub: &mut Hub, design: &Design, epoch: u64) -> SelectionOut {
    let picked = hub
        .selected
        .and_then(|tier| hub.infos.iter().find(|info| info.index == tier).cloned())
        .filter(TierInfo::tunable);
    let Some(info) = picked else {
        hub.partners.clear();
        hub.angle_owner = None;
        hub.angle.discard();
        return SelectionOut::none();
    };
    let angle = design
        .tiers
        .get(info.index)
        .map_or(info.angle_deg, |tier| tier.angle_deg);
    let start = hub.baseline.get(info.index).copied().flatten();
    let can_revert = start.is_some_and(|start| (start - angle).abs() > ANGLE_EPSILON_DEG);
    let can_next = {
        let infos = &hub.infos;
        next_untuned(
            &hub.order,
            hub.selected,
            &|tier| is_tunable(infos, tier),
            &hub.accepted_at,
        )
        .is_some()
    };
    let selected = info.index;
    hub.partners = sweepable_tiers(design)
        .into_iter()
        .filter(|&tier| tier != selected)
        .collect();
    let mut pair_names = vec![PAIR_HEADING.to_owned()];
    pair_names.extend(hub.partners.iter().map(|&tier| {
        hub.infos
            .iter()
            .find(|other| other.index == tier)
            .map_or_else(
                || format!("Tier {}", tier + 1),
                |other| {
                    if other.name == other.code || other.code.is_empty() {
                        other.name.clone()
                    } else {
                        format!("{} {}", other.code, other.name)
                    }
                },
            )
    }));
    let shown = angle_display(angle);
    hub.angle_owner = design.tier_id_at(info.index).map(|tier| TierText {
        epoch,
        tier,
        saved: shown.clone(),
    });
    let angle_text = match &hub.angle_owner {
        Some(owner) => shown_text(&mut hub.angle, owner),
        None => shown,
    };
    SelectionOut {
        has_selection: true,
        title: title_text(&info),
        angle_text,
        buttons: SelectionButtons {
            can_accept: true,
            can_revert,
            can_next,
        },
        pair_names,
    }
}

/// The basis of the picked tier's small sweep when the design settles, for the tick to show or
/// start it: `Basis::of` the design as it is now.
fn settle_basis(ctx: &Ctx) -> Option<Basis> {
    let ui = ctx.ui.upgrade()?;
    let model = ui.global::<TuneModel>();
    if !model.get_chosen() {
        return None;
    }
    let tier =
        with_hub(|hub| hub.selected.filter(|&tier| is_tunable(&hub.infos, tier))).flatten()?;
    let app = ctx.state.borrow();
    let state = app.design.as_ref()?;
    Some(Basis::of(&state.session.design, app.design_epoch, tier))
}

/// The design changed (`finish_edit_after_solve`): refreshes the view at once, marks the chart
/// stale when its basis no longer matches, and restarts the settle timer.
pub fn design_changed(ctx: &Ctx) {
    drop_angle_of_a_removed_tier(ctx);
    let Some(serial) = with_hub(|hub| {
        hub.settle_serial = hub.settle_serial.wrapping_add(1);
        hub.settle_waiting = true;
        hub.settle_serial
    }) else {
        return;
    };
    restart_settle(ctx, serial, Duration::from_millis(SETTLE_MS));
    tick(ctx);
}

/// The shared selection changed: a typed angle is applied to the tier it was typed for, then
/// the Tune list follows at once.
pub fn selection_changed(ctx: &Ctx) {
    let _ = settle_angle(ctx);
    tick(ctx);
}

/// Says that a typed angle is dropped because its tier was removed, before the rebuild drops it
/// without a word.
fn drop_angle_of_a_removed_tier(ctx: &Ctx) {
    let Some(owner) = with_hub(|hub| hub.angle.held().map(|(owner, _)| owner.clone())).flatten()
    else {
        return;
    };
    let gone = ctx.state.try_borrow().is_ok_and(|app| {
        app.design.as_ref().is_some_and(|state| {
            target_of(&owner, app.design_epoch, &state.session.design) == Target::TierGone
        })
    });
    if gone {
        let _ = with_hub(|hub| hub.angle.discard());
        show_message(ctx, MessageKind::Info, ANGLE_DROPPED);
    }
}

/// Restarts the single-shot settle timer; an older callback is dropped by its serial.
fn restart_settle(ctx: &Ctx, serial: u64, delay: Duration) {
    let c = ctx.clone();
    SETTLE_TIMER.with(|timer| {
        timer.start(TimerMode::SingleShot, delay, move || {
            settle_fired(&c, serial);
        });
    });
}

/// The design stayed still for `SETTLE_MS` (or the chart was asked to redraw): the small sweep
/// is worked out for the basis now and shown or started.
fn settle_fired(ctx: &Ctx, serial: u64) {
    let settle = with_hub(|hub| {
        if hub.settle_serial != serial {
            return false;
        }
        hub.settle_waiting = false;
        true
    })
    .unwrap_or(false);
    if !settle {
        return;
    }
    let basis = settle_basis(ctx);
    tick_with(ctx, basis);
}

/// Draws the small sweep again after `/redraw`: what was drawn is dropped and the timer starts a
/// new one.
pub(super) fn redraw_sweep(ctx: &Ctx) {
    let Some(serial) = with_hub(|hub| {
        hub.forget_sweeps();
        hub.settle_serial = hub.settle_serial.wrapping_add(1);
        hub.settle_waiting = false;
        hub.settle_serial
    }) else {
        return;
    };
    restart_settle(ctx, serial, Duration::ZERO);
}

/// Brings the small sweep up to date for the picked tier: starts a sweep when the design
/// settled and no sweep of the basis now is drawn, running or failed, and shows what there is.
fn drive_sweep(
    ui: &AppWindow,
    ctx: &Ctx,
    design: Option<&Design>,
    basis_once: Option<Basis>,
) {
    let tier = with_hub(|hub| {
        hub.selected
            .filter(|&tier| is_tunable(&hub.infos, tier))
    })
    .flatten();
    let Some((tier, design)) = tier.zip(design) else {
        clear_sweep(ui);
        return;
    };
    let Some((basis, start)) = with_hub(|hub| {
        let (epoch, generation) = (hub.epoch, hub.generation);
        let requested = basis_once.filter(|basis| basis.epoch == epoch && basis.tier == tier);
        let basis = requested.unwrap_or_else(|| {
            let digest = hub.inputs.digest(design, epoch, generation, tier);
            Basis::with_inputs(design, epoch, tier, digest)
        });
        if hub.shown.as_ref().map(|(shown, _)| shown) != Some(&basis)
            && let Some(outcome) = hub.cache.get(&basis).cloned()
        {
            hub.shown = Some((basis.clone(), outcome));
            hub.shown_version += 1;
        }
        let fresh = hub.shown.as_ref().is_some_and(|(shown, _)| *shown == basis);
        let running = hub.run.as_ref().is_some_and(|(run, _)| *run == basis);
        let failed = hub.refused.reason(&basis).is_some();
        // A stale chart waits for the design to settle; no chart at all starts at once.
        let waiting = hub.shown.is_some() && hub.settle_waiting;
        let start = !fresh && !running && !failed && !waiting;
        (basis, start)
    }) else {
        return;
    };
    if start {
        chart::submit(ctx, design, tier, basis.clone());
    }
    show_sweep(ui, design, tier, &basis);
}

/// Clears the chart and stops the running sweep: the Tune view has no tier to draw.
fn clear_sweep(ui: &AppWindow) {
    let had_run = with_hub(|hub| {
        let had_run = hub.run.take().is_some();
        if had_run {
            hub.token = hub.token.wrapping_add(1);
        }
        hub.shown = None;
        hub.hover = None;
        hub.progress = 0.0;
        hub.chart_key = None;
        had_run
    })
    .unwrap_or(false);
    if had_run && let Ok(pool) = workers::pool() {
        pool.cancel_job(JobKey::TuneSweep);
    }
    let model = ui.global::<TuneModel>();
    model.set_sweep_state(0);
    model.set_sweep_stale(false);
    model.set_can_jump(false);
    if !model.get_chart_commands().is_empty() {
        let visible = with_hub(|hub| hub.visible_metrics).unwrap_or_default();
        push::clear_chart(ui, visible);
    }
}

/// Pushes the sweep's state and, when it changed, the chart, legend and readout.
fn show_sweep(ui: &AppWindow, design: &Design, tier: usize, basis: &Basis) {
    let model = ui.global::<TuneModel>();
    let figure = figure_of(&model);
    let current = design.tiers.get(tier).map_or(0.0, |found| found.angle_deg);
    let commands_empty = model.get_chart_commands().is_empty();
    let out = with_hub(|hub| {
        let fresh = hub.shown.as_ref().is_some_and(|(shown, _)| shown == basis);
        let progress = hub.progress;
        let visible = hub.visible_metrics;
        let shown_version = hub.shown_version;
        let chart_key = hub.chart_key;
        let shown = hub.shown.as_ref().map(|(_, outcome)| {
            let valid = outcome.valid_count() > 0;
            let can_jump = fresh && jump_target(&outcome.rows, figure, current).is_some();
            let key = ChartKey {
                version: shown_version,
                figure,
                angle: current.to_bits(),
            };
            let redraw = chart_key.as_ref() != Some(&key);
            (valid, can_jump, key, redraw)
        });
        if let Some((valid, can_jump, key, redraw)) = shown {
            let chart = if redraw {
                let chart = hub.shown.as_ref().map(|(_, outcome)| ChartOut {
                    marks: chart_marks(&outcome.rows, figure, current),
                    rows: outcome.rows.clone(),
                    visible,
                });
                hub.chart_key = Some(key);
                hub.hover = None;
                chart
            } else {
                None
            };
            SweepOut {
                state: if valid { 2 } else { 3 },
                progress,
                stale: !fresh,
                can_jump,
                clear_chart: false,
                visible,
                chart,
            }
        } else {
            let drawing = hub.run.is_some();
            let had_key = hub.chart_key.take().is_some();
            if had_key || !commands_empty {
                hub.hover = None;
            }
            SweepOut {
                state: i32::from(drawing),
                progress,
                stale: false,
                can_jump: false,
                clear_chart: had_key || !commands_empty,
                visible,
                chart: None,
            }
        }
    });
    if let Some(out) = out {
        push::apply_sweep(ui, out);
    }
}
