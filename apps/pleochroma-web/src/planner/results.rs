//! The result rows of the browser's Rough Planner and the results the screen shows: the last
//! shown plan, the rows of a plan's layouts, their thumbnails, stars, the library links and the
//! save controls.
//!
//! - [`ShownPlan`]: a finished plan as the screen shows it, with the rough, settings, material
//!   and recorded design shapes and staleness it was planned from so it can be saved and drawn.
//! - [`push_results`]: brings `RoughPlanModel.results` to the shown plan. A push changes the
//!   cards on screen in place; only another list of layouts builds them anew.
//! - [`rows`]: the rows themselves, with the shared `pleochroma_editor::rough_planner` result
//!   texts, per-design metric list, palette and legend names.
//! - [`install_plan`] / [`install_opened_plan`] / [`restore_previous`]: show a new plan, a
//!   saved plan opened from the Saved Plans list, and bring the last one back after a
//!   cancelled or failed rerun.
//! - [`meshes`]: the `RoughJob::DesignMeshes` job for the shown layouts' designs.
//! - [`save`]: the star toggles and the Save name row, with the plan payload of
//!   `pleochroma_cut_core::rough_plan::saved` and the browser's `rough_plans` store.
//! - [`links`]: Show in Library, the design links and Exclude from Planner.

mod links;
mod meshes;
mod rows;
mod save;

pub(super) use meshes::request_design_meshes;
pub(super) use save::{PendingSave, drop_pending};
use rows::{refresh_rows, rows_of};

use super::{count_i32, run::MAX_LIMIT_SECS, with_state};
use crate::{
    AppWindow, RoughPlanModel, RoughPlanResult,
    app::{
        Ctx,
        push::{MessageKind, show_message},
    },
    library,
    planner::mailbox,
    platform::wall_seconds,
    storage::library as store,
};
use pleochroma_cut_core::rough_plan::{
    PlanSettings, RoughLayout, RoughModel,
    orientation::PlanSettingsOverrides,
    saved::{
        convert::CandidateSource, dto::DesignShape, format::CarriedSections,
        staleness::DesignStatus,
    },
    shape::hull::SourceFrame,
};
use pleochroma_editor::rough_planner::{
    inputs::more_time,
    metrics::{ModelGeometry, piece_boxes},
    results::{decode_preview_pixels, effective_id},
    saved_texts::banner_text,
};
use pleochroma_web_core::{
    planner_place::ListPlace,
    solve::rough::{RoughAnswer, RoughJob},
};
use slint::{ComponentHandle, Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel};
use std::collections::{BTreeMap, BTreeSet};

/// The stage line of a new run before the Worker reports.
pub(super) const PREPARING_STAGE: &str = "Preparing...";

/// A finished plan as the screen shows it: what a cancelled or failed rerun brings back.
#[derive(Clone)]
pub(super) struct ShownPlan {
    /// The ranked layouts, as the planner made them.
    pub(super) layouts: Vec<RoughLayout>,
    /// The label of each layout ("" for the plan's own).
    pub(super) labels: Vec<String>,
    /// The rough's bounding box, for the saw-work line.
    pub(super) extents_mm: [f64; 3],
    /// The picked material's specific gravity, for the saw-work line.
    pub(super) specific_gravity: f64,
    /// The saw kerf, for the saw-work line.
    pub(super) kerf_mm: f64,
    /// The form's weighed carat, for the yield line.
    pub(super) weighed_ct: Option<f64>,
    /// Design titles, by entry id.
    pub(super) titles: BTreeMap<i64, String>,
    /// The shape each design had when the layouts were planned, by entry id: measured for a
    /// fresh plan, and the recorded shapes of a saved plan opened later.
    pub(super) shapes: BTreeMap<i64, DesignShape>,
    /// The state of an opened plan's designs in the library, by the entry id the layouts
    /// use: empty for a fresh plan. Drives the staleness chips of the design rows.
    pub(super) statuses: BTreeMap<i64, DesignStatus>,
    /// The limit in seconds that ended the plan early, so the screen offers Plan Again with
    /// More Time; `None` for a complete plan and for a saved one.
    pub(super) stopped_at_limit: Option<u32>,
    /// The summary line the plan was shown with.
    pub(super) summary: String,
    /// Designs that were measured but cannot be planned with.
    pub(super) skipped: usize,
    /// The rough the layouts were planned for: the result scene draws it and a save stores it.
    pub(super) model: RoughModel,
    /// The settings the layouts were planned with.
    pub(super) settings: PlanSettings,
    /// The plan's material name.
    pub(super) material_name: String,
    /// Where the candidate designs came from.
    pub(super) candidate_source: CandidateSource,
    /// The Crystal Axis rules the layouts were planned with: the rules the plan ran with for
    /// a fresh plan, and the opened file's `[axis.planned]` (else its `[axis]`) for a saved
    /// plan, never its stone choices. Drives the rule warning, the stone rows and the
    /// `[axis.planned]` of a re-save.
    pub(super) overrides: PlanSettingsOverrides,
    /// The file-to-rough transform of an imported scan or mesh, for a save.
    pub(super) source_frame: Option<SourceFrame>,
    /// The save ticks (stars) of the result rows, one per layout.
    pub(super) keep: Vec<bool>,
    /// The rough color of this rough and, for an opened plan, the color wizard's choices:
    /// a save carries them.
    pub(super) carried: CarriedSections,
    /// The design id and `updated_ms` of each design as the layouts were planned or opened
    /// with it, by entry id: a design that moved on is not drawn.
    pub(super) revisions: BTreeMap<i64, (String, f64)>,
    /// The measured rough for the fill figures, once the Worker answered.
    pub(super) geometry: Option<ModelGeometry>,
}

/// Shows whether the time limit `stopped_at` ended the results on screen, and the limit Plan
/// Again with More Time would use.
pub(super) fn push_limit_mark(model: &RoughPlanModel<'_>, stopped_at: Option<u32>) {
    model.set_stopped_at_limit(stopped_at.is_some());
    let more = stopped_at.and_then(|secs| more_time(secs, MAX_LIMIT_SECS));
    model.set_more_time_secs(more.map_or(0, |secs| i32::try_from(secs).unwrap_or(i32::MAX)));
}

/// Notes where the cutter is in the list, before a new run empties it.
pub(super) fn set_place_aside(model: &RoughPlanModel<'_>) {
    let place = ListPlace {
        result: model.get_selected_result(),
        group: model.get_selected_group(),
        expanded: model.get_expanded_index(),
    };
    with_state(|state| state.set_aside = place);
}

/// Empties the result outputs for a new run and marks the screen running. The results that
/// were on screen stay as the shown plan so a cancel or a failure brings them back.
pub(super) fn clear_outputs(model: &RoughPlanModel<'_>) {
    with_state(|state| state.rows_epoch = None);
    model.set_results(ModelRc::new(VecModel::from(Vec::<RoughPlanResult>::new())));
    model.set_keep_count(0);
    model.set_summary("".into());
    model.set_status_text("".into());
    model.set_status_level(0);
    model.set_skipped_count(0);
    model.set_expanded_index(-1);
    model.set_selected_result(-1);
    model.set_selected_group(-1);
    model.set_loaded_banner("".into());
    model.set_save_name_open(false);
    model.set_confirm_replace_open(false);
    model.set_confirm_overwrite_open(false);
    model.set_results_unsaved(false);
    model.set_face_from_view_armed(false);
    push_limit_mark(model, None);
    model.set_best_so_far_text("".into());
    model.set_progress_fraction(0.0);
    model.set_stage(PREPARING_STAGE.into());
    model.set_running(true);
}

/// The footer Save button's text: "Save 2 Starred..." while layouts are starred, else
/// "Save All...". Rust draws it because the button's accessible name counts the stars too.
fn save_label(keep_count: usize) -> String {
    if keep_count > 0 {
        format!("Save {keep_count} Starred...")
    } else {
        "Save All...".to_string()
    }
}

/// Registers the results column's callbacks on the planner model: the stars, the save name
/// row, Exclude from Planner and the library links. Called from `planner::wire`.
pub(super) fn wire(ui: &AppWindow, ctx: &Ctx) {
    let model = ui.global::<RoughPlanModel>();
    let c = ctx.clone();
    model.on_toggle_keep(move |index| toggle_keep(&c, index));
    let c = ctx.clone();
    model.on_begin_save(move |selected_only| save::begin_save(&c, selected_only));
    let c = ctx.clone();
    model.on_confirm_save(move || save::confirm_save(&c));
    let c = ctx.clone();
    model.on_confirm_overwrite(move |replace| save::confirm_overwrite(&c, replace));
    let c = ctx.clone();
    model.on_toggle_exclude(move |entry_id| links::toggle_exclude(&c, entry_id));
    let c = ctx.clone();
    model.on_select_design(move |entry_id| links::select_design(&c, entry_id));
    let c = ctx.clone();
    model.on_show_result_in_library(move |index| links::show_result_in_library(&c, index));
    let c = ctx.clone();
    model.on_show_all_in_library(move || links::show_all_in_library(&c));
}

/// Flips the save tick (star) of result row `index` and pushes the rows again with the new
/// star count and Save button label.
fn toggle_keep(ctx: &Ctx, index: i32) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let changed = with_state(|state| {
        let Some(plan) = state.shown.as_mut() else {
            return false;
        };
        let Ok(row) = usize::try_from(index) else {
            return false;
        };
        let Some(keep) = plan.keep.get_mut(row) else {
            return false;
        };
        *keep = !*keep;
        true
    });
    if changed {
        push_results(ctx, &ui);
    }
}

/// Shows `message` in the status line under the tabs and as a success toast.
pub(super) fn announce(ctx: &Ctx, message: &str) {
    if let Some(ui) = ctx.ui.upgrade() {
        let model = ui.global::<RoughPlanModel>();
        model.set_status_text(message.into());
        model.set_status_level(0);
    }
    show_message(ctx, MessageKind::Success, message);
}

/// Shows a freshly finished plan as the results on screen: stores it, pushes the summary and
/// the rows, reads the design thumbnails and asks the view for the result's design meshes.
pub(super) fn install_plan(ctx: &Ctx, ui: &AppWindow, plan: ShownPlan) {
    with_state(|state| state.loaded = None);
    show_plan(ctx, ui, plan, true);
}

/// Shows a saved plan opened from the Saved Plans list: its layouts are not a fresh plan, so
/// the Unsaved mark stays off; the caller sets the banner and switches to the Layouts tab.
pub(super) fn install_opened_plan(ctx: &Ctx, ui: &AppWindow, plan: ShownPlan) {
    show_plan(ctx, ui, plan, false);
}

/// Stores `plan` as the shown plan and pushes its rows; `unsaved` marks a fresh plan that no
/// save has covered yet.
///
/// The new results take over the stone choices and the changed layouts: a fresh plan carries
/// only the locked tail stones the run kept, with the Reasons kept at the run's start, while an
/// opened saved plan keeps the choices its file brought; neither keeps a layout changed by
/// hand or a choice for results that are gone.
fn show_plan(ctx: &Ctx, ui: &AppWindow, plan: ShownPlan, unsaved: bool) {
    let count = plan.layouts.len();
    let selected = if count == 0 { -1 } else { 0 };
    let (summary, skipped, stopped) = (plan.summary.clone(), plan.skipped, plan.stopped_at_limit);
    with_state(|state| {
        let reasons = std::mem::take(&mut state.kept_reasons);
        state.reasons.clear();
        state.axis.stone_notes.clear_all();
        state.axis.design_rule_error = None;
        state
            .history
            .reset_for_shown(unsaved, &plan.layouts, &reasons);
        state.shown = Some(plan);
        state.plan_epoch = state.plan_epoch.wrapping_add(1);
        state.mark_shown(unsaved);
        drop_pending(ui, state);
    });
    let model = ui.global::<RoughPlanModel>();
    model.set_summary(summary.into());
    model.set_skipped_count(count_i32(skipped));
    push_limit_mark(&model, stopped);
    model.set_expanded_index(-1);
    model.set_selected_result(selected);
    model.set_selected_group(-1);
    model.set_results_unsaved(unsaved);
    model.set_save_name_open(false);
    model.set_confirm_replace_open(false);
    push_results(ctx, ui);
    super::axis::push_panel(ui);
    request_thumbnails(ctx);
    request_fill(ctx);
    super::view::results_changed(ctx);
}

/// Asks the planner Worker for the volumes of the shown plan's rough and pieces. The answer
/// counts while that list is still the shown one; without it the Fill line stays out.
fn request_fill(ctx: &Ctx) {
    let wanted = with_state(|state| {
        let plan = state.shown.as_ref()?;
        Some((
            state.plan_epoch,
            plan.model.clone(),
            piece_boxes(&plan.layouts),
        ))
    });
    let Some((epoch, model, pieces)) = wanted else {
        return;
    };
    mailbox::send(
        ctx,
        RoughJob::MeasureRough { model, pieces },
        None,
        move |ctx, answer| {
            let Ok(RoughAnswer::RoughMeasured(Some(measured))) = answer else {
                return;
            };
            let current = with_state(|state| {
                if state.plan_epoch != epoch {
                    return false;
                }
                let Some(plan) = state.shown.as_mut() else {
                    return false;
                };
                plan.geometry = Some(ModelGeometry::from_measured(&measured));
                true
            });
            if current && let Some(ui) = ctx.ui.upgrade() {
                push_results(ctx, &ui);
            }
        },
    );
}

/// Builds the result rows of the shown plan into the model, with the stars, the shared
/// palette, the per-design metric lists and the legend names, and mirrors the selected result's
/// stone rows and cut plan lines.
///
/// While a plan runs the list belongs to the run; `restore_previous` or `install_plan` shows
/// it again at the end.
pub(super) fn push_results(ctx: &Ctx, ui: &AppWindow) {
    if with_state(|state| state.run.is_running()) {
        return;
    }
    let (rows, keep_count, another_list) = with_state(|state| {
        let epoch = state.shown.is_some().then_some(state.plan_epoch);
        let another_list = epoch.is_none() || state.rows_epoch != epoch;
        state.rows_epoch = epoch;
        let Some(plan) = state.shown.as_ref() else {
            return (Vec::new(), 0, another_list);
        };
        let layouts = super::axis::layouts_with_edits(state);
        let entries = entries_by_id();
        let rows = rows_of(
            plan,
            &layouts,
            &state.excluded,
            &state.thumbs,
            &entries,
            state.measures.all(),
        );
        let keep_count = plan.keep.iter().filter(|&&keep| keep).count();
        (rows, keep_count, another_list)
    });
    let model = ui.global::<RoughPlanModel>();
    refresh_rows(&model, rows, another_list);
    model.set_keep_count(count_i32(keep_count));
    model.set_save_label(save_label(keep_count).into());
    super::axis::push_rows(ctx, ui);
}

/// The library entries' design ids by library entry id.
fn entries_by_id() -> BTreeMap<i64, String> {
    library::listing()
        .0
        .into_iter()
        .map(|entry| (entry.item.id, entry.design_id))
        .collect()
}

/// Decodes a stored PNG thumbnail into a Slint image, `None` when it is not a readable PNG.
fn image_of(png: &[u8]) -> Option<Image> {
    let pixels = decode_preview_pixels(png)?;
    let buffer = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
        &pixels.rgba,
        pixels.width,
        pixels.height,
    );
    Some(Image::from_rgba8(buffer))
}

/// Reads the stored library thumbnails of the shown plan's designs (once per design and
/// session), then pushes the rows again. A design without a thumbnail keeps its blank tile.
fn request_thumbnails(ctx: &Ctx) {
    let ids: Vec<String> = with_state(|state| {
        let Some(plan) = state.shown.as_ref() else {
            return Vec::new();
        };
        let entries = entries_by_id();
        let mut wanted: BTreeSet<String> = BTreeSet::new();
        for layout in &plan.layouts {
            for stone in &layout.stones {
                if let Some(design_id) =
                    effective_id(&plan.statuses, stone.entry_id).and_then(|id| entries.get(&id))
                    && !state.thumbs.contains_key(design_id)
                    && !state.thumbs_fetching.contains(design_id)
                {
                    wanted.insert(design_id.clone());
                }
            }
        }
        let ids: Vec<String> = wanted.into_iter().collect();
        for id in &ids {
            state.thumbs_fetching.insert(id.clone());
        }
        ids
    });
    if ids.is_empty() {
        return;
    }
    let ctx = ctx.clone();
    crate::platform::spawn_local(async move {
        let found = store::get_thumbnails(&ids).await.unwrap_or_default();
        let decoded: Vec<(String, Option<Image>)> = found
            .into_iter()
            .map(|(id, thumbnail)| (id, image_of(&thumbnail.png)))
            .collect();
        with_state(|state| {
            for id in &ids {
                state.thumbs_fetching.remove(id);
                state.thumbs.entry(id.clone()).or_insert(None);
            }
            for (id, image) in decoded {
                state.thumbs.insert(id, image);
            }
        });
        if let Some(ui) = ctx.ui.upgrade() {
            push_results(&ctx, &ui);
        }
    });
}

/// Puts the last shown plan back into the model after a cancelled or failed rerun: the rows
/// and the summary return, and so does the place in the list: the selected layout, its design
/// row and the open card, as far as the list still has them.
pub(super) fn restore_previous(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let (shown, unsaved, banner, place) = with_state(|state| {
        let layouts = state.shown.as_ref().map_or(0, |plan| plan.layouts.len());
        (
            state.shown.clone(),
            state.results_unsaved(),
            state
                .loaded
                .as_ref()
                .map(|loaded| banner_text(&loaded.name, wall_seconds(loaded.created_at))),
            state.set_aside.within(layouts),
        )
    });
    let model = ui.global::<RoughPlanModel>();
    model.set_loaded_banner(banner.unwrap_or_default().into());
    if let Some(plan) = shown {
        model.set_summary(plan.summary.into());
        model.set_skipped_count(count_i32(plan.skipped));
        push_limit_mark(&model, plan.stopped_at_limit);
    } else {
        model.set_summary("".into());
        model.set_skipped_count(0);
        push_limit_mark(&model, None);
        with_state(|state| state.rows_epoch = None);
        model.set_results(ModelRc::new(VecModel::from(Vec::<RoughPlanResult>::new())));
    }
    push_results(ctx, &ui);
    model.set_expanded_index(place.expanded);
    // Nothing is selected while the view takes the rows; `show_place` then selects.
    model.set_selected_result(-1);
    model.set_selected_group(-1);
    model.set_results_unsaved(unsaved);
    super::view::results_changed(ctx);
    super::view::show_place(ctx, place);
}
