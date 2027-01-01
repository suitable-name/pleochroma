//! The Plan run of the browser's Rough Planner: validating the inputs and the candidate
//! designs, asking before results that were not saved are replaced, sending the plan to the
//! planner lane ([`super::mailbox`]), showing its progress, and showing or restoring the
//! result rows.
//!
//! The rules and words are the shared ones: `inputs::current_settings`, `check_skin`,
//! `texts::{plan_note, search_summary}`, `results::*` and the core's `plan_limit` wording. A
//! browser tab cannot keep a plan alive across a reload, so the run's state is this module's
//! and the model's, and the measurement cache lives in the library's `IndexedDB` store.

mod outcome;
mod prepare;

use super::{RunState, count_i32, mailbox, results, with_state};
use crate::{AppWindow, RoughPlanModel, app::Ctx, library};
pub(super) use outcome::{cancel, plan_more_time};
use outcome::{fail, finish, progress_hook};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::rough_plan::{
    PlacedStone, PlanSettings, RoughModel,
    job::{PlanJob, obeys_time_limit},
    orientation::PlanSettingsOverrides, saved::convert::CandidateSource, shape::hull::SourceFrame,
};
use pleochroma_editor::rough_planner::{
    inputs::{FormFields, ListedMaterial, check_skin, current_settings, listed_material},
    saved_texts::rules_for_search,
    texts,
};
use pleochroma_web_core::{
    host::SolveProgress,
    library_record::LibraryEntry,
    library_view::LibraryQuery,
    solve::rough::{DesignSource, PlanRequest, RoughJob},
};
use slint::ComponentHandle;
use std::{collections::BTreeMap, rc::Rc};

/// The scan plan time limit a fresh screen starts with, in seconds.
const DEFAULT_TIME_LIMIT_SECS: u32 = 120;
/// The largest scan plan time limit the field takes, in seconds (one day).
pub(super) const MAX_LIMIT_SECS: u32 = 86_400;
/// Shown when the time-limit field does not hold whole seconds.
const BAD_LIMIT_MESSAGE: &str =
    "Scan Plan Time Limit must be a whole number of seconds (0 = no limit).";
/// The stage line while a cancel request is being honoured.
const CANCELLING_STAGE: &str = "Cancelling...";
/// The note under a cancelled plan.
const CANCELLED_NOTE: &str = "Planning cancelled.";
/// Shown when the plan stopped because a planner thread could not start.
const LANE_SPAWN_MESSAGE: &str = "The operating system could not start a planner thread, so the \
                                   plan stopped. Close other programs and plan again.";
/// Shown when Plan is pressed while a mesh is still being read or scaled.
const MESH_BUSY_MESSAGE: &str =
    "The mesh is still being read or scaled. Wait for it to finish first.";
/// The heading of the replace question when one unsaved layout would be lost.
const REPLACE_ONE_HEADING: &str = "Replace 1 Unsaved Layout?";
/// The message of the replace question.
const REPLACE_MESSAGE: &str = "They have not been saved anywhere. Keep them to save them first.";
/// The OK button of the replace question.
const REPLACE_OK: &str = "Replace";

/// The inputs of one plan as they stood when Plan was accepted; the candidate designs are
/// read from the library afterwards ([`prepare`]).
struct Form {
    /// The rough to plan.
    model: RoughModel,
    /// The plan settings.
    settings: PlanSettings,
    /// The plan's material name.
    material_name: String,
    /// The Crystal Axis rules, without the stone choices of the results being replaced.
    overrides: PlanSettingsOverrides,
    /// The locked stones the run keeps.
    locked: Vec<PlacedStone>,
    /// The picked material, when the app knows it.
    material: Option<GemMaterial>,
    /// The scan plan time limit in seconds, `0` for none.
    time_limit_secs: u32,
    /// The limit of Plan Again with More Time, which the field takes when the run is accepted.
    more_time: Option<u32>,
    /// The form's weighed carat, if one was entered.
    weighed_ct: Option<f64>,
    /// The rough's bounding box in mm.
    extents_mm: [f64; 3],
    /// Whether the candidates are the library screen's current filter.
    use_filter: bool,
    /// That filter.
    query: LibraryQuery,
    /// Where the candidate designs come from.
    candidate_source: CandidateSource,
    /// The file-to-rough transform of an imported scan or mesh, for a save.
    source_frame: Option<SourceFrame>,
    /// The Reasons of the locked stones the run keeps, in the order the stones are listed.
    kept_reasons: Vec<String>,
}

/// What an answer needs beside the run: the inputs the result rows are worded from, the
/// rough, settings and material a save stores and the rough the result scene draws.
struct FinishInfo {
    excluded: usize,
    time_limit_secs: u32,
    extents_mm: [f64; 3],
    specific_gravity: f64,
    kerf_mm: f64,
    weighed_ct: Option<f64>,
    titles: BTreeMap<i64, String>,
    /// `(entry id, design id, entry updated_ms)` of the designs sent, for the cache and the
    /// revisions the layouts were planned with.
    targets: Vec<(i64, String, f64)>,
    /// How many candidate designs the job held.
    candidates: usize,
    /// The rough the layouts were planned for.
    model: RoughModel,
    /// The settings the layouts were planned with.
    settings: PlanSettings,
    /// The plan's material name.
    material_name: String,
    /// Where the candidate designs came from.
    candidate_source: CandidateSource,
    /// The Crystal Axis overrides the plan ran with.
    overrides: PlanSettingsOverrides,
    /// The file-to-rough transform of an imported scan or mesh, for a save.
    source_frame: Option<SourceFrame>,
}

/// The Plan button and Ctrl+Enter: validates the inputs and the candidates, asks before
/// results that were not saved are replaced, then sends the plan.
pub(super) fn plan(ctx: &Ctx) {
    plan_with(ctx, None);
}

/// [`plan`], with `more_time` as the time limit in place of the field's when set.
fn plan_with(ctx: &Ctx, more_time: Option<u32>) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    if with_state(|state| state.run.is_running()) {
        return;
    }
    let model = ui.global::<RoughPlanModel>();
    model.set_error_text("".into());
    if model.get_mesh_busy() {
        model.set_error_text(MESH_BUSY_MESSAGE.into());
        return;
    }
    // A text typed but not left yet is part of the model being planned.
    if let Err(message) = super::settle::settle_inputs(ctx) {
        let model_error = model.get_model_error();
        let weight_check = model.get_weight_check_text();
        let blocking = first_message([
            message.as_str(),
            model_error.as_str(),
            weight_check.as_str(),
        ]);
        model.set_error_text(blocking.into());
        return;
    }
    // A stone still being turned is part of what a lock keeps.
    super::axis::finish_turn(ctx);
    match read_form(ctx, &ui, more_time) {
        Ok(form) => {
            guard_unsaved_results(ctx, move |ctx| begin(ctx, form));
        }
        Err(message) => model.set_error_text(message.into()),
    }
}

/// The first of `texts` that is not blank, or an empty string: the message for `error-text`
/// when committing the typed form refused Plan.
fn first_message<'a>(texts: impl IntoIterator<Item = &'a str>) -> String {
    texts
        .into_iter()
        .find(|text| !text.trim().is_empty())
        .unwrap_or_default()
        .to_string()
}

/// Runs `proceed` at once when no results that were not saved are on screen; otherwise opens
/// the replace question and runs `proceed` only when the user confirms.
pub(super) fn guard_unsaved_results(ctx: &Ctx, proceed: impl FnOnce(&Ctx) + 'static) {
    let unsaved = with_state(|state| {
        if state.results_unsaved() {
            state.shown.as_ref().map_or(0, |plan| plan.layouts.len())
        } else {
            0
        }
    });
    if unsaved == 0 {
        proceed(ctx);
        return;
    }
    if let Some(ui) = ctx.ui.upgrade() {
        let model = ui.global::<RoughPlanModel>();
        model.set_confirm_replace_count(count_i32(unsaved));
        model.set_confirm_replace_open(true);
    }
    let heading = if unsaved == 1 {
        REPLACE_ONE_HEADING.to_string()
    } else {
        format!(
            "Replace {} Unsaved Layouts?",
            texts::group_thousands(unsaved)
        )
    };
    let c = ctx.clone();
    crate::editor::unsaved::confirm_action(ctx, &heading, REPLACE_MESSAGE, REPLACE_OK, move || {
        answer_replace(&c, true);
        proceed(&c);
    });
}

/// The answer to the replace question: closes the question. `true` comes from the confirmed
/// dialog, whose continuation runs the waiting plan; `false` (Escape on the screen) keeps the
/// results.
pub(super) fn answer_replace(ctx: &Ctx, _replace: bool) {
    if let Some(ui) = ctx.ui.upgrade() {
        let model = ui.global::<RoughPlanModel>();
        model.set_confirm_replace_open(false);
        model.set_confirm_replace_count(0);
    }
}

/// The Plan Settings form's fields as typed.
fn read_fields(model: &RoughPlanModel<'_>) -> FormFields {
    FormFields {
        kerf_mm: model.get_kerf_mm().to_string(),
        allowance_mm: model.get_allowance_mm().to_string(),
        skin_mm: model.get_skin_mm().to_string(),
        min_width_mm: model.get_min_width_mm().to_string(),
        weighed_ct: model.get_weighed_ct().to_string(),
        max_designs: model.get_max_designs(),
        max_stones: model.get_max_stones(),
        material_index: model.get_material_index(),
    }
}

/// Validates the model and the form; `more_time` takes the place of the time-limit field when
/// set. `Err` is the message for `error-text`.
fn read_form(ctx: &Ctx, ui: &AppWindow, more_time: Option<u32>) -> Result<Form, String> {
    let model = ui.global::<RoughPlanModel>();
    let fields = read_fields(&model);
    let (rough, mut overrides, choices, shown_carat, source_frame) = with_state(|state| {
        (
            state.history.model.clone(),
            state.history.overrides.clone(),
            state.choices.clone(),
            state.shown_carat.clone(),
            state.history.source_frame,
        )
    });
    if let Some(why) = super::rough::plan_refusal_now() {
        return Err(why);
    }
    let (settings, material_name, weighed_ct) =
        current_settings(fields, shown_carat.as_deref(), &choices)?;
    let extents_mm = rough.base.bounding_box_extents();
    check_skin(&settings, extents_mm)?;
    check_kerf_and_allowance(&settings, extents_mm)?;
    let time_limit_secs = match more_time {
        Some(secs) => secs,
        None => read_time_limit(&model, limit_applies(ui))?,
    };
    let use_filter = model.get_use_filter();
    let candidate_source = CandidateSource::from_use_filter(use_filter);
    let material = material_of(ctx, &material_name);
    // The stone choices belong to the results being replaced; the locked stones of the
    // selected result stay and the plan cuts the rest of the rough around them. An opened
    // plan's design rules go to the library entries its designs were found as.
    let statuses = with_state(|state| {
        state
            .shown
            .as_ref()
            .map_or_else(Default::default, |plan| plan.statuses.clone())
    });
    overrides = rules_for_search(&overrides, &statuses);
    let mut locked = super::axis::locked_for_plan(ui)?;
    let kept_reasons = super::axis::locked_reasons_for_plan(ui);
    for stone in &mut locked {
        stone.carat = pleochroma_cut_core::yield_metrics::carat_weight(
            stone.volume_mm3,
            settings.specific_gravity,
        );
    }
    Ok(Form {
        model: rough,
        settings,
        material_name,
        overrides,
        locked,
        material,
        time_limit_secs,
        more_time,
        weighed_ct,
        extents_mm,
        use_filter,
        query: library::current_query(),
        candidate_source,
        source_frame,
        kept_reasons,
    })
}

/// The picked material, by the material list's own naming ([`listed_material`]).
pub(super) fn material_of(ctx: &Ctx, name: &str) -> Option<GemMaterial> {
    let state = ctx.state.borrow();
    let found = listed_material(name, |stored| {
        state
            .custom_materials
            .iter()
            .find(|material| material.name.eq_ignore_ascii_case(stored))
            .cloned()
    })?;
    Some(match found {
        ListedMaterial::BuiltIn(material) => *material,
        ListedMaterial::Catalogue(material) => material,
    })
}

/// Whether the next plan obeys the scan plan time limit (the core's rule).
fn limit_applies(ui: &AppWindow) -> bool {
    let keeps = super::axis::keeps_stones(ui);
    with_state(|state| obeys_time_limit(&state.history.model, keeps))
}

/// Mirrors [`limit_applies`] into the window, which shows the limit field by it.
pub(super) fn push_limit_field(ui: &AppWindow) {
    let applies = limit_applies(ui);
    ui.global::<RoughPlanModel>()
        .set_time_limit_applies(applies);
}

/// The scan plan time limit the form holds: parsed when the limit applies (the field is shown
/// then), the default otherwise, so a field that is hidden never refuses a plan.
fn read_time_limit(model: &RoughPlanModel<'_>, applies: bool) -> Result<u32, String> {
    if applies {
        parse_limit(model.get_time_limit_secs().as_str())
    } else {
        Ok(DEFAULT_TIME_LIMIT_SECS)
    }
}

/// Parses the time-limit field: whole seconds, `0` for no limit, at most [`MAX_LIMIT_SECS`].
fn parse_limit(text: &str) -> Result<u32, String> {
    let secs: u32 = text
        .trim()
        .parse()
        .map_err(|_| BAD_LIMIT_MESSAGE.to_string())?;
    if secs > MAX_LIMIT_SECS {
        return Err(format!(
            "Scan Plan Time Limit must be at most {MAX_LIMIT_SECS} s (0 = no limit)."
        ));
    }
    Ok(secs)
}

/// Fails when one kerf plus the allowance on both sides of a stone is more than the
/// smallest side of a rough with these `extents`: no piece could be sawn from it.
fn check_kerf_and_allowance(
    settings: &pleochroma_cut_core::rough_plan::PlanSettings,
    extents: [f64; 3],
) -> Result<(), String> {
    let needed = 2.0f64.mul_add(settings.allowance_mm, settings.kerf_mm);
    let smallest = extents.into_iter().fold(f64::INFINITY, f64::min);
    if needed <= smallest {
        Ok(())
    } else {
        Err(format!(
            "The kerf ({:.2} mm) and the allowance on both sides of a stone ({:.2} mm) need \
             {needed:.2} mm, more than the rough's smallest side ({smallest:.2} mm).",
            settings.kerf_mm,
            2.0 * settings.allowance_mm,
        ))
    }
}

/// The note on a plan that was stopped by the limit but has layouts.
fn stop_note(limit_secs: u64) -> String {
    format!(
        "Stopped at the time limit ({limit_secs} s): partial search; a rerun may differ. \
         Raise the Scan plan time limit under Plan for a full plan."
    )
}

/// The message for a plan stopped by the limit before any layout existed.
fn nothing_found_message(limit_secs: u64) -> String {
    format!(
        "The time limit ({limit_secs} s) was reached before the plan had found any layout. \
         Raise the Scan plan time limit under Plan (0 = no limit) and plan again."
    )
}

/// Accepts a plan: it owns the run from here, before anything is read, so New Rough and a
/// second Plan wait for it and Cancel ends it. The results on screen are set aside and the
/// candidate designs are read ([`prepare`]).
fn begin(ctx: &Ctx, form: Form) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    if with_state(|state| state.run.is_running()) {
        return;
    }
    let epoch = with_state(|state| {
        state.epoch = state.epoch.wrapping_add(1);
        state.run = RunState::Preparing;
        state.epoch
    });
    let model = ui.global::<RoughPlanModel>();
    with_state(|state| results::drop_pending(&ui, state));
    results::set_place_aside(&model);
    results::clear_outputs(&model);
    super::view::click_meaning_changed(&ui);
    if let Some(secs) = form.more_time {
        model.set_time_limit_secs(secs.to_string().into());
    }
    super::axis::push_panel(&ui);
    super::axis::push_rows(ctx, &ui);
    let ctx = ctx.clone();
    crate::platform::spawn_local(prepare::prepare_and_launch(ctx, epoch, form));
}

/// Sends the prepared plan of run `epoch` to the planner lane with its progress reports.
fn launch(
    ctx: &Ctx,
    epoch: u64,
    form: Form,
    entries: &[LibraryEntry],
    excluded: usize,
    designs: Vec<(i64, DesignSource)>,
) {
    with_state(|state| state.run = RunState::Running);
    let Form {
        model,
        settings,
        material_name,
        overrides,
        locked,
        material,
        time_limit_secs,
        weighed_ct,
        extents_mm,
        candidate_source,
        source_frame,
        kept_reasons,
        ..
    } = form;
    with_state(|state| state.kept_reasons = kept_reasons);
    let ids: Vec<i64> = entries.iter().map(|entry| entry.item.id).collect();
    let info = FinishInfo {
        excluded,
        time_limit_secs,
        extents_mm,
        specific_gravity: settings.specific_gravity,
        kerf_mm: settings.kerf_mm,
        weighed_ct,
        titles: entries
            .iter()
            .map(|entry| (entry.item.id, entry.item.title.clone()))
            .collect(),
        model: model.clone(),
        settings,
        material_name: material_name.clone(),
        candidate_source,
        overrides: overrides.clone(),
        source_frame,
        targets: entries
            .iter()
            .map(|entry| (entry.item.id, entry.design_id.clone(), entry.updated_ms))
            .collect(),
        candidates: ids.len(),
    };
    let request = PlanRequest {
        job: PlanJob {
            ids,
            model,
            settings,
            material_name,
            overrides,
            locked,
        },
        designs,
        material,
        time_limit_secs: (time_limit_secs > 0).then(|| f64::from(time_limit_secs)),
    };
    let hook: Rc<dyn Fn(SolveProgress)> = Rc::new(progress_hook(ctx, epoch));
    mailbox::send(
        ctx,
        RoughJob::Plan(Box::new(request)),
        Some(hook),
        move |ctx, answer| finish(ctx, epoch, info, answer),
    );
}
