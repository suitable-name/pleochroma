//! Governed Optimize form, immutable candidate previews and atomic Apply.
use super::Shared;
use crate::{AppWindow, OptimizeModel, OptimizeRange, push::toast};
use pleochroma_editor::{
    optimize_view::{self, RangeInput, RangeRow, RunDraft, RunForm, Toggle, Toggles},
    snapshot::{DesignSnapshot, DiffStatus, SnapshotOrigin, compare_rows},
};
use pleochroma_mobile_core::{
    operations::{InputFingerprint, OperationIdentity, OperationPhase},
    optimization::{self, OptimizationJob, OptimizationResult, RangesJob, RangesKey},
    tasks::BackgroundQueue,
};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::{
    cell::{Cell, RefCell},
    panic::{AssertUnwindSafe, catch_unwind},
    rc::Rc,
    time::{Duration, Instant},
};

/// Whether Optimize and Check Shift run in this build: debug builds, or builds with the
/// `validated-design-search` feature.
pub const RELEASE_READY: bool = cfg!(debug_assertions) || cfg!(feature = "validated-design-search");
struct Runtime {
    active: Option<OperationIdentity>,
    shared: Shared,
    queue: BackgroundQueue,
    result: Option<OptimizationResult>,
    selected: Option<usize>,
    /// The rows of the angle ranges as they were last written into the table.
    shown_ranges: Vec<OptimizeRange>,
    /// The queue of the angle ranges: the search can hold the other one for minutes.
    ranges: BackgroundQueue,
    /// What the table that is being made was asked for.
    ranges_asked: Option<RangesKey>,
}
thread_local! { static RUNTIME: RefCell<Option<Runtime>> = const { RefCell::new(None) }; }

pub fn wire(window: &AppWindow, state: &Shared) {
    RUNTIME.with(|value| {
        *value.borrow_mut() = Some(Runtime {
            active: None,
            shared: Rc::clone(state),
            queue: BackgroundQueue::new("optimization"),
            result: None,
            selected: None,
            shown_ranges: Vec::new(),
            ranges: BackgroundQueue::new("optimize-ranges"),
            ranges_asked: None,
        });
    });
    let model = window.global::<OptimizeModel>();
    model.set_release_ready(RELEASE_READY);
    model.set_presets(ModelRc::new(VecModel::from(
        optimize_view::preset_labels_without_lively()
            .into_iter()
            .map(Into::into)
            .collect::<Vec<slint::SharedString>>(),
    )));
    wire_form(window, state);
    wire_select(window);
    wire_commit(window);
}

/// The form: show, reset, start, cancel and close.
fn wire_form(window: &AppWindow, state: &Shared) {
    let model = window.global::<OptimizeModel>();
    let (weak, shared) = (window.as_weak(), Rc::clone(state));
    model.on_show(move || {
        let Some(window) = weak.upgrade() else { return };
        window
            .global::<OptimizeModel>()
            .set_vary_anchored(optimize_view::default_vary_anchored(
                &shared.borrow().session.design,
            ));
        reset_ranges(&window, &shared);
        window.global::<OptimizeModel>().set_open(true);
    });
    let (weak, shared) = (window.as_weak(), Rc::clone(state));
    model.on_reset_ranges(move || {
        if let Some(window) = weak.upgrade() {
            reset_ranges(&window, &shared);
        }
    });
    let weak = window.as_weak();
    model.on_start(move || {
        if let Some(window) = weak.upgrade() {
            start(&window);
        }
    });
    let (weak, shared) = (window.as_weak(), Rc::clone(state));
    model.on_cancel(move || {
        shared.borrow_mut().operations.cancel();
        if let Some(window) = weak.upgrade() {
            window
                .global::<OptimizeModel>()
                .set_status("Cancelling at the next engine checkpoint...".into());
            window.global::<OptimizeModel>().set_can_apply(false);
        }
    });
    let weak = window.as_weak();
    model.on_close(move || {
        if let Some(window) = weak.upgrade() {
            if window.global::<OptimizeModel>().get_running() {
                window.global::<OptimizeModel>().invoke_cancel();
            }
            window.global::<OptimizeModel>().set_open(false);
        }
    });
}

/// Choosing a candidate: its comparison with the original.
fn wire_select(window: &AppWindow) {
    let model = window.global::<OptimizeModel>();
    let weak = window.as_weak();
    model.on_select(move |index| {
        let (Some(window), Ok(index)) = (weak.upgrade(), usize::try_from(index)) else {
            return;
        };
        let answer = RUNTIME.with(|value| {
            let mut guard = value.borrow_mut();
            let runtime = guard
                .as_mut()
                .ok_or_else(|| "The editor is closed.".to_owned())?;
            let app = runtime.shared.borrow();
            let result = runtime
                .result
                .as_ref()
                .ok_or_else(|| "Run Optimize first.".to_owned())?;
            let inputs = current_fingerprint(&window, &app, &runtime.shown_ranges)?;
            let candidate = optimization::preview(&app, result, index, inputs)?;
            let solved = result
                .previews
                .get(index)
                .and_then(|preview| preview.as_ref().ok())
                .map(|preview| preview.1.as_slice());
            let snapshot = DesignSnapshot {
                design: app.session.design.clone(),
                solved: Some(result.original_solved.clone()),
                label: "Original".into(),
                origin: SnapshotOrigin::Taken,
            };
            let comparison = compare_rows(&snapshot, &candidate, solved)
                .into_iter()
                .filter(|row| row.status != DiffStatus::Same)
                .map(|row| {
                    format!(
                        "{} · {} → {} · mast delta {} · {}",
                        row.name,
                        row.old_angle,
                        row.new_angle,
                        row.mast_delta,
                        row.status.label()
                    )
                })
                .collect::<Vec<_>>()
                .join("\n");
            runtime.selected = Some(index);
            Ok::<_, String>(comparison)
        });
        let model = window.global::<OptimizeModel>();
        match answer {
            Ok(text) => {
                model.set_comparison(text.into());
                model.set_can_apply(true);
            }
            Err(error) => {
                model.set_comparison(error.into());
                model.set_can_apply(false);
            }
        }
    });
}

/// Apply and Save Variant of the chosen candidate.
fn wire_commit(window: &AppWindow) {
    let model = window.global::<OptimizeModel>();
    let weak = window.as_weak();
    model.on_apply(move || {
        let Some(window) = weak.upgrade() else { return };
        let answer = RUNTIME.with(|value| {
            let guard = value.borrow();
            let runtime = guard
                .as_ref()
                .ok_or_else(|| "The editor is closed.".to_owned())?;
            let mut app = runtime.shared.borrow_mut();
            let result = runtime
                .result
                .as_ref()
                .ok_or_else(|| "Run Optimize first.".to_owned())?;
            let index = runtime
                .selected
                .ok_or_else(|| "Select a candidate first.".to_owned())?;
            let inputs = current_fingerprint(&window, &app, &runtime.shown_ranges)?;
            optimization::apply(&mut app, result, index, inputs)?;
            Ok::<_, String>(Rc::clone(&runtime.shared))
        });
        match answer {
            Ok(shared) => {
                window.global::<OptimizeModel>().set_can_apply(false);
                super::after_edit(&window, &shared);
            }
            Err(error) => toast::show(&window, &error),
        }
    });
    let weak = window.as_weak();
    model.on_save_variant(move || {
        let Some(window) = weak.upgrade() else { return };
        let answer = RUNTIME.with(|value| {
            let guard = value.borrow();
            let runtime = guard
                .as_ref()
                .ok_or_else(|| "The editor is closed.".to_owned())?;
            let app = runtime.shared.borrow();
            let result = runtime
                .result
                .as_ref()
                .ok_or_else(|| "Run Optimize first.".to_owned())?;
            let index = runtime
                .selected
                .ok_or_else(|| "Select a candidate first.".to_owned())?;
            let inputs = current_fingerprint(&window, &app, &runtime.shown_ranges)?;
            let design = optimization::preview(&app, result, index, inputs)?;
            Ok::<_, String>((Rc::clone(&runtime.shared), design))
        });
        match answer {
            Ok((shared, design)) => super::variants::save_candidate(
                &window,
                &shared,
                &design,
                &window.global::<OptimizeModel>().get_variant_name(),
            ),
            Err(error) => toast::show(&window, &error),
        }
    });
}

/// Empties the table of angle ranges and asks the worker for the rows of the design.
fn reset_ranges(window: &AppWindow, shared: &Shared) {
    let model = window.global::<OptimizeModel>();
    let job = RangesJob::capture(&shared.borrow(), model.get_vary_anchored());
    let key = job.key();
    model.set_ranges(ModelRc::new(VecModel::from(Vec::<OptimizeRange>::new())));
    model.set_ranges_note("Reading the tiers...".into());
    let weak = window.as_weak();
    RUNTIME.with(|value| {
        let mut guard = value.borrow_mut();
        let Some(runtime) = guard.as_mut() else {
            return;
        };
        runtime.shown_ranges.clear();
        runtime.ranges_asked = Some(key);
        runtime.ranges.submit(move || {
            let rows = catch_unwind(AssertUnwindSafe(|| job.rows()))
                .unwrap_or_else(|_| Err("The angle ranges could not be read.".into()));
            let _queued =
                weak.upgrade_in_event_loop(move |window| land_ranges(&window, key, rows));
        });
    });
}

/// Writes the worker's rows into the table, if they are the ones asked for last.
fn land_ranges(window: &AppWindow, key: RangesKey, rows: Result<Vec<RangeRow>, String>) {
    RUNTIME.with(|value| {
        let mut guard = value.borrow_mut();
        let Some(runtime) = guard.as_mut() else {
            return;
        };
        if !wanted(runtime.ranges_asked, key) {
            return;
        }
        runtime.ranges_asked = None;
        let note = ranges_note(&rows);
        let table: Vec<OptimizeRange> = rows
            .unwrap_or_default()
            .into_iter()
            .map(table_row)
            .collect();
        runtime.shown_ranges.clone_from(&table);
        let model = window.global::<OptimizeModel>();
        model.set_ranges(ModelRc::new(VecModel::from(table)));
        model.set_ranges_note(note.into());
    });
}

/// Whether the answer for `key` is the one asked for last.
const fn wanted(asked: Option<RangesKey>, key: RangesKey) -> bool {
    match asked {
        Some(last) => {
            last.generation == key.generation && last.vary_anchored == key.vary_anchored
        }
        None => false,
    }
}

/// One row of the table, with the ends of its range as magnitudes.
fn table_row(row: RangeRow) -> OptimizeRange {
    let (first, second) = (row.min_deg.abs(), row.max_deg.abs());
    OptimizeRange {
        tier: i32::try_from(row.tier).unwrap_or(i32::MAX),
        name: row.name.into(),
        minimum: optimize_view::format_range_value(first.min(second)).into(),
        maximum: optimize_view::format_range_value(first.max(second)).into(),
        locked: row.driven,
    }
}

/// The line under the caption of the angle ranges: why the table is empty, or nothing.
fn ranges_note(rows: &Result<Vec<RangeRow>, String>) -> String {
    match rows {
        Err(error) => error.clone(),
        Ok(found) if found.is_empty() => "No tier can change with these settings.".to_owned(),
        Ok(_) => String::new(),
    }
}

/// The ranges the cutter typed: the rows that differ from the ones the table was filled
/// with. An untouched row keeps the default range of its tier.
fn typed_ranges(
    rows: &[OptimizeRange],
    shown: &[OptimizeRange],
) -> Result<Vec<RangeInput>, String> {
    rows.iter()
        .filter(|row| {
            !shown.iter().any(|old| {
                old.tier == row.tier
                    && old.minimum == row.minimum
                    && old.maximum == row.maximum
            })
        })
        .map(|row| {
            Ok(RangeInput {
                tier: usize::try_from(row.tier).map_err(|_| "Invalid tier range".to_owned())?,
                min_text: row.minimum.to_string(),
                max_text: row.maximum.to_string(),
            })
        })
        .collect()
}

fn controls(
    window: &AppWindow,
    app: &pleochroma_mobile_core::app_state::AppState,
    shown: &[OptimizeRange],
) -> Result<RunDraft, String> {
    let model = window.global::<OptimizeModel>();
    let rows: Vec<OptimizeRange> = model.get_ranges().iter().collect();
    let ranges = typed_ranges(&rows, shown)?;
    let window_weight = model.get_window_weight();
    let extinction_weight = model.get_extinction_weight();
    let tilt_weight = model.get_tilt_weight();
    let budget = model.get_budget();
    let seed = model.get_seed();
    let form = RunForm {
        preset_index: optimize_view::preset_index_without_lively(
            usize::try_from(model.get_preset()).unwrap_or(0),
        ),
        weight_windowing: &window_weight,
        weight_extinction: &extinction_weight,
        weight_tilt_brilliance: &tilt_weight,
        yield_weight: optimization::custom_number(&model.get_yield_weight())?,
        tone: optimization::custom_number(&model.get_tone())?,
        weight_lively: 0.0,
        toggles: Toggles::NONE
            .with(Toggle::VaryAnchored, model.get_vary_anchored())
            .with(Toggle::KeepGirdle, model.get_keep_girdle())
            .with(Toggle::KeepLook, model.get_keep_look())
            .with(Toggle::Polish, model.get_polish()),
        budget_text: &budget,
        starts: usize::try_from(model.get_starts()).unwrap_or(1),
        seed_text: &seed,
        candidates: usize::try_from(model.get_candidates()).unwrap_or(1),
        ranges: &ranges,
    };
    let only = model.get_only_selected().then(|| {
        let mut tiers = app.session.multi_selected.clone();
        if tiers.is_empty() {
            tiers.extend(app.selected_tier);
        }
        tiers
    });
    optimize_view::read_run_form(&app.session.design, &form, only.as_ref())
}
fn current_fingerprint(
    window: &AppWindow,
    app: &pleochroma_mobile_core::app_state::AppState,
    shown: &[OptimizeRange],
) -> Result<InputFingerprint, String> {
    optimization::fingerprint(app, &controls(window, app, shown)?)
}
fn start(window: &AppWindow) {
    if !RELEASE_READY {
        return;
    }
    RUNTIME.with(|value| {
        let mut guard = value.borrow_mut();
        let Some(runtime) = guard.as_mut() else {
            return;
        };
        let job = {
            let mut app = runtime.shared.borrow_mut();
            controls(window, &app, &runtime.shown_ranges)
                .and_then(|draft| OptimizationJob::capture(&mut app, draft))
        };
        let job = match job {
            Ok(job) => job,
            Err(error) => {
                window.global::<OptimizeModel>().set_status(error.into());
                return;
            }
        };
        let identity = job.token.identity;
        runtime.active = Some(identity);
        runtime.result = None;
        runtime.selected = None;
        let model = window.global::<OptimizeModel>();
        model.set_running(true);
        model.set_can_apply(false);
        model.set_comparison("".into());
        model.set_status("Preparing the original geometry on the operation worker...".into());
        model.set_results(ModelRc::new(VecModel::from(
            Vec::<slint::SharedString>::new(),
        )));
        model.set_result_notes(ModelRc::new(VecModel::from(
            Vec::<slint::SharedString>::new(),
        )));
        let weak = window.as_weak();
        runtime.queue.submit(move || {
            let started = Instant::now();
            let last = Cell::new(None::<Instant>);
            let progress = |count, stage| {
                if last
                    .get()
                    .is_some_and(|time| time.elapsed() < Duration::from_millis(100))
                {
                    return;
                }
                last.set(Some(Instant::now()));
                let status = format!(
                    "{count} evaluations · {stage:?} · {:.1}s",
                    started.elapsed().as_secs_f32()
                );
                let _queued = weak.upgrade_in_event_loop(move |window| {
                    progress_message(&window, identity, status);
                });
            };
            let result = catch_unwind(AssertUnwindSafe(|| job.run(&progress)))
                .unwrap_or_else(|_| Err("Optimize stopped unexpectedly.".into()));
            let _queued =
                weak.upgrade_in_event_loop(move |window| finish(&window, identity, result));
        });
    });
}
fn progress_message(window: &AppWindow, identity: OperationIdentity, status: String) {
    RUNTIME.with(|value| {
        let guard = value.borrow();
        let Some(runtime) = guard.as_ref() else {
            return;
        };
        let mut app = runtime.shared.borrow_mut();
        let generation = app.session.current_generation();
        let Ok(inputs) = current_fingerprint(window, &app, &runtime.shown_ranges) else {
            return;
        };
        if app
            .operations
            .publish(identity, generation, inputs, OperationPhase::Running)
        {
            window.global::<OptimizeModel>().set_status(status.into());
        }
    });
}
fn finish(
    window: &AppWindow,
    identity: OperationIdentity,
    result: Result<OptimizationResult, String>,
) {
    RUNTIME.with(|value| {
        let mut guard = value.borrow_mut(); let Some(runtime) = guard.as_mut() else { return };
        if runtime.active != Some(identity) { return; }
        runtime.active = None;
        let model = window.global::<OptimizeModel>(); model.set_running(false); model.set_can_apply(false);
        let mut app = runtime.shared.borrow_mut(); let generation = app.session.current_generation();
        let inputs = match current_fingerprint(window, &app, &runtime.shown_ranges) {
            Ok(inputs) => inputs,
            Err(error) => { model.set_status(format!("Result discarded: {error}").into()); return; }
        };
        let partial = result.as_ref().is_ok_and(|result| result.partial);
        let accepted = if partial { app.operations.finish_partial(identity, generation, inputs) } else {
            app.operations.publish(identity, generation, inputs, OperationPhase::Running);
            let phase = match &result { Ok(_) => OperationPhase::Completed, Err(error) => OperationPhase::Failed(error.clone()) };
            app.operations.publish(identity, generation, inputs, phase)
        };
        // An old worker must not clear the running flag of a replacement operation.
        if !accepted { model.set_status("Result discarded: cancelled, interrupted or inputs changed.".into()); return; }
        match result {
            Ok(result) => {
                model.set_status(if partial { "Stopped; validated partial candidates are available.".into() } else { optimize_view::optimize_run_status(&result.result, &app.session.design, None).into() });
                let mut lines = optimize_view::candidate_lines(&result.result, &app.session.design);
                optimize_view::attach_look_badges(&mut lines, &result.result, &app.session.design);
                model.set_results(ModelRc::new(VecModel::from(lines.iter().map(|row| format!("{} · score {} · window {} · brilliance {} · extinction {} · yield {} · {}", row.rank, row.score, row.windowing, row.brilliance, row.extinction, row.yield_loss, row.tone).into()).collect::<Vec<slint::SharedString>>())));
                model.set_result_notes(ModelRc::new(VecModel::from(lines.iter().map(|row| look_note(row.look.as_ref()).into()).collect::<Vec<slint::SharedString>>())));
                runtime.result = Some(result);
            }, Err(error) => model.set_status(error.into()),
        }
    });
}
/// The note under a candidate row: whether the design's look survived, and the first change if not.
fn look_note(look: Option<&optimize_view::LookBadge>) -> String {
    match look {
        None => String::new(),
        Some(badge) if badge.kept => badge.label.clone(),
        Some(badge) => badge.tooltip.lines().next().map_or_else(
            || badge.label.clone(),
            |first| format!("{}: {first}", badge.label),
        ),
    }
}
pub fn push(window: &AppWindow, app: &pleochroma_mobile_core::app_state::AppState) {
    if matches!(
        app.operations.phase(),
        Some(OperationPhase::Stale | OperationPhase::Cancelling)
    ) {
        window.global::<OptimizeModel>().set_running(false);
        window.global::<OptimizeModel>().set_can_apply(false);
    }
}
pub fn shutdown() {
    RUNTIME.with(|value| drop(value.borrow_mut().take()));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown_row(tier: i32, minimum: &str, maximum: &str) -> OptimizeRange {
        OptimizeRange {
            tier,
            name: "P1".into(),
            minimum: minimum.into(),
            maximum: maximum.into(),
            locked: false,
        }
    }

    fn input(tier: usize, min_text: &str, max_text: &str) -> RangeInput {
        RangeInput {
            tier,
            min_text: min_text.to_owned(),
            max_text: max_text.to_owned(),
        }
    }

    #[test]
    fn the_ranges_say_why_there_are_none() {
        let row = RangeRow {
            tier: 0,
            name: "P1".to_owned(),
            angle_deg: -41.0,
            driven: false,
            keeps_target: false,
            min_deg: -46.0,
            max_deg: -36.0,
        };
        let reason = "The angle ranges need a solved design: x".to_owned();
        assert_eq!(ranges_note(&Err(reason.clone())), reason);
        assert_eq!(
            ranges_note(&Ok(Vec::new())),
            "No tier can change with these settings."
        );
        assert_eq!(ranges_note(&Ok(vec![row])), "");
    }

    #[test]
    fn an_answer_for_other_settings_is_dropped() {
        let key = RangesKey {
            generation: 4,
            vary_anchored: true,
        };
        let older = RangesKey {
            generation: 3,
            ..key
        };
        let switched = RangesKey {
            vary_anchored: false,
            ..key
        };
        assert!(wanted(Some(key), key));
        assert!(!wanted(Some(older), key));
        assert!(!wanted(Some(switched), key));
        assert!(!wanted(None, key));
    }

    #[test]
    fn only_a_range_the_cutter_changed_is_an_input_of_the_run() {
        let shown = [shown_row(0, "36", "46"), shown_row(5, "29.5", "39.5")];
        assert_eq!(typed_ranges(&shown, &shown), Ok(Vec::new()));
        let changed = [shown[0].clone(), shown_row(5, "29.5", "38")];
        assert_eq!(
            typed_ranges(&changed, &shown),
            Ok(vec![input(5, "29.5", "38")])
        );
        assert_eq!(typed_ranges(&[], &[]), Ok(Vec::new()));
        assert_eq!(
            typed_ranges(&shown, &[]),
            Ok(vec![input(0, "36", "46"), input(5, "29.5", "39.5")])
        );
        assert_eq!(
            typed_ranges(&[shown_row(-1, "36", "46")], &shown),
            Err("Invalid tier range".to_owned())
        );
    }
}
