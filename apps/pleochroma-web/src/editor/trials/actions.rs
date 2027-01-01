//! What each control of the browser's Trials view does: Keep as Trial, Restore, Compare to
//! Current, Set as Baseline, Save as Variant..., Delete, the star and the note, the sort,
//! Record Every Change, Re-score Trials and Measure the Pattern -- the desktop's handlers of
//! the same names. Picking a row (the preview on the stone) is in `preview`.
//!
//! Every function runs on the page thread. None holds the [`Store`] borrow across a borrow of
//! the app state or across a call into Slint: what it needs is read in a short borrow, the
//! store is borrowed on its own, and messages and refreshes come after both are released.
//!
//! # Jobs
//!
//! - A trial without solved masts is previewed after `SolveRequest::Solve` on the figures
//!   Worker (`JobKey::TrialPreview`, see `preview`); the trial with masts is shown at once.
//! - "Re-score Trials" submits one `ScoreDesign` per trial that needs it
//!   (`JobKey::Rescore(number)`), with the design-now material; each answer is filed with
//!   [`TrialBook::file_rescored`] under the key the trial was scored under, and `rescoring`
//!   stays true until the last answer (`Store::rescore_left`).
//! - "Measure the Pattern" submits one `MeasurePattern` for the selected trial
//!   (`JobKey::Pattern`), one run at a time. The Baseline's design is traced with it when
//!   there is one; an answer that was started against another material part or another
//!   Baseline epoch is dropped unread (`Store::pattern`).
//! - A preview or a job of another design, another selection or another run is dropped when
//!   its answer arrives.
//!
//! [`Store`]: super::Store
//! [`TrialBook::file_rescored`]: pleochroma_editor::trials::TrialBook::file_rescored

use super::{
    MaterialFacts, own_edit_recorded, preview, record_trial, refresh, snap_of, with_store,
};
use crate::{
    AppWindow, DeepSolveModel, GuideModel, OptimizeModel, PathsModel, SweepModel, TrialsModel,
    app::{
        Ctx,
        push::{MessageKind, show_message},
    },
    editor::{
        baseline,
        compare::{self as compare_window, CompareSide},
        edit::{Dirty, finish_edit, set_selection, with_app},
        guide::raise,
        variants,
    },
    views,
};
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::Design;
use pleochroma_editor::{
    compare_view::session::CompareOrigin,
    guide::solving_events::{TRIAL_KEPT, TRIAL_RESTORED},
    long_jobs::{self, LongJob},
    material_lookup::design_stone_material,
    trials as texts,
    trials::{PatternStamp, RescoreItem, Trial, TrialOrigin, material_part, pattern_subject},
};
use pleochroma_web_core::{
    jobs::JobKey,
    solve::{
        MaterialSelectionData, PatternParams, PatternSubjectData, RowMetricsData, ScoreParams,
        SolveRequest, SolveResponse, SolvedTierData, design_to_toml,
    },
    typed_draft::settle_trial_note,
};
use slint::{ComponentHandle, SharedString};
use std::rc::Rc;

/// Registers the Trials view's callbacks and its note length. Called once from `editor::wire`.
pub fn wire(ui: &AppWindow, ctx: &Ctx) {
    let model = ui.global::<TrialsModel>();
    model.set_note_limit(i32::try_from(texts::NOTE_LIMIT).unwrap_or(i32::MAX));
    let c = ctx.clone();
    model.on_keep_trial(move || {
        if crate::editor::settle_typed(&c) {
            keep_trial(&c);
        }
    });
    let c = ctx.clone();
    model.on_select(move |number| {
        if let Ok(number) = u32::try_from(number)
            && settle_note(&c)
        {
            preview::select(&c, number);
        }
    });
    let c = ctx.clone();
    model.on_restore(move || {
        if crate::editor::settle_typed(&c) {
            restore(&c);
        }
    });
    let c = ctx.clone();
    model.on_compare(move || {
        if crate::editor::settle_typed(&c) {
            compare(&c);
        }
    });
    let c = ctx.clone();
    model.on_set_as_baseline(move || {
        if crate::editor::settle_typed(&c) {
            set_as_baseline(&c);
        }
    });
    let c = ctx.clone();
    model.on_save_as_variant(move || {
        if crate::editor::settle_typed(&c) {
            save_as_variant(&c);
        }
    });
    let c = ctx.clone();
    model.on_delete(move || delete(&c));
    let c = ctx.clone();
    model.on_toggle_star(move |number| {
        if let Ok(number) = u32::try_from(number) {
            toggle_star(&c, number);
        }
    });
    let c = ctx.clone();
    model.on_commit_trial_note(move |number: SharedString, text: SharedString| {
        commit_note(&c, number.as_str(), text.as_str()).into()
    });
    model.on_note_typed(|text: SharedString| note_typed(text.as_str()));
    let c = ctx.clone();
    model.on_sort_changed(move |index| sort_changed(&c, index));
    model.on_record_every_change_toggled(record_every_change_toggled);
    let c = ctx.clone();
    model.on_rescore(move || {
        if crate::editor::settle_typed(&c) {
            rescore(&c);
        }
    });
    let c = ctx.clone();
    model.on_measure_pattern(move || {
        if crate::editor::settle_typed(&c) {
            measure_pattern(&c);
        }
    });
}

// --- small helpers ---------------------------------------------------------------------------

/// The selected trial, or says that there is none.
fn selected_trial(ctx: &Ctx) -> Option<Trial> {
    let trial = with_store(|store| {
        store
            .book
            .selected
            .and_then(|number| store.book.list.get(number).cloned())
    })
    .flatten();
    if trial.is_none() {
        show_message(ctx, MessageKind::Info, texts::NO_SELECTION_TEXT);
    }
    trial
}

/// Shows the list as it is now.
pub(super) fn refresh_now(ctx: &Ctx) {
    let snap = snap_of(ctx);
    refresh(ctx, &snap);
}

/// Whether a running job stands in the way of `wanted`; says which one when it does.
fn refused(ctx: &Ctx, wanted: LongJob) -> bool {
    let Some(ui) = ctx.ui.upgrade() else {
        return false;
    };
    let running: Vec<LongJob> = [
        (
            ui.global::<OptimizeModel>().get_running(),
            LongJob::Optimize,
        ),
        (
            ui.global::<DeepSolveModel>().get_running(),
            LongJob::DeepSolve,
        ),
        (ui.global::<SweepModel>().get_running(), LongJob::AngleSweep),
        (ui.global::<PathsModel>().get_running(), LongJob::DesignPaths),
    ]
    .into_iter()
    .filter_map(|(on, job)| on.then_some(job))
    .collect();
    let Some(blocker) = long_jobs::blocking(wanted, &running) else {
        return false;
    };
    show_message(ctx, MessageKind::Info, &blocker.refusal());
    true
}

// --- keeping ---------------------------------------------------------------------------------

/// "Keep as Trial": the design as it is now.
fn keep_trial(ctx: &Ctx) {
    let has_design = if let Ok(app) = ctx.state.try_borrow() {
        app.design.is_some()
    } else {
        show_message(ctx, MessageKind::Info, texts::EDITOR_BUSY_TEXT);
        return;
    };
    if !has_design {
        show_message(ctx, MessageKind::Info, texts::NO_DESIGN_TEXT);
        return;
    }
    if let Some(number) = record_trial(ctx, TrialOrigin::Manual, None) {
        show_message(ctx, MessageKind::Success, &texts::kept_text(number));
        raise(ctx, TRIAL_KEPT);
    }
}

// --- the buttons under the table ------------------------------------------------------------

/// How a Restore ended, decided inside the app-state borrow.
enum Restored {
    /// The trial is the current design already.
    Current,
    /// The trial could not be turned into an edit, with the sentence to show.
    Refused(String),
    /// The edit was applied.
    Applied,
    /// The edit was applied and refused by the session.
    Failed(String),
}

/// "Restore": the selected trial's design back, as one undo step worded "Restore Trial N". Not
/// recorded as a trial.
fn restore(ctx: &Ctx) {
    if !settle_note(ctx) {
        return;
    }
    if let Some(ui) = ctx.ui.upgrade()
        && !ui.global::<GuideModel>().invoke_allows_history()
    {
        return;
    }
    let Some(trial) = selected_trial(ctx) else {
        return;
    };
    let outcome = with_app(ctx, |app| {
        let epoch = app.design_epoch;
        let flat_before = app.design.as_ref()?.session.design.tiers.len();
        let state = app.design.as_mut()?;
        let edit = match texts::restore_edit(&state.session.design, &trial, epoch) {
            Ok(Some(edit)) => edit,
            Ok(None) => return Some(Restored::Current),
            Err(reason) => return Some(Restored::Refused(reason)),
        };
        let label = texts::restore_label(trial.number);
        match state.session.try_apply_mapped(edit, Some(label.as_str())) {
            Ok((_change, renumbering)) => {
                let flat_after = state.session.design.tiers.len();
                let concave_after = state.session.design.concave_tiers.len();
                let followed = app.selected_tier.and_then(|row| {
                    renumbering.map_table_row(row, flat_before, flat_after, concave_after)
                });
                set_selection(app, followed);
                Some(Restored::Applied)
            }
            Err(error) => Some(Restored::Failed(error.to_string())),
        }
    });
    match outcome {
        None => {}
        Some(Restored::Current) => {
            show_message(ctx, MessageKind::Info, texts::CURRENT_TRIAL_TEXT);
        }
        Some(Restored::Refused(reason)) => show_message(ctx, MessageKind::Warning, &reason),
        Some(Restored::Failed(error)) => {
            show_message(ctx, MessageKind::Warning, &texts::cannot_take_text(&error));
        }
        Some(Restored::Applied) => {
            // The restore is the cutter's, not an edit to record; and the stone goes back to
            // the real design.
            own_edit_recorded(ctx);
            let _ = with_store(|store| {
                store.book.selected = None;
                store.end_preview();
            });
            finish_edit(ctx, Dirty::All);
            show_message(
                ctx,
                MessageKind::Success,
                &texts::restored_text(trial.number),
            );
            refresh_now(ctx);
            raise(ctx, TRIAL_RESTORED);
        }
    }
}

/// "Compare to Current": the selected trial and the design now, side by side in the Compare
/// window.
fn compare(ctx: &Ctx) {
    if !settle_note(ctx) {
        return;
    }
    let Some(trial) = selected_trial(ctx) else {
        return;
    };
    let current = if let Ok(app) = ctx.state.try_borrow() {
        app.design.as_ref().map(|state| {
            (
                state.session.design.clone(),
                app.current_solved().map(<[SolvedTier]>::to_vec),
            )
        })
    } else {
        show_message(ctx, MessageKind::Info, texts::EDITOR_BUSY_TEXT);
        return;
    };
    let Some((design, solved)) = current else {
        return;
    };
    let before = CompareSide {
        label: texts::trial_side_label(trial.number),
        design: Rc::new(trial.design),
        solved: trial.solved,
    };
    let after = CompareSide {
        label: texts::CURRENT_DESIGN_LABEL.to_owned(),
        design: Rc::new(design),
        solved,
    };
    compare_window::open_view_only(ctx, before, after, CompareOrigin::Variants, Vec::new());
}

/// "Set as Baseline": the selected trial's design, with its masts, as the Baseline.
fn set_as_baseline(ctx: &Ctx) {
    if !settle_note(ctx) {
        return;
    }
    let Some(trial) = selected_trial(ctx) else {
        return;
    };
    baseline::set_baseline_to(
        ctx,
        &trial.design,
        trial.solved,
        &texts::trial_side_label(trial.number),
    );
    refresh_now(ctx);
}

/// "Save as Variant...": the selected trial's design (not the design now) as a variant of the
/// open design, named "Trial N".
fn save_as_variant(ctx: &Ctx) {
    if !settle_note(ctx) {
        return;
    }
    let Some(trial) = selected_trial(ctx) else {
        return;
    };
    let name = texts::trial_side_label(trial.number);
    variants::save_design(
        ctx,
        trial.design,
        Some(name.as_str()),
        &trial.note,
        trial.design_epoch,
    );
}

/// "Delete": removes the selected trial and stops its preview and pattern measurement.
fn delete(ctx: &Ctx) {
    let removed = with_store(|store| {
        let number = store.book.selected?;
        store.note_draft.discard();
        let was_previewing = store.preview.is_some();
        store.end_preview();
        let pattern_stopped = store
            .pattern
            .as_ref()
            .is_some_and(|(running, _)| *running == number);
        if pattern_stopped {
            store.pattern = None;
            store.pattern_run = store.pattern_run.wrapping_add(1);
        }
        store.book.remove(number);
        Some((was_previewing, pattern_stopped))
    })
    .flatten();
    let Some((was_previewing, pattern_stopped)) = removed else {
        show_message(ctx, MessageKind::Info, texts::NO_SELECTION_TEXT);
        return;
    };
    if pattern_stopped {
        crate::figures::cancel(JobKey::Pattern);
    }
    if was_previewing {
        views::end_candidate(ctx);
    }
    refresh_now(ctx);
}

// --- the table -----------------------------------------------------------------------------

/// The star of trial `number`.
fn toggle_star(ctx: &Ctx, number: u32) {
    let _ = with_store(|store| store.book.toggle_star(number));
    refresh_now(ctx);
}

/// The note typed for the picked trial, held until it is kept.
fn note_typed(text: &str) {
    let _ = with_store(|store| {
        let Some(number) = store.book.selected else {
            return;
        };
        let stored = store
            .book
            .list
            .get(number)
            .map_or_default(|trial| trial.note.clone());
        store.note_draft.typed(number, text, &stored);
    });
}

/// Keeps `text` as the note of the trial numbered `number`; "" when it is kept, else the
/// sentence why not. A note over the limit stays in the field.
fn commit_note(ctx: &Ctx, number: &str, text: &str) -> String {
    let Ok(number) = number.parse::<u32>() else {
        return texts::TRIAL_GONE_TEXT.to_owned();
    };
    let settled = with_store(|store| {
        let stored = store
            .book
            .list
            .get(number)
            .map_or_default(|trial| trial.note.clone());
        store.note_draft.typed(number, text, &stored);
        settle_trial_note(&mut store.note_draft, &mut store.book)
    });
    let Some(settled) = settled else {
        return String::new();
    };
    refresh_now(ctx);
    settled.err().unwrap_or_default()
}

/// Keeps the note typed for a trial and not kept yet. `false`: it was refused, and the reason
/// is on screen.
pub fn settle_note(ctx: &Ctx) -> bool {
    let settled = with_store(|store| settle_trial_note(&mut store.note_draft, &mut store.book));
    match settled {
        None | Some(Ok(true)) => true,
        Some(Ok(false)) => {
            show_message(
                ctx,
                MessageKind::Info,
                "The trial is gone, so the note typed for it was dropped.",
            );
            true
        }
        Some(Err(reason)) => {
            refresh_now(ctx);
            show_message(ctx, MessageKind::Error, &reason);
            false
        }
    }
}

/// The sort entry the cutter picked.
fn sort_changed(ctx: &Ctx, index: i32) {
    let _ = with_store(|store| store.book.sort_index = index);
    refresh_now(ctx);
}

/// The "Record Every Change" box was ticked or cleared.
fn record_every_change_toggled(on: bool) {
    let _ = with_store(|store| {
        store.book.every_change = on;
        store.book.owed = None;
    });
}

// --- re-scoring and measuring ----------------------------------------------------------------

/// What an Optimize run, a Deep Solve, an Angle Sweep or a Paths run left for "Re-score
/// Trials" and "Measure the Pattern" to read, in one short borrow of the app state.
struct DesignNow {
    design: Design,
    /// The trial key of the design now.
    key: String,
    /// What the key reads of the custom material the design names.
    facts: MaterialFacts,
    custom: Vec<pleochroma::optics::materials::GemMaterial>,
}

/// Reads the design now, refusing an unusable material with the catalog's sentence.
fn design_now(ctx: &Ctx) -> Option<DesignNow> {
    let outcome = {
        let Ok(app) = ctx.state.try_borrow() else {
            show_message(ctx, MessageKind::Info, texts::EDITOR_BUSY_TEXT);
            return None;
        };
        match app.design.as_ref() {
            None => Ok(None),
            Some(state) => {
                if let Err(problem) =
                    design_stone_material(&state.session.design, &app.custom_materials)
                {
                    Err(problem.sentence())
                } else {
                    let design = state.session.design.clone();
                    let facts = MaterialFacts::of(&app, state, design.material.name.as_deref());
                    Ok(Some(DesignNow {
                        key: facts.design_key(&design),
                        design,
                        facts,
                        custom: app.custom_materials.clone(),
                    }))
                }
            }
        }
    };
    match outcome {
        Ok(now) => now,
        Err(sentence) => {
            show_message(ctx, MessageKind::Error, &sentence);
            None
        }
    }
}

/// One trial "Re-score Trials" scores, with the key its figures are filed under: the material
/// and optics of the design now, the trial's own effects and the axis it was scored under.
struct RescoreJob {
    number: u32,
    design: Design,
    solved: Option<Vec<SolvedTier>>,
    filed_under: String,
}

/// "Re-score Trials": scores the trials of another material, or not scored, under the design's
/// material, optics and axis on the figures Worker.
fn rescore(ctx: &Ctx) {
    if refused(ctx, LongJob::TrialScores) {
        return;
    }
    let Some(now) = design_now(ctx) else {
        return;
    };
    let planned = with_store(|store| {
        if store.rescore_left > 0 {
            return None;
        }
        let jobs: Vec<RescoreJob> = store
            .book
            .items_to_rescore(&now.key, &now.design)
            .into_iter()
            .map(|item: RescoreItem| {
                let filed_under = now.facts.key(
                    &now.design.material,
                    &item.design.render_effects,
                    now.design.meta.refractive_index,
                );
                RescoreJob {
                    number: item.number,
                    design: item.design,
                    solved: item.solved,
                    filed_under,
                }
            })
            .collect();
        Some(jobs)
    });
    let Some(jobs) = planned else {
        // The store was in use; nothing started.
        return;
    };
    let Some(jobs) = jobs else {
        // A re-score is already running.
        return;
    };
    if jobs.is_empty() {
        show_message(ctx, MessageKind::Info, texts::ALL_SCORED_TEXT);
        return;
    }
    let count = jobs.len();
    let run = with_store(|store| {
        store.rescore_left = count;
        store.rescore_run = store.rescore_run.wrapping_add(1);
        store.rescore_run
    });
    let Some(run) = run else {
        return;
    };
    let material = MaterialSelectionData::from(&now.design.material);
    for job in jobs {
        submit_rescore(ctx, run, job, &material, &now.custom);
    }
    refresh_now(ctx);
}

/// Submits one trial's `ScoreDesign` job on the figures Worker.
fn submit_rescore(
    ctx: &Ctx,
    run: u64,
    job: RescoreJob,
    material: &MaterialSelectionData,
    custom: &[pleochroma::optics::materials::GemMaterial],
) {
    let params = ScoreParams {
        material: material.clone(),
        solved: job
            .solved
            .map(|tiers| tiers.iter().map(SolvedTierData::from).collect()),
        tilt: false,
    };
    let request = SolveRequest::ScoreDesign {
        params,
        custom_materials: custom.to_vec(),
    };
    let number = job.number;
    let filed_under = job.filed_under;
    crate::figures::submit(
        ctx,
        JobKey::Rescore(number),
        &job.design,
        request,
        Box::new(move |ctx: &Ctx, response: SolveResponse| {
            file_rescored(ctx, run, number, &filed_under, response);
        }),
    );
}

/// Files one re-score answer under `key`: scored figures, or no stone (`metrics` `None`). A
/// cancelled or failed job leaves the trial as it was, so it may be scored again. An answer of
/// an older run is dropped.
fn file_rescored(ctx: &Ctx, run: u64, number: u32, key: &str, response: SolveResponse) {
    let scored = match response {
        SolveResponse::DesignScored(scored) => {
            Some(scored.metrics.as_ref().map(RowMetricsData::to_editor))
        }
        _ => None,
    };
    let filed = with_store(|store| {
        if store.rescore_run != run || store.rescore_left == 0 {
            return false;
        }
        if let Some(metrics) = scored {
            store.book.file_rescored(number, metrics, key);
        }
        store.rescore_left = store.rescore_left.saturating_sub(1);
        true
    });
    if filed.unwrap_or(false) {
        refresh_now(ctx);
    }
}

/// "Measure the Pattern": traces the selected trial's rock stack (and the Baseline's, for the
/// changes) under the Grading tray on the figures Worker. Nothing starts it but this button.
fn measure_pattern(ctx: &Ctx) {
    let Some(trial) = selected_trial(ctx) else {
        return;
    };
    if with_store(|store| store.pattern.is_some()).unwrap_or(false) {
        show_message(ctx, MessageKind::Info, texts::PATTERN_BUSY_TEXT);
        return;
    }
    if refused(ctx, LongJob::PatternMeasure) {
        return;
    }
    let Some(now) = design_now(ctx) else {
        return;
    };
    let subject = match pattern_subject(&trial, &now.key, &now.design.render_effects) {
        Ok(subject) => subject,
        Err(reason) => {
            show_message(ctx, MessageKind::Info, reason);
            return;
        }
    };
    let filed = trial.material_key.clone();
    let stamp: PatternStamp = (material_part(&now.key).to_owned(), baseline::marker().0);
    let baseline_subject = baseline::current().and_then(|(_, snapshot)| {
        let design_toml = design_to_toml(&snapshot.design).ok()?;
        let solved = snapshot
            .solved
            .map(|tiers| tiers.iter().map(SolvedTierData::from).collect());
        Some(PatternSubjectData {
            design_toml,
            solved,
        })
    });
    let run = with_store(|store| {
        store.pattern_run = store.pattern_run.wrapping_add(1);
        store.pattern = Some((trial.number, stamp.clone()));
        store.pattern_run
    });
    let Some(run) = run else {
        return;
    };
    let request = SolveRequest::MeasurePattern {
        params: PatternParams {
            baseline: baseline_subject,
            material: MaterialSelectionData::from(&now.design.material),
            maps: false,
        },
        custom_materials: now.custom,
    };
    let number = trial.number;
    crate::figures::submit(
        ctx,
        JobKey::Pattern,
        &subject,
        request,
        Box::new(move |ctx: &Ctx, response: SolveResponse| {
            file_pattern(ctx, run, number, (&stamp, &filed), response);
        }),
    );
    refresh_now(ctx);
}

/// Files one "Measure the Pattern" answer for trial `number`, measured against the stamp and
/// the figures key of `made`. A run started against another material part or another Baseline
/// epoch than the ones now is dropped unread, as is an answer of an older run.
fn file_pattern(
    ctx: &Ctx,
    run: u64,
    number: u32,
    made: (&PatternStamp, &str),
    response: SolveResponse,
) {
    let (stamp, filed) = made;
    let snap = snap_of(ctx);
    let now_stamp: PatternStamp = (material_part(&snap.key).to_owned(), baseline::marker().0);
    let mut message: Option<(MessageKind, String)> = None;
    let finished = with_store(|store| {
        if store.pattern_run != run
            || store
                .pattern
                .as_ref()
                .is_none_or(|(running, made)| *running != number || made != stamp)
        {
            return;
        }
        store.pattern = None;
        if now_stamp != *stamp {
            return;
        }
        match response {
            SolveResponse::PatternMeasured(Some(data)) => {
                store
                    .book
                    .file_pattern(number, data.to_editor(), stamp.clone(), filed.to_owned());
            }
            SolveResponse::PatternMeasured(None) => {
                message = Some((MessageKind::Info, texts::NO_STONE_PATTERN_TEXT.to_owned()));
            }
            SolveResponse::AnalysisFailed {
                message: reason, ..
            } => {
                message = Some((MessageKind::Error, reason));
            }
            _ => {}
        }
    });
    if finished.is_none() {
        return;
    }
    if let Some((kind, text)) = message {
        show_message(ctx, kind, &text);
    }
    refresh_now(ctx);
}
