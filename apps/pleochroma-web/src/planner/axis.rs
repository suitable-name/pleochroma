//! The Crystal Axis of the browser's Rough Planner: the card of the rough's axis, the
//! orientation rule of the plan and of one design, and the stone rows of the selected result.
//!
//! The pure logic is the shared editor and core code (`pleochroma_editor::rough_planner::axis`
//! for the rule form, the stone rows and the stone menu's choices, and
//! `pleochroma_cut_core::crystal_axis` and `rough_plan::orientation` for the axis and rules);
//! this module is the page's glue:
//!
//! - the Crystal Axis card (`ui/planner/axis_card.slint`): Unknown or Known, the angles, Align
//!   to Face, Align to Edge, Fit to Crystal Length and the drag of the axis in the 3D view, each
//!   one undo step of the rough's history. From Color Zones is not offered in the browser.
//! - the rule editor (`ui/planner/rule_editor.slint`): the plan's rule and the rule of one
//!   design, each edit one undo step through `ModelHistory::edit_overrides`.
//! - the stone rows (`ui/planner/stone_rows.slint`): the pose, lock, reason, re-fit and free
//!   orientation of one stone.
//!
//! Every edit pushes the card, the rules, the result rows with their cut plan lines and the
//! stone rows again, and the 3D view draws the axis line and turns it on a drag.

mod fields;
mod rules;
mod stones;
pub(super) use fields::settle_fields;
pub(super) use stones::{finish_turn, is_turning, settle_reasons, turn as turn_stone};

use super::{Planner, push_history_flags, run, settle, steps, view, with_state};
use crate::{AppWindow, RoughPlanModel, RoughStoneRow, app::Ctx};
use pleochroma::optics::materials::{GemMaterial, OpticalCharacter};
use pleochroma_cut_core::{
    crystal_axis::{ColorPresetMemo, CrystalOrientation, orientation_sentence_for_character},
    material::is_biaxial,
    rough_plan::{
        DesignPlacement, PlacedStone, RoughLayout, RoughModel,
        candidates::design_placements,
        job::{locked_reasons, locked_stones},
        orientation::{align_to_edge, align_to_face, fit_to_crystal_length_of},
        saved::staleness::DesignStatus,
    },
};
use pleochroma_editor::{
    crystal_axis::has_crystal_axis,
    guide::viewing_events::ROUGH_AXIS_SET,
    rough_planner::{
        axis::{
            notes::{StoneKey, StoneNotes},
            panel::{changed_since_planning, fit_note},
            rows::{
                KnownPlacement, RowInputs, StoneRowData, decorate_cut_plan, rows_note, stone_rows,
            },
            state::PickMode,
        },
        inputs::PICK_MATERIAL_MESSAGE,
        results::{cut_plan_text, design_name, effective_id, group_order},
    },
};
use pleochroma_ui_kit::rows::sync_rows;
use pleochroma_vault::model::{solid_extents::StoredSolidExtents, solid_hull::SolidHull};
use fields::{edit_field, push_angles};
use rules::{push_rules, rule_edit};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::collections::BTreeMap;

/// What the page keeps for the Crystal Axis that is not part of the undoable model.
#[derive(Default)]
pub(super) struct AxisPage {
    /// The pick the next click on the 3D view makes.
    pub(super) pick: PickMode,
    /// The note under the axis card (the result of the last pick, fit or typed value) and its
    /// level: `0` neutral, `1` good, `2` weak, `3` error.
    pub(super) note: Option<(String, i32)>,
    /// The answers to the buttons of the stone rows, one per stone.
    pub(super) stone_notes: StoneNotes,
    /// The design whose rule value was refused last, with the sentence.
    pub(super) design_rule_error: Option<(i64, String)>,
    /// The stone being turned by hand, if any.
    pub(super) turning: Option<stones::Turn>,
    /// The material the Plan Settings form has picked, when it is known.
    pub(super) form_material: Option<GemMaterial>,
    /// The page's color-preset memo (`WebApp::color_presets`), for the rule editor and the
    /// stone rows.
    pub(super) presets: ColorPresetMemo,
}

/// Registers the axis card's, the rule editor's and the stone rows' callbacks. Called from
/// `planner::wire`.
pub(super) fn wire(ui: &AppWindow, ctx: &Ctx) {
    let model = ui.global::<RoughPlanModel>();
    // The page's preset memo: the Stone tab asks the same one.
    with_state(|state| state.axis.presets = ctx.state.borrow().color_presets.clone());
    let c = ctx.clone();
    model.on_axis_make_set(move || make_set(&c));
    let c = ctx.clone();
    model.on_axis_unknown(move || {
        if settle::settle_or_say(&c) {
            apply_orientation(&c, None, None);
        }
    });
    let c = ctx.clone();
    model.on_axis_edit(move |field, text| edit_field(&c, field, text.as_str()));
    let c = ctx.clone();
    model.on_axis_pick_start(move |kind| pick_start(&c, kind));
    let c = ctx.clone();
    model.on_axis_fit_length(move || fit_length(&c));
    let c = ctx.clone();
    model.on_rule_edit(move |entry, field, text| {
        rule_edit(&c, entry, field, text.as_str());
    });
    let c = ctx.clone();
    model.on_stone_action(move |stone, action, text| {
        stones::stone_action(&c, stone, action, text.as_str());
    });
    let c = ctx.clone();
    model.on_stone_reason_edited(move |stone, text| {
        stones::reason_edited(&c, stone, text.as_str());
    });
}

/// The name of the material the form has picked.
fn picked_material_name(ui: &AppWindow) -> Option<String> {
    let model = ui.global::<RoughPlanModel>();
    let index = usize::try_from(model.get_material_index()).ok()?;
    with_state(|state| state.choices.get(index).map(|choice| choice.name.clone()))
}

/// Reads the form's picked material into the page's state.
fn refresh_form_material(ctx: &Ctx, ui: &AppWindow) {
    let material = picked_material_name(ui).and_then(|name| run::material_of(ctx, &name));
    with_state(|state| state.axis.form_material = material);
}

/// Mirrors the axis, its words, the pick, the note and the stale warning into the window.
pub(super) fn push_panel(ui: &AppWindow) {
    let model = ui.global::<RoughPlanModel>();
    let (material, orientation, pick, note, stale) = with_state(|state| {
        let stale = state
            .shown
            .as_ref()
            .filter(|plan| !plan.layouts.is_empty())
            .and_then(|plan| {
                changed_since_planning(
                    plan.model.orientation,
                    state.history.model.orientation,
                    &plan.overrides,
                    &state.history.overrides,
                )
            });
        (
            state.axis.form_material.clone(),
            state.history.model.orientation,
            state.axis.pick,
            state.axis.note.clone(),
            stale,
        )
    });
    model.set_axis_available(material.as_ref().is_some_and(has_crystal_axis));
    let biaxial = material
        .as_ref()
        .is_some_and(|material| is_biaxial(material.optical_character));
    model.set_axis_biaxial(biaxial);
    model.set_axis_set(orientation.is_some());
    if let Some(orientation) = orientation {
        push_angles(&model, &orientation);
        // A biaxial stone's axis is named as the gamma direction, any other as the c axis.
        let character = material
            .as_ref()
            .map_or(OpticalCharacter::UniaxialPositive, |material| {
                material.optical_character
            });
        model.set_axis_sentence(
            orientation_sentence_for_character(&orientation, None, character).into(),
        );
    } else {
        model.set_axis_sentence("".into());
    }
    let pick_changed = model.get_axis_pick() != pick.code();
    model.set_axis_pick(pick.code());
    let (text, level) = match note {
        Some(note) => note,
        // A rough without a material cannot set its axis.
        None if material.is_none() => (PICK_MATERIAL_MESSAGE.to_string(), 0),
        None => (String::new(), 0),
    };
    model.set_axis_note(text.into());
    model.set_axis_note_level(level);
    model.set_axis_stale_text(stale.unwrap_or_default().into());
    if pick_changed {
        view::click_meaning_changed(ui);
    }
}

/// The local entry id and title of the selected design row.
fn selected_design(ui: &AppWindow) -> Option<(i64, String)> {
    let model = ui.global::<RoughPlanModel>();
    let result = usize::try_from(model.get_selected_result()).ok()?;
    let group = usize::try_from(model.get_selected_group()).ok()?;
    with_state(|state| {
        let plan = state.shown.as_ref()?;
        let layout = plan.layouts.get(result)?;
        let (entry_id, _) = *group_order(layout).get(group)?;
        Some((entry_id, design_name(&plan.titles, entry_id)))
    })
}

/// The result's layout the cutter edits: the planned one with the changed layout laid over it,
/// or the stone being turned as it sits now.
pub(super) fn layout_for_edit(state: &Planner, result: usize) -> Option<RoughLayout> {
    let committed = committed_layout(state, result)?;
    let turning = state
        .axis
        .turning
        .as_ref()
        .filter(|turn| turn.key.result as usize == result);
    Some(turning.map_or(committed, |turn| &turn.layout).clone())
}

/// Result `result` as the history holds it: the changed layout, else the planned one.
pub(super) fn committed_layout(state: &Planner, result: usize) -> Option<&RoughLayout> {
    let planned = state.shown.as_ref()?.layouts.get(result)?;
    Some(
        u32::try_from(result)
            .ok()
            .and_then(|key| state.history.edits.get(&key))
            .unwrap_or(planned),
    )
}

/// The layouts of the shown results with the changed layouts laid over them.
pub(super) fn layouts_with_edits(state: &Planner) -> Vec<RoughLayout> {
    let Some(plan) = state.shown.as_ref() else {
        return Vec::new();
    };
    plan.layouts
        .iter()
        .enumerate()
        .map(|(index, layout)| {
            u32::try_from(index)
                .ok()
                .and_then(|result| state.history.edits.get(&result))
                .unwrap_or(layout)
                .clone()
        })
        .collect()
}

/// The layout of result `index` as the 3D view draws it: the changed layout with every box pose
/// the cutter chose applied, except the stone being turned by hand, which is drawn as the layout
/// holds it.
pub(super) fn effective_layout_at(state: &Planner, index: usize) -> Option<RoughLayout> {
    let layout = layout_for_edit(state, index)?;
    let mut drawn = pleochroma_editor::rough_planner::hand_off::posed_layout(
        &layout,
        index,
        &state.history.overrides,
    );
    if let Some(turn) = state.axis.turning.as_ref()
        && turn.key.result as usize == index
        && let (Some(held), Some(slot)) = (
            layout.stones.get(turn.key.stone as usize),
            drawn.stones.get_mut(turn.key.stone as usize),
        )
    {
        slot.clone_from(held);
    }
    Some(drawn)
}

/// The stones of the selected result that are locked, for the next plan to keep, with their
/// design ids resolved to the library's entries.
///
/// # Errors
///
/// A message when a locked design is missing from the library or changed since it was saved:
/// the stone cannot be kept and must be unlocked before re-planning.
pub(super) fn locked_for_plan(ui: &AppWindow) -> Result<Vec<PlacedStone>, String> {
    let selected = ui.global::<RoughPlanModel>().get_selected_result();
    let Ok(result) = usize::try_from(selected) else {
        return Ok(Vec::new());
    };
    let Ok(result_key) = u32::try_from(result) else {
        return Ok(Vec::new());
    };
    with_state(|state| {
        let Some(plan) = state.shown.as_ref() else {
            return Ok(Vec::new());
        };
        let Some(layout) = committed_layout(state, result) else {
            return Ok(Vec::new());
        };
        let mut locked = locked_stones(layout, result_key, &state.history.overrides);
        for stone in &mut locked {
            let status = plan.statuses.get(&stone.entry_id);
            let id = effective_id(&plan.statuses, stone.entry_id)
                .filter(|_| status != Some(&DesignStatus::Changed))
                .ok_or(
                    "A locked design is missing or changed. Unlock that stone before re-planning.",
                )?;
            stone.entry_id = id;
        }
        Ok(locked)
    })
}

/// Whether the next plan keeps stones: the selected result has a locked one.
pub(super) fn keeps_stones(ui: &AppWindow) -> bool {
    let selected = ui.global::<RoughPlanModel>().get_selected_result();
    let (Ok(result), Ok(key)) = (usize::try_from(selected), u32::try_from(selected)) else {
        return false;
    };
    with_state(|state| {
        committed_layout(state, result).is_some_and(|layout| {
            !locked_stones(layout, key, &state.history.overrides).is_empty()
        })
    })
}

/// The Reasons the cutter gave the stones [`locked_for_plan`] returns, in the same order, so
/// the plan's new results can give them back to those stones.
pub(super) fn locked_reasons_for_plan(ui: &AppWindow) -> Vec<String> {
    let selected = ui.global::<RoughPlanModel>().get_selected_result();
    let Ok(result) = usize::try_from(selected) else {
        return Vec::new();
    };
    let Ok(result_key) = u32::try_from(result) else {
        return Vec::new();
    };
    with_state(|state| {
        committed_layout(state, result).map_or_else(Vec::new, |layout| {
            locked_reasons(layout, result_key, &state.history.overrides)
        })
    })
}

/// Mirrors the stone rows of the selected result, the design rule editor, the cut plan lines
/// and the stone being turned into the window. Called from `planner::results::push_results`.
pub(super) fn push_rows(ctx: &Ctx, ui: &AppWindow) {
    refresh_form_material(ctx, ui);
    push_rules(ui);
    // First, so that a turn that ended takes its note along and the rows show the layout.
    stones::push_turning(ui);
    let (rows, note) = compute_rows(ctx, ui);
    let model = ui.global::<RoughPlanModel>();
    let result = usize::try_from(model.get_selected_result()).ok();
    let drafts = with_state(|state| state.reasons.clone());
    let answers: Vec<Option<(String, i32, bool)>> = with_state(|state| {
        rows.iter()
            .map(|row| {
                let key = StoneKey {
                    result: u32::try_from(result?).ok()?,
                    stone: u32::try_from(row.stone).ok()?,
                };
                state
                    .axis
                    .stone_notes
                    .of(key)
                    .map(|note| (note.text.clone(), note.level, note.working))
            })
            .collect()
    });
    let key_of = |stone: usize| {
        Some(StoneKey {
            result: u32::try_from(result?).ok()?,
            stone: u32::try_from(stone).ok()?,
        })
    };
    let slint_rows: Vec<RoughStoneRow> = rows
        .iter()
        .zip(answers)
        .map(|(row, answer)| (row, answer.unwrap_or_default()))
        .map(|(row, (note, note_level, working))| RoughStoneRow {
            note: note.into(),
            note_level,
            working,
            stone: i32::try_from(row.stone).unwrap_or(i32::MAX),
            group: i32::try_from(row.group).unwrap_or(i32::MAX),
            title: row.title.as_str().into(),
            angle_text: row.angle_text.as_str().into(),
            status: row.status.as_str().into(),
            status_level: row.status_level,
            color_text: row.color_text.as_str().into(),
            locked: row.locked,
            reason: key_of(row.stone)
                .map_or(row.reason.as_str(), |key| drafts.shown(key, &row.reason))
                .into(),
            pose: i32::from(row.pose),
            can_pose: row.offers.pose,
            can_refit: row.offers.refit,
            can_free: row.offers.free,
        })
        .collect();
    // The rows of one result stay the same elements, so a field keeps the keyboard through a
    // refresh; another result's rows are new ones.
    let other = with_state(|state| {
        let owner = result.map(|result| (state.plan_epoch, result));
        std::mem::replace(&mut state.rows_of, owner) != owner
    });
    if other {
        model.set_stone_rows(ModelRc::new(VecModel::from(slint_rows)));
    } else {
        sync_rows(
            &model.get_stone_rows(),
            slint_rows,
            |row| row.stone,
            |list| model.set_stone_rows(list),
        );
    }
    model.set_stone_rows_note(note.into());
    push_cut_plan(ui, &rows, note);
    super::run::push_limit_field(ui);
}

/// The rows of the selected result, or none while no result is selected, the plan has no rough
/// orientation, or the material is not known.
fn compute_rows(ctx: &Ctx, ui: &AppWindow) -> (Vec<StoneRowData>, &'static str) {
    let no_rows = (Vec::new(), "");
    let model = ui.global::<RoughPlanModel>();
    let Ok(result) = usize::try_from(model.get_selected_result()) else {
        return no_rows;
    };
    let Some((name, stored, hulls)) = with_state(|state| {
        let plan = state.shown.as_ref()?;
        let mut stored: BTreeMap<i64, StoredSolidExtents> = BTreeMap::new();
        let mut hulls: BTreeMap<i64, SolidHull> = BTreeMap::new();
        for (&id, measure) in state.measures.all() {
            stored.insert(id, measure.stored);
            if let Some(hull) = &measure.hull {
                hulls.insert(id, hull.clone());
            }
        }
        Some((plan.material_name.clone(), stored, hulls))
    }) else {
        return no_rows;
    };
    let Some(material) = run::material_of(ctx, &name) else {
        return no_rows;
    };
    let placements: BTreeMap<i64, DesignPlacement> = design_placements(&stored, &hulls);
    let Some(rows) = with_state(|state| {
        let plan = state.shown.as_ref()?;
        let rough = plan.model.orientation?;
        let layout = layout_for_edit(state, result)?;
        let result_index = u32::try_from(result).ok()?;
        let placement_of = |entry_id: i64| {
            effective_id(&plan.statuses, entry_id)
                .and_then(|id| placements.get(&id).copied())
                .map_or(KnownPlacement::Unreadable, KnownPlacement::At)
        };
        Some(stone_rows(&RowInputs {
            layout: &layout,
            result: result_index,
            rough: &rough,
            material: &material,
            rules: &plan.overrides,
            choices: &state.history.overrides,
            // The web planner has no rough color, so no pose is stored for it.
            wizard: &BTreeMap::new(),
            titles: &plan.titles,
            placement_of: &placement_of,
            presets: &state.axis.presets,
        }))
    }) else {
        return no_rows;
    };
    let note = rows_note(&rows);
    (rows, note)
}

/// Writes the Crystal Axis lines into the cut plan text of the selected result and keeps the
/// other results' texts as their saw plans alone.
fn push_cut_plan(ui: &AppWindow, rows: &[StoneRowData], note: &str) {
    let model = ui.global::<RoughPlanModel>();
    let selected = usize::try_from(model.get_selected_result()).ok();
    let results = model.get_results();
    let count = results.row_count();
    let updates: Vec<(usize, String)> = with_state(|state| {
        let Some(plan) = state.shown.as_ref() else {
            return Vec::new();
        };
        (0..count)
            .filter_map(|index| {
                let layout = layout_for_edit(state, index)?;
                let base = cut_plan_text(&layout, &plan.titles, plan.kerf_mm);
                let text = if Some(index) == selected {
                    decorate_cut_plan(&base, rows, note)
                } else {
                    base
                };
                Some((index, text))
            })
            .collect()
    });
    for (index, text) in updates {
        if let Some(mut row) = results.row_data(index)
            && row.cut_plan.as_str() != text.as_str()
        {
            row.cut_plan = text.into();
            results.set_row_data(index, row);
        }
    }
}

/// Mirrors everything about the Crystal Axis into the window: the card, the rules, the result
/// rows with their stone rows, the step cards and the 3D view.
pub(super) fn sync(ctx: &Ctx, ui: &AppWindow) {
    refresh_form_material(ctx, ui);
    push_panel(ui);
    super::results::push_results(ctx, ui);
    steps::push_steps(ui);
}

/// Makes the axis a plain one along the rough's Y axis (the starting point to edit from).
fn make_set(ctx: &Ctx) {
    if !settle::settle_or_say(ctx) {
        return;
    }
    let orientation = with_state(|state| state.history.model.orientation);
    if orientation.is_none() {
        apply_orientation(
            ctx,
            Some(CrystalOrientation::from_angles(0.0, 0.0, None)),
            None,
        );
    }
}

/// Makes `orientation` the rough's Crystal Axis as one undo step, shows `note` under the card,
/// ends any pick and mirrors it all into the window. Setting an axis raises
/// [`ROUGH_AXIS_SET`].
pub(super) fn apply_orientation(
    ctx: &Ctx,
    orientation: Option<CrystalOrientation>,
    note: Option<(String, i32)>,
) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    if ui.global::<RoughPlanModel>().get_running() {
        return;
    }
    with_state(|state| {
        state.history.model.orientation = orientation;
        state.history.commit();
        state.after_history();
        state.axis.note = note;
        state.axis.pick = PickMode::Off;
    });
    push_history_flags(&ui);
    sync(ctx, &ui);
    view::redraw_now(ctx);
    if orientation.is_some() {
        // A tutorial step may wait for the rough's axis to be set.
        crate::editor::guide::raise(ctx, ROUGH_AXIS_SET);
    } else {
        // Unknown raises nothing; a step that reads the fact may now be unmet.
        crate::editor::guide::check_progress(ctx);
    }
}

/// Sets the axis while a drag in the 3D view is under way: no undo step yet, the card and the
/// view follow.
pub(super) fn set_live(ctx: &Ctx, orientation: CrystalOrientation) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    with_state(|state| state.history.model.orientation = Some(orientation));
    push_panel(&ui);
    view::redraw_now(ctx);
}

/// The drag ended: the axis it reached is one undo step.
pub(super) fn finish_live(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let known = with_state(|state| {
        state.history.commit();
        state.after_history();
        state.history.model.orientation.is_some()
    });
    push_history_flags(&ui);
    sync(ctx, &ui);
    if known {
        crate::editor::guide::raise(ctx, ROUGH_AXIS_SET);
    }
}

/// The Second Axis turn the rough's orientation carries, which every new direction keeps.
pub(super) fn current_second() -> Option<f64> {
    with_state(|state| {
        state
            .history
            .model
            .orientation
            .and_then(|orientation| orientation.second_turn_deg)
    })
}

/// The pick the next click on the 3D view makes.
pub(super) fn pick_mode() -> PickMode {
    with_state(|state| state.axis.pick)
}

/// Sets the pick the next click makes and mirrors it into the card.
pub(super) fn set_pick(ctx: &Ctx, pick: PickMode) {
    if let Some(ui) = ctx.ui.upgrade() {
        with_state(|state| state.axis.pick = pick);
        push_panel(&ui);
    }
}

/// Shows `note` under the card and mirrors it.
pub(super) fn set_note(ctx: &Ctx, note: Option<(String, i32)>) {
    if let Some(ui) = ctx.ui.upgrade() {
        with_state(|state| state.axis.note = note);
        push_panel(&ui);
    }
}

/// An "Align to ..." entry: starts the pick (`1` a face, `2` the ends of an edge) or cancels it
/// (`0`). The next clicks on the 3D view make it.
fn pick_start(ctx: &Ctx, kind: i32) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    if ui.global::<RoughPlanModel>().get_running() {
        return;
    }
    // Cancelling a pick starts nothing.
    if kind != 0 && !settle::settle_or_say(ctx) {
        return;
    }
    let (pick, note) = match kind {
        1 => (
            PickMode::Face,
            Some(("Click a face of the rough in the 3D view.".to_string(), 0)),
        ),
        2 => (
            PickMode::EdgeFirst,
            Some((
                "Click the first end of the edge on the rough in the 3D view.".to_string(),
                0,
            )),
        ),
        _ => (PickMode::Off, None),
    };
    with_state(|state| {
        state.axis.pick = pick;
        state.axis.note = note;
    });
    // A pick works on the rough, so the 3D view shows it.
    if pick.is_on() {
        view::show_rough(ctx);
    }
    push_panel(&ui);
    steps::push_steps(&ui);
}

/// The crystal axis along the face normal `normal` (a click on the rough), with `second` kept.
pub(super) fn apply_face(
    ctx: &Ctx,
    normal: [f64; 3],
    second: Option<f64>,
    message: (&str, i32),
) -> bool {
    let Some(orientation) = align_to_face(normal, second) else {
        return false;
    };
    apply_orientation(
        ctx,
        Some(orientation),
        Some((message.0.to_string(), message.1)),
    );
    true
}

/// The crystal axis along the line from `from` to `to` (a click on two ends of an edge).
pub(super) fn apply_edge(
    ctx: &Ctx,
    from: [f64; 3],
    to: [f64; 3],
    second: Option<f64>,
    message: (&str, i32),
) -> bool {
    let Some(orientation) = align_to_edge(from, to, second) else {
        return false;
    };
    apply_orientation(
        ctx,
        Some(orientation),
        Some((message.0.to_string(), message.1)),
    );
    true
}

/// Fit to Crystal Length: the axis along the rough's longest direction.
fn fit_length(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    if ui.global::<RoughPlanModel>().get_running() || !settle::settle_or_say(ctx) {
        return;
    }
    let (model, second): (RoughModel, Option<f64>) = with_state(|state| {
        (
            state.history.model.clone(),
            state
                .history
                .model
                .orientation
                .and_then(|orientation| orientation.second_turn_deg),
        )
    });
    if let Some(fit) = fit_to_crystal_length_of(&model, second) {
        apply_orientation(
            ctx,
            Some(fit.orientation),
            Some(fit_note(fit.confidence, fit.elongation)),
        );
    } else {
        with_state(|state| {
            state.axis.note = Some((
                "The rough has no length direction to fit. Model the rough first.".to_string(),
                3,
            ));
        });
        push_panel(&ui);
        steps::push_steps(&ui);
    }
}

/// The selected result or design row changed: the stone rows and the design rule editor follow.
pub(super) fn selection_changed(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    push_rows(ctx, &ui);
}
