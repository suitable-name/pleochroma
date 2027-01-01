//! The Saved Plans tab of the browser's Rough Planner: the list from the browser's
//! `rough_plans` store, opening a plan with its staleness check, renaming and deleting.
//! Exporting a `.psrd` download and importing a `.psrd` file are in [`transfer`]. A card's
//! action names its plan by number, and the list is changed in place, so what is open on a
//! card stays with its plan.
//!
//! The format, the staleness logic and the texts are the shared ones:
//! `pleochroma_cut_core::rough_plan::saved` and
//! `pleochroma_editor::rough_planner::saved_texts`. The browser stores the `.psrd` text
//! unchanged, so files saved on the desktop open here and browser files open there; a rough
//! color section is not shown, stays in the stored text and goes into a new save of the
//! opened rough.
//!
//! Opening follows the desktop window: ask before replacing results that were not saved,
//! check the plan's designs against the browser library (`BrowserLibraryView`; the plan keeps
//! its own design ids, resolved only where the library is asked), install the rough, settings
//! and material as one undo step, show the layouts with their staleness chips and the banner,
//! and raise [`ROUGH_SAVED_PLAN_OPENED`]. `Re-Plan` in the banner runs the Plan button's own
//! run with the current model and settings.

use super::{
    results::{self, ShownPlan},
    run,
    settle::settle_or_say,
    snapshot::Intent,
    with_state,
};
use crate::{
    AppWindow, PlannerUi, RoughPlanModel, SavedRoughPlanRow,
    app::{
        Ctx,
        push::{MessageKind, show_message},
        stamp::random_id_bytes,
    },
    editor::guide::raise,
    library,
    platform::wall_seconds,
    storage::{
        library as store, local,
        rough_plans::{self, RenameEnd},
    },
};
use pleochroma_cut_core::rough_plan::{
    PlanSettings,
    saved::{
        convert::CandidateSource,
        dto::SavedDesignDto,
        format::{CarriedSections, LoadedPlan, parse_and_validate_plan},
        naming::{clean_plan_name, format_unix_date},
        staleness::{Staleness, resolve_designs},
    },
};
use pleochroma_editor::{
    guide::viewing_events::ROUGH_SAVED_PLAN_OPENED,
    rough_planner::saved_texts::{
        PLAN_RUNNING_MESSAGE, banner_text, gravity_note, recorded_designs,
    },
};
use pleochroma_web_core::{
    library_record::{LibraryEntry, PlannerMeasureRecord, StoreError, measure_is_current},
    planner_library::BrowserLibraryView,
};
use pleochroma_ui_kit::rows::{kept_id, sync_rows};
use slint::ComponentHandle;
use std::collections::BTreeSet;

mod remeasure;
mod transfer;

/// Shown when an open or import finds no plan under its number.
const PLAN_GONE_MESSAGE: &str = "That saved plan is no longer there.";
/// Shown when the planner changed between confirming an open and the plan arriving.
const PLANNER_CHANGED_MESSAGE: &str =
    "The planner changed while the saved plan was loading. Open it again.";
/// Shown when a rename leaves no name for the plan.
const EMPTY_NAME_MESSAGE: &str = "A saved plan needs a name.";

/// The saved plan the shown layouts came from, while its banner is up.
pub(super) struct LoadedPlanRef {
    /// The plan's number in the browser's store.
    pub(super) id: u32,
    /// The plan's name in the store.
    pub(super) name: String,
    /// When the plan was saved, Unix seconds.
    pub(super) created_at: i64,
    /// The library the plan's design ids came from, as its file states: a re-save keeps it.
    pub(super) library_id: Option<u32>,
}

/// Registers the Saved Plans callbacks on the planner model. Called from `planner::wire`.
pub(super) fn wire(ui: &AppWindow, ctx: &Ctx) {
    let model = ui.global::<RoughPlanModel>();
    let c = ctx.clone();
    model.on_open_saved(move |id| open_saved(&c, id));
    let c = ctx.clone();
    model.on_rename_saved(move |id, name| rename_saved(&c, id, name.as_str()));
    let c = ctx.clone();
    model.on_delete_saved(move |id| {
        if let Some(id) = plan_id(id) {
            delete_now(&c, id);
        }
    });
    let c = ctx.clone();
    model.on_export_saved(move |id| transfer::export_saved(&c, id));
    let c = ctx.clone();
    model.on_import_saved(move || transfer::import_saved(&c));
    let c = ctx.clone();
    model.on_show_saved_plans(move || refresh_list(&c));
    let c = ctx.clone();
    model.on_replan_loaded(move || run::plan(&c));
}

/// The plan number of a Slint `int`, `None` for a negative number.
fn plan_id(id: i32) -> Option<u32> {
    u32::try_from(id).ok()
}

/// Shows `message` as the planner's error line.
fn show_error(ui: &AppWindow, message: &str) {
    ui.global::<RoughPlanModel>().set_error_text(message.into());
}

/// Reloads the Saved Plans list from the browser's store: each plan's date is its creation
/// day and its summary comes from the plan's head. An error, and the number of stored plans
/// that cannot be read, show on the error line.
pub(super) fn refresh_list(ctx: &Ctx) {
    let seq = with_state(|state| {
        state.list_seq = state.list_seq.wrapping_add(1);
        state.list_seq
    });
    let c = ctx.clone();
    rough_plans::list_plans(move |result| {
        let Some(ui) = c.ui.upgrade() else {
            return;
        };
        if with_state(|state| state.list_seq != seq) {
            return;
        }
        match result {
            Ok(list) => {
                let unreadable = list.unreadable;
                let rows: Vec<SavedRoughPlanRow> = list
                    .rows
                    .into_iter()
                    .filter_map(|row| {
                        Some(SavedRoughPlanRow {
                            id: i32::try_from(row.id).ok()?,
                            name: row.name.into(),
                            summary: row.summary.into(),
                            date: format_unix_date(wall_seconds(row.created_at)).into(),
                        })
                    })
                    .collect();
                show_list(&ui, rows);
                if let Some(sentence) = unreadable_sentence(unreadable) {
                    show_error(&ui, &sentence);
                }
            }
            Err(error) => show_error(&ui, &error.user_text()),
        }
    });
}

/// What the error line says of `count` stored plans that cannot be read; `None` for none.
fn unreadable_sentence(count: usize) -> Option<String> {
    match count {
        0 => None,
        1 => Some("1 saved plan cannot be read. It is kept as it is.".to_string()),
        count => Some(format!(
            "{count} saved plans cannot be read. They are kept as they are."
        )),
    }
}

/// Brings the cards on screen to `rows`, keeping those of the plans that stay, and closes what
/// is open for a plan that is gone.
fn show_list(ui: &AppWindow, rows: Vec<SavedRoughPlanRow>) {
    let model = ui.global::<RoughPlanModel>();
    sync_rows(
        &model.get_saved_plans(),
        rows,
        |row| row.id,
        |list| model.set_saved_plans(list),
    );
    let plans = model.get_saved_plans();
    let view = ui.global::<PlannerUi>();
    view.set_menu_id(kept_id(view.get_menu_id(), &plans, |row| row.id));
    view.set_rename_id(kept_id(view.get_rename_id(), &plans, |row| row.id));
    view.set_delete_id(kept_id(view.get_delete_id(), &plans, |row| row.id));
}

/// Whether a plan runs right now: opening, importing and deleting wait for it.
fn running() -> bool {
    with_state(|state| state.run.is_running())
}

/// The title key the staleness check matches titles under: outer spaces and ASCII case
/// ignored.
fn title_key(title: &str) -> String {
    title.trim().to_ascii_lowercase()
}

/// The identity of this browser's library, which its saved plans record: a random number
/// made once and kept beside the library, whose entry ids are never given out twice. `None`
/// when the browser keeps nothing, and the entries' stamp stands in.
pub(super) fn library_identity() -> Option<u32> {
    const KEY: &str = "pleochroma.planner.library_id";
    if let Some(id) = local::get(KEY).and_then(|text| text.parse().ok()) {
        return Some(id);
    }
    let [a, b, c, d, ..] = random_id_bytes();
    let id = u32::from_le_bytes([a, b, c, d]);
    local::set(KEY, &id.to_string()).then_some(id)
}

/// The design ids whose cached measurements the staleness check of `designs` needs: the
/// browser entries that carry one of the plan's numbers or one of its titles.
fn wanted_design_ids(entries: &[LibraryEntry], designs: &[SavedDesignDto]) -> Vec<String> {
    let ids: BTreeSet<i64> = designs.iter().map(|design| design.entry_id).collect();
    let titles: BTreeSet<String> = designs
        .iter()
        .map(|design| title_key(&design.title))
        .collect();
    let mut wanted: Vec<String> = entries
        .iter()
        .filter(|entry| {
            ids.contains(&entry.item.id) || titles.contains(&title_key(&entry.item.title))
        })
        .map(|entry| entry.design_id.clone())
        .collect();
    wanted.sort();
    wanted.dedup();
    wanted
}

/// `RoughPlanModel.open_saved`: opens plan `id`, after asking whether to replace results
/// that were not saved. Refuses while a plan runs.
pub(super) fn open_saved(ctx: &Ctx, id: i32) {
    let Some(id) = plan_id(id) else {
        return;
    };
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    if running() || ui.global::<RoughPlanModel>().get_running() {
        show_error(&ui, PLAN_RUNNING_MESSAGE);
        return;
    }
    if !settle_or_say(ctx) {
        return;
    }
    run::guard_unsaved_results(ctx, move |ctx| {
        if let Some(ui) = ctx.ui.upgrade() {
            start_open(ctx, id, Intent::capture(&ui));
        }
    });
}

/// Starts opening plan `id` as `approved` (the planner when its replacement was confirmed):
/// bumps the open sequence (an older open's answer is dropped) and reads the stored `.psrd`
/// text.
fn start_open(ctx: &Ctx, id: u32, approved: Intent) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    if running() || ui.global::<RoughPlanModel>().get_running() {
        show_error(&ui, PLAN_RUNNING_MESSAGE);
        return;
    }
    let seq = with_state(|state| {
        state.open_seq = state.open_seq.wrapping_add(1);
        state.open_seq
    });
    ui.global::<RoughPlanModel>().set_error_text("".into());
    let c = ctx.clone();
    rough_plans::get_plan(id, move |result| {
        let Some(ui) = c.ui.upgrade() else {
            return;
        };
        if with_state(|state| state.open_seq != seq) {
            return;
        }
        match result {
            Ok(Some(text)) => begin_open(&c, id, seq, approved, &text),
            Ok(None) => {
                show_error(&ui, PLAN_GONE_MESSAGE);
                refresh_list(&c);
            }
            Err(error) => show_error(&ui, &error.user_text()),
        }
    });
}

/// Parses and validates the stored text of plan `id`, then reads the library entries and
/// their cached measurements that its staleness check needs.
fn begin_open(ctx: &Ctx, id: u32, seq: u64, approved: Intent, text: &str) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let plan = match parse_and_validate_plan(text) {
        Ok(plan) => plan,
        Err(error) => {
            show_error(&ui, &format!("The saved plan cannot be opened: {error}"));
            return;
        }
    };
    let c = ctx.clone();
    library::ensure_loaded(ctx, move || {
        if with_state(|state| state.open_seq != seq) {
            return;
        }
        let (entries, _records) = library::listing();
        let wanted = wanted_design_ids(&entries, &plan.designs);
        let c = c.clone();
        store::load_planner_measures(wanted, move |result| match result {
            Ok(measures) => {
                remeasure::then_finish_open(&c, (id, seq), approved, plan, entries, measures);
            }
            Err(error) => finish_open(&c, (id, seq), &approved, plan, &entries, Err(error)),
        });
    });
}

/// The measurements answer of an open: checks the plan's designs against the browser library
/// and applies the plan when the open is still the current one and the planner is still the
/// one its replacement was `approved` for. `(id, seq)` is the plan and the number of its open.
fn finish_open(
    ctx: &Ctx,
    (id, seq): (u32, u64),
    approved: &Intent,
    plan: LoadedPlan,
    entries: &[LibraryEntry],
    measures: Result<Vec<(String, PlannerMeasureRecord)>, StoreError>,
) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    if with_state(|state| state.open_seq != seq) {
        return;
    }
    if running() || ui.global::<RoughPlanModel>().get_running() {
        show_error(&ui, PLAN_RUNNING_MESSAGE);
        return;
    }
    if Intent::capture(&ui) != *approved {
        show_error(&ui, PLANNER_CHANGED_MESSAGE);
        return;
    }
    let measures = match measures {
        Ok(measures) => measures,
        Err(error) => {
            show_error(&ui, &error.user_text());
            return;
        }
    };
    // A plan that records another number, the entries' stamp among them, is checked by stamp.
    let identity = library_identity().filter(|id| plan.library_id == Some(*id));
    let view = BrowserLibraryView::new(entries, &measures).with_library_id(identity);
    let staleness = match resolve_designs(&view, &plan.designs, plan.library_id) {
        Ok(staleness) => staleness,
        Err(error) => {
            show_error(&ui, &error);
            return;
        }
    };
    remember_measures(entries, &measures);
    apply_opened(ctx, &ui, id, plan, &staleness, entries);
}

/// Keeps the current cached measurements of the entries the open read, so the result rows'
/// metric lists have the designs' extents.
fn remember_measures(entries: &[LibraryEntry], measures: &[(String, PlannerMeasureRecord)]) {
    with_state(|state| {
        for entry in entries {
            let found = measures
                .iter()
                .rev()
                .find(|(design_id, _)| design_id == &entry.design_id)
                .map(|(_, record)| record);
            if let Some(record) = found
                && measure_is_current(record, entry)
            {
                state.measures.insert(
                    entry.item.id,
                    &entry.design_id,
                    entry.updated_ms,
                    record.measure.clone(),
                );
            }
        }
    });
}

/// The exact text of `value` that reads back as the same number ("0.3", "12"), so that
/// planning again from the form reproduces the plan's numbers.
fn fmt_exact(value: f64) -> String {
    if value == 0.0 {
        "0".to_string()
    } else {
        format!("{value}")
    }
}

/// Writes the plan's settings and weighed carat into the form and picks its material.
/// Returns the notes: the material is not in the list, or its specific gravity is not the
/// plan's.
fn push_settings(
    ui: &AppWindow,
    material_name: &str,
    settings: &PlanSettings,
    weighed_ct: Option<f64>,
    candidate_source: CandidateSource,
) -> Vec<String> {
    let model = ui.global::<RoughPlanModel>();
    model.set_max_designs(i32::from(settings.max_designs));
    model.set_max_stones(i32::from(settings.max_stones));
    model.set_kerf_mm(fmt_exact(settings.kerf_mm).into());
    model.set_allowance_mm(fmt_exact(settings.allowance_mm).into());
    model.set_skin_mm(fmt_exact(settings.skin_mm).into());
    model.set_min_width_mm(fmt_exact(settings.min_width_mm).into());
    // The previous model's display mark is dropped with the open: a saved weighing stays a
    // weighing even when it reads like the carat the form showed.
    with_state(|state| state.shown_carat = None);
    model.set_weighed_ct(weighed_ct.map_or_else(String::new, fmt_exact).into());
    model.set_use_filter(candidate_source.uses_filter());
    let current = usize::try_from(model.get_material_index()).unwrap_or(0);
    let found = with_state(|state| {
        let listed = state
            .choices
            .iter()
            .position(|choice| choice.name.eq_ignore_ascii_case(material_name))
            .map(|index| (index, state.choices[index].specific_gravity));
        let current_gravity = state
            .choices
            .get(current)
            .map(|choice| choice.specific_gravity);
        (listed, current_gravity)
    });
    match found {
        (Some((index, listed)), _) => {
            model.set_material_index(i32::try_from(index).unwrap_or(0));
            gravity_note(material_name, settings.specific_gravity, listed)
                .into_iter()
                .collect()
        }
        (None, current_gravity) => {
            let listed = current_gravity.unwrap_or(settings.specific_gravity);
            let mut notes = vec![format!(
                "The material \"{material_name}\" is not in the material list; the form keeps the current material."
            )];
            notes.extend(gravity_note(
                material_name,
                settings.specific_gravity,
                listed,
            ));
            notes
        }
    }
}

/// Applies the opened plan: installs its rough, settings and material as one undo step, shows
/// its layouts with the staleness chips and the banner, writes the notes and raises
/// [`ROUGH_SAVED_PLAN_OPENED`]. The rules the layouts were planned with stay on the shown plan
/// separately (`[axis.planned]` when the file records them, else its `[axis]`) for the rule
/// warning, the stone rows and the `[axis.planned]` of a re-save.
fn apply_opened(
    ctx: &Ctx,
    ui: &AppWindow,
    id: u32,
    plan: LoadedPlan,
    staleness: &Staleness,
    entries: &[LibraryEntry],
) {
    // The rules the layouts were planned with; the stone choices come from `overrides`.
    let planned_rules = plan.planned_overrides();
    let LoadedPlan {
        name,
        created_at,
        model: rough_model,
        source_frame,
        material_name,
        weighed_ct,
        settings,
        candidate_source,
        designs,
        layouts,
        overrides,
        colour,
        wizard_pose_choices,
        wizard_best_color,
        library_id,
        ..
    } = plan;
    let mut notes = staleness.warnings.clone();
    notes.extend(push_settings(
        ui,
        &material_name,
        &settings,
        weighed_ct,
        candidate_source,
    ));
    // Layouts, records and rules stay under the plan's own design ids; `statuses` says which
    // library entry each one is, and only a library access resolves it.
    let (titles, shapes) = recorded_designs(&designs);
    let statuses = staleness.statuses.clone();
    let count = layouts.len();
    let revisions = entries
        .iter()
        .map(|entry| (entry.item.id, (entry.design_id.clone(), entry.updated_ms)))
        .collect();
    let rough_colour = colour.clone().map(|colour| (rough_model.base, colour));
    let summary = format!("{count} saved layout{}", if count == 1 { "" } else { "s" });
    let shown = ShownPlan {
        labels: Vec::new(),
        extents_mm: rough_model.base.bounding_box_extents(),
        specific_gravity: settings.specific_gravity,
        kerf_mm: settings.kerf_mm,
        weighed_ct,
        titles,
        shapes,
        statuses,
        stopped_at_limit: None,
        summary,
        skipped: 0,
        keep: vec![false; count],
        layouts,
        model: rough_model.clone(),
        settings,
        material_name,
        candidate_source,
        overrides: planned_rules,
        source_frame,
        carried: CarriedSections {
            colour,
            wizard_pose_choices,
            wizard_best_color,
        },
        revisions,
        geometry: None,
    };
    with_state(|state| {
        state
            .history
            .replace_model_with(rough_model, overrides.clone(), source_frame);
        state.history.reset_stone_choices(&overrides.stones);
        state.history.adopt_local_design_rules(&overrides);
        state.shown_carat = None;
        state.rough_colour = rough_colour;
        state.loaded = Some(LoadedPlanRef {
            id,
            name: name.clone(),
            created_at,
            library_id,
        });
    });
    super::rough::prepare_for_open(ui);
    super::rough::resync(ctx, ui, true);
    results::install_opened_plan(ctx, ui, shown);
    super::axis::sync(ctx, ui);
    let model = ui.global::<RoughPlanModel>();
    model.set_results_tab(0);
    model.set_loaded_banner(banner_text(&name, wall_seconds(created_at)).into());
    model.set_error_text("".into());
    if notes.is_empty() {
        model.set_status_text("".into());
        model.set_status_level(0);
    } else {
        model.set_status_text(notes.join(" ").into());
        model.set_status_level(1);
    }
    raise(ctx, ROUGH_SAVED_PLAN_OPENED);
}

/// `RoughPlanModel.rename_saved`: gives plan `id` the name `new_name`. An empty name and a
/// name another plan has are refused at the open name field; the field closes and the list
/// refreshes when the store accepted the name.
fn rename_saved(ctx: &Ctx, id: i32, new_name: &str) {
    let (Some(number), Some(ui)) = (plan_id(id), ctx.ui.upgrade()) else {
        return;
    };
    ui.global::<PlannerUi>().set_rename_problem("".into());
    let name = clean_plan_name(new_name);
    if name.is_empty() {
        refuse_name(ctx, number, EMPTY_NAME_MESSAGE);
        return;
    }
    let c = ctx.clone();
    let stored = name.clone();
    rough_plans::rename_plan(number, name, move |result| {
        let Some(ui) = c.ui.upgrade() else {
            return;
        };
        match result {
            Ok(RenameEnd::Renamed) => {
                follow_rename(&ui, number, &stored);
                let view = ui.global::<PlannerUi>();
                if view.get_rename_id() == id {
                    view.set_rename_id(-1);
                }
                refresh_list(&c);
            }
            Ok(RenameEnd::Gone) => {
                show_error(&ui, PLAN_GONE_MESSAGE);
                refresh_list(&c);
            }
            Ok(RenameEnd::Taken(sentence)) => refuse_name(&c, number, &sentence),
            Err(error) => refuse_name(&c, number, &error.user_text()),
        }
    });
}

/// Says why plan `id` did not get its new name: at its name field, which takes the keyboard
/// again, and as a message while the Saved Plans tab is not shown. Without the field the
/// sentence goes to the error line.
fn refuse_name(ctx: &Ctx, id: u32, sentence: &str) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let view = ui.global::<PlannerUi>();
    if plan_id(view.get_rename_id()) != Some(id) {
        show_error(&ui, sentence);
        return;
    }
    view.set_rename_problem(sentence.into());
    view.set_rename_refusals(view.get_rename_refusals().wrapping_add(1));
    if ui.global::<RoughPlanModel>().get_results_tab() != 1 {
        show_message(ctx, MessageKind::Error, sentence);
    }
}

/// A plan on screen keeps its name in the banner above the results: a rename of the loaded
/// plan rewrites the banner.
fn follow_rename(ui: &AppWindow, id: u32, name: &str) {
    let model = ui.global::<RoughPlanModel>();
    let banner = with_state(|state| {
        let loaded = state.loaded.as_mut().filter(|loaded| loaded.id == id)?;
        loaded.name = name.to_string();
        Some(banner_text(&loaded.name, wall_seconds(loaded.created_at)))
    });
    if let Some(text) = banner
        && !model.get_loaded_banner().is_empty()
    {
        model.set_loaded_banner(text.into());
    }
}

/// `RoughPlanModel.delete_saved`: deletes plan `id` from the store and refreshes the list.
/// The card has asked already.
fn delete_now(ctx: &Ctx, id: u32) {
    let c = ctx.clone();
    rough_plans::delete_plan(id, move |result| match result {
        Ok(_) => refresh_list(&c),
        Err(error) => {
            if let Some(ui) = c.ui.upgrade() {
                show_error(&ui, &error.user_text());
            }
        }
    });
}
