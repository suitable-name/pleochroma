//! The stone rows' actions of the browser's Rough Planner: box poses, Lock / Unlock, Reason,
//! Re-Fit This Piece and Free Orientation.
//!
//! Every action is one undo step of `ModelHistory::edit_stones`. A pose, a lock and a Reason are
//! choices for the stone (`StoneChoice`); a re-fit and a turn by hand change the layout itself
//! and are kept as a changed layout beside the planned ones, so undo brings the planned stone
//! back. Every press and every end of a job is told at the stone (`StoneNotes`), and an answer
//! is wanted as long as its stone is the same stone of the same list.
//!
//! Re-Fit This Piece runs the Worker's `RoughJob::Refit` job with a kit loaded on the page
//! (`load_design_kit` over the cached measures). Free Orientation builds its `FreeKit` on the
//! page (`free_kit`) after one zero-delay timer lets the stone's note paint, because the kit
//! cannot be serialized and the drag needs it at hand.

use super::{
    super::{
        Planner, mailbox, push_history_flags, run, settle::settle_or_say, view, with_state,
    },
    committed_layout, layout_for_edit, sync,
};
use crate::{
    AppWindow, RoughPlanModel,
    app::{
        Ctx,
        push::{MessageKind, show_message},
    },
    editor::guide::raise,
};
use glam::DVec3;
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{
    crystal_axis::CrystalOrientation,
    rough_plan::{
        DesignHull, PlacedStone, PlanSettings, RoughLayout, RoughModel,
        job::{
            DesignStore, FreeKit, StoredMeasures, fit_in_original_frame, free_kit, load_design_kit,
            load_locked_hulls, owned_measures, rebuilt_exact_fit,
        },
        measure::DesignMeasure,
        orientation::{PlanSettingsOverrides, StoneChoice},
        rescale_pose,
        shaped::ShapedCtx,
    },
};
use pleochroma_editor::{
    guide::viewing_events::{ROUGH_STONE_LOCKED, ROUGH_STONE_REASON_GIVEN},
    rough_planner::{
        axis::{
            landing::{Landed, Refitted, commit_turn, land_refit, turn_goes_on},
            notes::StoneKey,
            stone::{
                ACTION_FREE, ACTION_LOCK, ACTION_POSE, ACTION_REASON, ACTION_REFIT,
                FITTED_AGAIN_NOTE, FITTING_AGAIN_NOTE, GETTING_READY_NOTE, NO_FIT_NOTE,
                NO_JOB_NOTE, TURN_NOTE, turned_axes, with_lock_flipped, with_pose, with_reason,
            },
        },
        results::effective_id,
    },
};
use pleochroma_vault::model::{solid_extents::StoredSolidExtents, solid_hull::SolidHull};
use pleochroma_web_core::solve::rough::{RoughAnswer, RoughJob};
use slint::{ComponentHandle, Model, Timer};
use std::{collections::BTreeMap, time::Duration};

/// The stone being turned by hand: the list it belongs to, its place in it, its kit and the
/// layout as it sits now.
pub struct Turn {
    /// The result list (`plan_epoch`) the kit was made for.
    epoch: u64,
    /// The history revision `layout` was read at.
    revision: u64,
    /// The stone.
    pub(super) key: StoneKey,
    /// What the turning needs.
    kit: FreeKit,
    /// The layout as it sits now (the turn is baked in).
    pub(super) layout: RoughLayout,
}

/// Mirrors the stone being turned by hand into the window. The turn ends, and its note goes,
/// when its list is gone, another result is selected or the stone was locked. After an edit of
/// the history (an Undo) the layout is read again.
pub(super) fn push_turning(ui: &AppWindow) {
    let selected = ui.global::<RoughPlanModel>().get_selected_result();
    let stone = with_state(|state| {
        let ended = state.axis.turning.as_ref().is_some_and(|turn| {
            !turn_goes_on(
                state.plan_epoch == turn.epoch,
                selected,
                turn.key,
                &state.history.overrides,
            )
        });
        if ended {
            if let Some(turn) = state.axis.turning.take() {
                state.axis.stone_notes.clear(turn.key);
            }
        } else {
            read_again(state);
        }
        state
            .axis
            .turning
            .as_ref()
            .and_then(|turn| i32::try_from(turn.key.stone).ok())
            .unwrap_or(-1)
    });
    ui.global::<RoughPlanModel>().set_free_stone(stone);
}

/// Reads the layout of the stone being turned from the history again when the history moved
/// on.
fn read_again(state: &mut Planner) {
    let revision = state.history.revision;
    let Some(key) = state
        .axis
        .turning
        .as_ref()
        .filter(|turn| turn.revision != revision)
        .map(|turn| turn.key)
    else {
        return;
    };
    let layout = committed_layout(state, key.result as usize).cloned();
    if let (Some(turn), Some(layout)) = (state.axis.turning.as_mut(), layout) {
        turn.layout = layout;
        turn.revision = revision;
    }
}

/// An action of the stone rows: box pose, free orientation on or off, re-fit, lock or unlock, or
/// the Reason.
pub(super) fn stone_action(ctx: &Ctx, stone: i32, action: i32, text: &str) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    if ui.global::<RoughPlanModel>().get_running() {
        return;
    }
    if action != ACTION_REASON && !settle_or_say(ctx) {
        return;
    }
    let Some(key) = selected_stone(&ui, stone) else {
        return;
    };
    // While a stone is worked on only its Reason can change; the row says why.
    if action != ACTION_REASON && with_state(|state| state.axis.stone_notes.is_working(key)) {
        return;
    }
    // An action during a drag acts on the stone as it is shown; dropping the drag would lock
    // or explain the stone as it sat before.
    finish_turn(ctx);
    match action {
        // A box pose is no event the guides watch: only a Reason the cutter gave is.
        ACTION_POSE => {
            edit_choice(ctx, &ui, key, |choice| with_pose(choice, text, None));
        }
        ACTION_LOCK => {
            let mut locked = false;
            let done = edit_choice(ctx, &ui, key, |choice| {
                let next = with_lock_flipped(choice);
                locked = next.locked;
                Some(next)
            });
            if done && locked {
                raise(ctx, ROUGH_STONE_LOCKED);
            }
        }
        ACTION_REASON => give_reason(ctx, &ui, key, text),
        ACTION_REFIT => start_refit(ctx, &ui, key),
        ACTION_FREE => toggle_free(ctx, &ui, key),
        _ => {}
    }
}

/// Whether the shown results have the stone `key`.
fn stone_exists(key: StoneKey) -> bool {
    with_state(|state| {
        layout_for_edit(state, key.result as usize)
            .is_some_and(|layout| (key.stone as usize) < layout.stones.len())
    })
}

/// The stone `stone` of the selected result, as the key its choices are kept by.
fn selected_stone(ui: &AppWindow, stone: i32) -> Option<StoneKey> {
    let result = u32::try_from(ui.global::<RoughPlanModel>().get_selected_result()).ok()?;
    let stone = u32::try_from(stone).ok()?;
    Some(StoneKey { result, stone }).filter(|&key| stone_exists(key))
}

/// The cutter typed into the Reason of `stone`: the text is kept until it is applied, and the
/// stone's row shows it. Without the echo, a Reason that is applied and undone in one pass
/// would leave the row as it was, and the field would not notice.
pub(super) fn reason_edited(ctx: &Ctx, stone: i32, text: &str) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    if ui.global::<RoughPlanModel>().get_running() {
        return;
    }
    let Some(key) = selected_stone(&ui, stone) else {
        return;
    };
    with_state(|state| state.reasons.type_into(key, text));
    let rows = ui.global::<RoughPlanModel>().get_stone_rows();
    for index in 0..rows.row_count() {
        if let Some(mut row) = rows.row_data(index).filter(|row| row.stone == stone) {
            row.reason = text.into();
            rows.set_row_data(index, row);
        }
    }
}

/// Gives stone `key` the Reason `text` as one undo step and drops the draft of it.
fn give_reason(ctx: &Ctx, ui: &AppWindow, key: StoneKey, text: &str) {
    with_state(|state| state.reasons.remove(key));
    let done = edit_choice(ctx, ui, key, |choice| {
        Some(with_reason(choice, text))
    });
    if done && !text.trim().is_empty() {
        raise(ctx, ROUGH_STONE_REASON_GIVEN);
    }
}

/// Gives every stone the Reason that is being typed for it; a Reason is never refused. The
/// draft of a stone that is gone is dropped.
pub(in crate::planner) fn settle_reasons(ctx: &Ctx, ui: &AppWindow) {
    let drafts = with_state(|state| state.reasons.take());
    if drafts.is_empty() {
        return;
    }
    // A Reason given during a drag acts on the stone as it is shown.
    finish_turn(ctx);
    for (key, text) in drafts {
        if stone_exists(key) {
            give_reason(ctx, ui, key, &text);
        }
    }
}

/// Changes the choice for a stone through `change` (it gives `None` to refuse) as one undo step,
/// and mirrors it into the rows and the 3D view. `false` when nothing was changed.
fn edit_choice(
    ctx: &Ctx,
    ui: &AppWindow,
    key: StoneKey,
    change: impl FnOnce(&StoneChoice) -> Option<StoneChoice>,
) -> bool {
    let changed = with_state(|state| {
        let current = state
            .history
            .overrides
            .stone_choice(key.result, key.stone)
            .cloned()
            .unwrap_or_default();
        let Some(next) = change(&current) else {
            return false;
        };
        let ok = state
            .history
            .edit_stones(|overrides, _| overrides.set_stone_choice(key.result, key.stone, next));
        state.after_history();
        ok
    });
    if !changed {
        return false;
    }
    push_history_flags(ui);
    sync(ctx, ui);
    view::fit_changed(ctx);
    true
}

/// Everything a re-fit or a turn by hand needs about stone `stone` of result `result`.
struct StoneJob {
    key: StoneKey,
    before: PlacedStone,
    entry_id: i64,
    model: RoughModel,
    settings: PlanSettings,
    rough: Option<CrystalOrientation>,
    rules: PlanSettingsOverrides,
    material: String,
    tail: Vec<PlacedStone>,
    tail_local: Vec<(i64, PlacedStone)>,
}

/// The job for the stone `key`, or `None` while the results carry no model.
fn stone_job(state: &Planner, key: StoneKey) -> Option<StoneJob> {
    let plan = state.shown.as_ref()?;
    let layout = layout_for_edit(state, key.result as usize)?;
    let before = *layout.stones.get(key.stone as usize)?;
    let entry_id = effective_id(&plan.statuses, before.entry_id)?;
    let mut rules = plan.overrides.clone();
    let setting = rules.designs.remove(&before.entry_id);
    rules.designs.clear();
    rules
        .designs
        .extend(setting.map(|setting| (entry_id, setting)));
    let tail: Vec<_> = layout.stones.iter().skip(1).copied().collect();
    let tail_local = tail
        .iter()
        .filter_map(|stone| {
            let local = effective_id(&plan.statuses, stone.entry_id)?;
            Some((
                stone.entry_id,
                PlacedStone {
                    entry_id: local,
                    ..*stone
                },
            ))
        })
        .collect();
    Some(StoneJob {
        key,
        entry_id,
        before,
        model: plan.model.clone(),
        settings: plan.settings,
        rough: plan.model.orientation,
        rules,
        material: plan.material_name.clone(),
        tail,
        tail_local,
    })
}

/// A [`DesignStore`] over the page's cached measurements of the candidate designs.
struct PageStore<'a> {
    measures: &'a BTreeMap<i64, DesignMeasure>,
    material: Option<GemMaterial>,
}

impl DesignStore for PageStore<'_> {
    fn measures(&self, ids: &[i64]) -> Result<StoredMeasures<'_>, String> {
        let mut stored: BTreeMap<i64, StoredSolidExtents> = BTreeMap::new();
        let mut hulls: BTreeMap<i64, SolidHull> = BTreeMap::new();
        for &id in ids {
            let Some(measure) = self.measures.get(&id) else {
                continue;
            };
            stored.insert(id, measure.stored);
            if let Some(hull) = &measure.hull {
                hulls.insert(id, hull.clone());
            }
        }
        Ok(owned_measures(stored, hulls))
    }

    fn measure_now(&self, _id: i64) -> Option<StoredMeasures<'static>> {
        None
    }

    fn material(&self, _name: &str) -> Option<GemMaterial> {
        self.material.clone()
    }
}

/// Writes the note of stone `key` and mirrors it into its row.
fn tell(ctx: &Ctx, ui: &AppWindow, key: StoneKey, text: &str, level: i32) {
    with_state(|state| state.axis.stone_notes.tell(key, text, level));
    sync(ctx, ui);
}

/// Re-Fit This Piece: the kit is loaded on the page over the cached measures, the Worker fits
/// the piece again, and the answer replaces the stone.
fn start_refit(ctx: &Ctx, ui: &AppWindow, key: StoneKey) {
    let Some(job) = with_state(|state| stone_job(state, key)) else {
        tell(ctx, ui, key, NO_JOB_NOTE, 3);
        return;
    };
    let material = run::material_of(ctx, &job.material);
    let kit = with_state(|state| {
        let catalog = PageStore {
            measures: state.measures.all(),
            material,
        };
        load_design_kit(&catalog, job.entry_id, job.rough, &job.rules, &job.material)
    });
    let kit = match kit {
        Ok(kit) => kit,
        Err(message) => {
            tell(ctx, ui, key, &message, 3);
            return;
        }
    };
    let epoch = with_state(|state| {
        state.axis.stone_notes.start(key, FITTING_AGAIN_NOTE);
        state.plan_epoch
    });
    sync(ctx, ui);
    let before = job.before;
    let request = RoughJob::Refit {
        kit: Box::new(kit),
        model: job.model.clone(),
        settings: job.settings,
        stone: Box::new(job.before),
        orient: None,
        place: key,
    };
    let weak = ui.as_weak();
    mailbox::send(ctx, request, None, move |ctx, answer| {
        if let Some(ui) = weak.upgrade() {
            finish_refit(ctx, &ui, epoch, key, &before, answer);
        }
    });
}

/// The answer of a re-fit arrived: it replaces the stone as one undo step, or says why not.
/// While a plan is prepared or runs the list belongs to that run, so only the state changes;
/// the end of the run shows it.
fn finish_refit(
    ctx: &Ctx,
    ui: &AppWindow,
    epoch: u64,
    key: StoneKey,
    before: &PlacedStone,
    answer: Result<RoughAnswer, pleochroma_web_core::solve_error::SolveError>,
) {
    let answer: Result<Refitted, String> = match answer {
        Ok(RoughAnswer::Refitted(Some(fitted))) => Ok(fitted),
        Ok(RoughAnswer::Refitted(None)) => Err(NO_FIT_NOTE.to_string()),
        Ok(_) => Err("The planner worker answered a different request.".to_string()),
        Err(error) => Err(error.to_string()),
    };
    // A drag under way is committed first: the re-fitted layout would otherwise keep the
    // dragged stone without its choice.
    if answer.is_ok() && with_state(|state| state.plan_epoch == epoch) {
        finish_turn(ctx);
    }
    let (landed, running) = with_state(|state| {
        let shown = (state.plan_epoch == epoch)
            .then(|| layout_for_edit(state, key.result as usize))
            .flatten();
        let landed = land_refit(
            &mut state.history,
            &mut state.axis.stone_notes,
            shown.as_ref(),
            key,
            before,
            answer,
        );
        if landed == Landed::Applied {
            let others = state.axis.stone_notes.outcomes_beside(key);
            state.after_history();
            let notes = &mut state.axis.stone_notes;
            notes.give_back(others);
            notes.tell(key, FITTED_AGAIN_NOTE, 1);
        }
        (landed, state.run.is_running())
    });
    match landed {
        Landed::ListGone => show_message(
            ctx,
            MessageKind::Info,
            "The layouts were replaced meanwhile, so the piece was not fitted again.",
        ),
        Landed::Applied | Landed::Noted if running => {}
        Landed::Applied => {
            push_history_flags(ui);
            sync(ctx, ui);
            view::fit_changed(ctx);
        }
        Landed::Noted => sync(ctx, ui),
    }
}

/// Free Orientation on or off for the stone `key` (a single-stone exact fit).
fn toggle_free(ctx: &Ctx, ui: &AppWindow, key: StoneKey) {
    let active = with_state(|state| {
        state
            .axis
            .turning
            .as_ref()
            .is_some_and(|turn| turn.key == key)
    });
    if active {
        with_state(|state| {
            state.axis.turning = None;
            state.axis.stone_notes.clear(key);
        });
        sync(ctx, ui);
        return;
    }
    let exact = with_state(|state| {
        layout_for_edit(state, key.result as usize)
            .is_some_and(|layout| layout.exact_fit && key.stone == 0)
    });
    if !exact {
        return;
    }
    let Some(job) = with_state(|state| stone_job(state, key)) else {
        tell(ctx, ui, key, NO_JOB_NOTE, 3);
        return;
    };
    let epoch = with_state(|state| {
        // One stone is turned at a time: the turn of another one ends first.
        if let Some(other) = state.axis.turning.take() {
            state.axis.stone_notes.clear(other.key);
        }
        state.axis.stone_notes.start(key, GETTING_READY_NOTE);
        state.plan_epoch
    });
    sync(ctx, ui);
    let c = ctx.clone();
    let weak = ui.as_weak();
    // The "Getting the stone ready..." note shows first: the kit is built on the next event turn.
    Timer::single_shot(Duration::ZERO, move || {
        if let Some(ui) = weak.upgrade() {
            build_free(&c, &ui, epoch, &job);
        }
    });
}

/// Builds the free-turn kit of `job` on the page over the cached measures.
fn build_free(ctx: &Ctx, ui: &AppWindow, epoch: u64, job: &StoneJob) {
    let key = job.key;
    let selected = ui.global::<RoughPlanModel>().get_selected_result();
    let (same_list, goes_on) = with_state(|state| {
        let same_list = state.plan_epoch == epoch;
        let goes_on = turn_goes_on(same_list, selected, key, &state.history.overrides);
        (same_list, goes_on)
    });
    if !same_list {
        return;
    }
    if !goes_on {
        with_state(|state| state.axis.stone_notes.clear(key));
        sync(ctx, ui);
        return;
    }
    let material = run::material_of(ctx, &job.material);
    let kit = with_state(|state| {
        let store = PageStore {
            measures: state.measures.all(),
            material: material.clone(),
        };
        load_design_kit(&store, job.entry_id, job.rough, &job.rules, &job.material)
    });
    let kit = match kit {
        Ok(kit) => kit,
        Err(message) => {
            tell(ctx, ui, key, &message, 3);
            return;
        }
    };
    if job.tail.len() != job.tail_local.len() {
        tell(
            ctx,
            ui,
            key,
            "A locked design has no local match, so the stone cannot be turned safely.",
            3,
        );
        return;
    }
    let local: Vec<PlacedStone> = job.tail_local.iter().map(|(_, stone)| *stone).collect();
    let freed = with_state(|state| {
        let store = PageStore {
            measures: state.measures.all(),
            material: material.clone(),
        };
        let local_hulls = load_locked_hulls(&store, &local, &[]);
        let tail_hulls: Vec<DesignHull> = job
            .tail_local
            .iter()
            .filter_map(|(source, stone)| {
                let mut hull = local_hulls
                    .iter()
                    .find(|hull| hull.entry_id == stone.entry_id)?
                    .clone();
                hull.entry_id = *source;
                Some(hull)
            })
            .collect();
        free_kit(
            &kit,
            &job.model,
            &job.settings,
            job.tail.clone(),
            &tail_hulls,
        )
    });
    let kit = match freed {
        Ok(kit) => kit,
        Err(message) => {
            tell(ctx, ui, key, &message, 3);
            return;
        }
    };
    let layout = with_state(|state| layout_for_edit(state, key.result as usize));
    let Some(layout) = layout else {
        return;
    };
    with_state(|state| {
        state.axis.turning = Some(Turn {
            epoch,
            revision: state.history.revision,
            key,
            kit,
            layout,
        });
    });
    tell(ctx, ui, key, TURN_NOTE, 0);
}

/// Whether a stone is being turned by hand in the shown result.
pub(in crate::planner) fn is_turning() -> bool {
    with_state(|state| state.axis.turning.is_some())
}

/// A drag of `(dx, dy)` pixels turns the stone being turned by hand, seen from a camera with the
/// directions `right` and `up`. Returns the result whose stone changed, for the view to draw
/// again; `None` when nothing turned (no stone is being turned, or nothing fits the new
/// position).
pub(in crate::planner) fn turn(
    ctx: &Ctx,
    right: DVec3,
    up: DVec3,
    dx: f32,
    dy: f32,
) -> Option<usize> {
    ctx.ui.upgrade()?;
    with_state(|state| {
        let (result, changed) = {
            let turn = state.axis.turning.as_ref()?;
            let stone = turn.layout.stones.get(turn.key.stone as usize)?;
            let axes = turned_axes(stone.pose.axes, right, up, dx, dy);
            // The kit's hull is the library entry's; the layout keeps its own design id.
            let entry_id = stone.entry_id;
            let kit = &turn.kit;
            let fit = rescale_pose(
                &kit.region,
                &kit.hull,
                axes,
                &kit.settings,
                kit.ctx.as_ref().and_then(ShapedCtx::fit_mesh),
            )?;
            let fit = fit_in_original_frame(fit, kit.offset_mm);
            let changed =
                rebuilt_exact_fit(&fit, &kit.hull, entry_id, kit.model_volume_mm3, &kit.tail);
            (turn.key.result as usize, changed)
        };
        let turn = state.axis.turning.as_mut()?;
        if turn.layout == changed {
            return None;
        }
        turn.layout = changed;
        Some(result)
    })
}

/// The drag ended, or an action needs the stone as it is shown: the stone as it sits now is one
/// undo step (a changed layout, and the pose as the choice for the stone so the row says
/// "overridden"). Nothing is written when no stone is being turned, or when it sits as the
/// history holds it (a press without a turn).
pub(in crate::planner) fn finish_turn(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let applied = with_state(|state| {
        let Some(turn) = state
            .axis
            .turning
            .as_ref()
            .filter(|turn| turn.epoch == state.plan_epoch)
        else {
            return false;
        };
        let key = turn.key;
        let turned = turn.layout.clone();
        let Some(committed) = committed_layout(state, key.result as usize).cloned() else {
            return false;
        };
        if !commit_turn(&mut state.history, &committed, &turned, key) {
            return false;
        }
        state.after_history();
        let revision = state.history.revision;
        if let Some(turn) = state.axis.turning.as_mut() {
            turn.revision = revision;
        }
        true
    });
    if applied {
        push_history_flags(&ui);
        sync(ctx, &ui);
        view::fit_changed(ctx);
    }
}
