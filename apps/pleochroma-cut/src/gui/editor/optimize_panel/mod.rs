//! The Inspector's Optimize tab: the objective preset, what may change, the angle ranges,
//! and the ranked candidates with their selection.
//!
//! The pure rules (defaults, clamping, row text, applying a candidate) live in
//! `pleochroma_editor::optimize_view`. This module is the glue to `ui/models/optimize.slint`.
//!
//! - [`setup_optimize_panel`] registers the tab's callbacks (preset, "Vary anchored tiers",
//!   the ranges table, picking a candidate).
//! - [`refresh`] runs with every panel refresh (a hook in
//!   `view::panel_stale::refresh_optimize_availability`): it applies the "Vary anchored
//!   tiers" default, the availability and hint, the ranges table and the time estimate.
//! - [`draft_from_ui`] reads the tab into a run for `callbacks::solve_actions::optimize_run`;
//!   the worker completes it, so a click solves nothing.
//! - [`show_run`] shows a finished run: the candidate rows, the first candidate picked.
//! - [`apply_pending`] applies the picked candidate (angles and masts, relations folded in)
//!   for `callbacks::solve_actions::optimize_outcome`.
//! - `pattern_job` measures the pattern figures behind the result's pattern rows off the UI
//!   thread; the "Explore Paths" offer and the note under those rows are set here.
//!
//! Picking a candidate makes it the pending Optimize outcome (`EditorState::pending_optimize`),
//! which the Preview toggle, the compare window and Apply read. They find the candidate's masts
//! through [`candidate_for_outcome`].

mod pattern_job;
pub(super) use pattern_job::stop_for_close as stop_pattern_for_close;
mod range_edit;
mod result_state;
mod results;
mod rows;
mod simple_mode;
mod space;
mod state;
mod view_switch;

pub(in crate::gui::editor) use result_state::push_result_state;
pub(in crate::gui::editor) use space::refusal_before_solve;
use space::{
    cached_solve, scoped_availability, search_space, set_estimate, sync_ranges, with_cached_masts,
};
#[cfg(test)]
use space::{SPACE_BUILDS, listed_range_rows, movable_in, panel_options, usable_rate};
#[cfg(test)]
use state::SearchSpace;
#[cfg(test)]
use pleochroma_editor::optimize_view::optimize_availability;
pub(in crate::gui::editor) use results::{
    FinishedRun, apply_pending, clear_results, picked_place, show_run,
};
use results::{
    clear_results_ui, invalidate_inline_comparison, refresh_pattern_rows, select_candidate,
};
#[cfg(test)]
pub(in crate::gui::editor) use state::StoredRun;
pub(in crate::gui::editor) use state::{candidate_for_outcome, with_panel};

use super::{
    auto_solve,
    state::EditorState,
    stone_preview,
    view::{clear_explore_paths_offer, setup_explore_paths_offer, show_pattern_rows_note},
};
use crate::{
    CompareModel, EditorModel, MainWindow, OptimizeModel, OptimizeRunState,
    bridge::render_thread::RenderContext,
    gui::tutorial_events::{raise, raise_weak},
};
use pleochroma::{geometry::meet_solver::SolvedTier, optics::materials::GemMaterial};
use pleochroma_cut_core::{Design, optimize::LIVELY_PATTERN_WEIGHT_START};
use pleochroma_editor::{
    guide::solving_events::{OPTIMIZE_PRESET_CHOSEN, OPTIMIZE_RANGES_OPENED},
    material_lookup::design_stone_material,
    optimize_view::{
        DEFAULT_BUDGET, DEFAULT_CANDIDATES, LIVELY_PRESET_INDEX, MAX_YIELD_WEIGHT, RangeInput,
        RunDraft, RunEnding, RunForm, Toggle, Toggles, default_vary_anchored, parse_budget,
        parse_starts, preset_description, preset_hints, preset_labels, read_run_form,
        selected_scope, signed_tone, tone_scale_note, weights_for_preset,
    },
    stone_preview::PreviewOwner,
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel, Weak};
use state::{ToneNote, kept_tone};
use glam::DVec3;
use std::{
    cell::RefCell,
    collections::BTreeMap,
    rc::Rc,
    sync::atomic::Ordering,
};

/// The stone's preview changed: the Preview box says whether a candidate holds the stone.
pub(in crate::gui::editor) fn preview_changed(ui: &MainWindow) {
    let held = matches!(
        stone_preview::current(ui),
        Some((PreviewOwner::OptimizeCandidate, _))
    );
    ui.global::<OptimizeModel>().set_previewing(held);
}

/// Where the hinges of the anchored tiers come from.
#[derive(Clone, Copy)]
pub(in crate::gui::editor) enum Hinges<'a> {
    /// No solve is at hand.
    Unknown,
    /// Measure them from these masts.
    Solve(&'a [SolvedTier]),
    /// Already measured by the worker.
    Measured(&'a BTreeMap<usize, DVec3>),
}

/// The weight boxes and yield slider as the Optimize tab's button hands them over.
#[derive(Clone, Copy)]
pub(in crate::gui::editor) struct WeightBoxes<'a> {
    pub windowing: &'a str,
    pub extinction: &'a str,
    pub tilt_brilliance: &'a str,
    pub yield_weight: f32,
    /// The signed tone slider: negative lighter, positive deeper, `0` off.
    pub tone: f32,
}

/// The one writer of the status line of Optimize: its state, its sentence and the problem flag.
pub(in crate::gui::editor) fn set_run_status(
    ui: &MainWindow,
    state: OptimizeRunState,
    text: &str,
) {
    ui.global::<OptimizeModel>().set_run_state(state);
    let editor = ui.global::<EditorModel>();
    editor.set_optimize_status(text.into());
    editor.set_optimize_status_is_problem(is_problem(state));
}

/// Whether the status strip and the Details window mark the line as a problem.
const fn is_problem(state: OptimizeRunState) -> bool {
    matches!(state, OptimizeRunState::NoGain | OptimizeRunState::Failed)
}

/// The state of a search that landed.
#[must_use]
pub(in crate::gui::editor) const fn state_of(ending: RunEnding) -> OptimizeRunState {
    match ending {
        RunEnding::Found => OptimizeRunState::Found,
        RunEnding::NoGain => OptimizeRunState::NoGain,
        RunEnding::Nothing => OptimizeRunState::Nothing,
        RunEnding::Stopped => OptimizeRunState::Stopped,
    }
}

/// Registers the Optimize tab's callbacks and fills its static texts. Called once from
/// `setup_editor_callbacks`.
pub(in crate::gui::editor) fn setup_optimize_panel(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
) {
    let model = ui.global::<OptimizeModel>();
    setup_simple_mode(&model);
    model.set_max_yield_weight(MAX_YIELD_WEIGHT);
    setup_explore_paths_offer(ui);
    view_switch::register_show_view(ui);
    model.set_preset_description(
        preset_description(usize::try_from(model.get_preset_index()).unwrap_or(0)).into(),
    );

    model.on_preset_changed({
        let ui_weak = ui.as_weak();
        let state = Rc::clone(state);
        move |index| {
            if let Some(ui) = ui_weak.upgrade() {
                on_preset_changed(&ui, index);
                // The tone note and its visibility follow the preset.
                refresh_from_callback(&ui_weak, &state, false);
            }
        }
    });
    model.on_vary_toggled({
        let ui_weak = ui.as_weak();
        let state = Rc::clone(state);
        move || {
            // From here on the tick is the cutter's own, not the default rule's.
            with_panel(|panel| panel.vary_touched = true);
            refresh_from_callback(&ui_weak, &state, true);
        }
    });
    model.on_ranges_toggled({
        let ui_weak = ui.as_weak();
        let state = Rc::clone(state);
        move |open| {
            if open {
                raise_weak(&ui_weak, OPTIMIZE_RANGES_OPENED);
            }
            refresh_from_callback(&ui_weak, &state, true);
        }
    });
    model.on_settings_edited({
        let ui_weak = ui.as_weak();
        let state = Rc::clone(state);
        move || refresh_from_callback(&ui_weak, &state, false)
    });
    model.on_range_edited({
        let ui_weak = ui.as_weak();
        move |tier, min_text, max_text| {
            range_edit::on_range_edited(&ui_weak, tier, &min_text, &max_text);
        }
    });
    model.on_reset_ranges({
        let ui_weak = ui.as_weak();
        let state = Rc::clone(state);
        move || {
            with_panel(|panel| {
                if let Some(table) = panel.ranges.as_mut() {
                    table.clear();
                }
            });
            refresh_from_callback(&ui_weak, &state, true);
        }
    });
    model.on_select_candidate({
        let ui_weak = ui.as_weak();
        let state = Rc::clone(state);
        move |index| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            // A pick during a call that holds the editor state (a refresh in progress) is
            // dropped; the cutter clicks again.
            let updated = state.try_borrow().is_ok_and(|st| {
                select_candidate(&ui, &st, index);
                true
            });
            // Open only after releasing the editor borrow: comparison reads the source
            // and the exact newly selected candidate itself.
            if updated && ui.global::<CompareModel>().get_optimizer_inline_open() {
                if ui.global::<EditorModel>().get_optimize_can_apply() {
                    ui.global::<CompareModel>().invoke_open_optimize();
                } else {
                    ui.global::<CompareModel>().invoke_close();
                }
            }
        }
    });
}

/// Fills the preset lists (the Simple interface omits "Custom") and wires
/// `OptimizeModel.settings_in_use`, which says whether a setting the Simple interface hides is
/// away from its default (see [`simple_mode`]).
fn setup_simple_mode(model: &OptimizeModel<'_>) {
    let labels = preset_labels();
    model.set_simple_preset_labels(ModelRc::new(VecModel::from(
        simple_mode::simple_labels(&labels)
            .into_iter()
            .map(SharedString::from)
            .collect::<Vec<_>>(),
    )));
    model.set_preset_labels(ModelRc::new(VecModel::from(
        labels
            .into_iter()
            .map(SharedString::from)
            .collect::<Vec<_>>(),
    )));
    model.set_preset_hints(ModelRc::new(VecModel::from(
        preset_hints()
            .into_iter()
            .map(SharedString::from)
            .collect::<Vec<_>>(),
    )));
    model.on_settings_in_use(
        |vary,
         vary_default,
         keep_girdle,
         ranges_customised,
         budget,
         seed,
         candidates,
         polish,
         only_selected,
         starts| {
            simple_mode::settings_in_use(&simple_mode::HiddenSettings {
                vary_anchored: simple_mode::Tick {
                    on: vary,
                    default_on: vary_default,
                },
                keep_girdle: simple_mode::Tick {
                    on: keep_girdle,
                    default_on: true,
                },
                polish: simple_mode::Tick {
                    on: polish,
                    default_on: true,
                },
                only_selected: simple_mode::Tick {
                    on: only_selected,
                    default_on: false,
                },
                ranges_customised,
                budget_text: &budget,
                seed_text: &seed,
                candidates,
                // A starts box that cannot be read counts as away from the default.
                starts: parse_starts(&starts)
                    .ok()
                    .and_then(|n| i32::try_from(n).ok())
                    .unwrap_or(-1),
            })
        },
    );
}

/// The preset combo changed: show what the preset favours, and copy its weights into the
/// weight boxes so "Custom" starts from them.
///
/// The Lively slider follows too: "Lively" shows the pattern term's start weight, a preset shows
/// 0, so a Custom picked next starts from the aim the cutter came from.
fn on_preset_changed(ui: &MainWindow, index: i32) {
    let index = usize::try_from(index).unwrap_or(0);
    ui.global::<OptimizeModel>()
        .set_preset_description(preset_description(index).into());
    if let Some(weights) = weights_for_preset(index) {
        let editor = ui.global::<EditorModel>();
        editor.set_optimize_weight_lively(if index == LIVELY_PRESET_INDEX {
            LIVELY_PATTERN_WEIGHT_START
        } else {
            0.0
        });
        editor.set_optimize_weight_windowing(weights.windowing.to_string().into());
        editor.set_optimize_weight_extinction(weights.extinction.to_string().into());
        editor.set_optimize_weight_tilt_brilliance(weights.tilt_brilliance.to_string().into());
        editor.set_optimize_weight_yield(weights.yield_weight);
        editor.set_optimize_weight_tone(signed_tone(&weights));
    }
    raise(ui, OPTIMIZE_PRESET_CHOSEN);
}

/// [`refresh_with`] for a Slint callback, which has no `EditorState` in hand. Skipped when
/// the state is borrowed (a refresh is already running and will do the same work).
fn refresh_from_callback(
    ui_weak: &Weak<MainWindow>,
    state: &Rc<RefCell<EditorState>>,
    rebuild_ranges: bool,
) {
    let Some(ui) = ui_weak.upgrade() else {
        return;
    };
    if let Ok(st) = state.try_borrow() {
        let solved = if kept_space_serves(&ui, &st) {
            None
        } else {
            cached_solve(&st)
        };
        let hinges = solved.as_deref().map_or(Hinges::Unknown, Hinges::Solve);
        refresh_with(&ui, &st, hinges, rebuild_ranges);
    }
}

/// Whether the kept search space already answers for the open design, its tick and the solve
/// that is cached, so no masts have to be copied.
fn kept_space_serves(ui: &MainWindow, state: &EditorState) -> bool {
    let vary = ui.global::<OptimizeModel>().get_vary_anchored();
    let design = state.current_design_id();
    let epoch = state.design_epoch.load(Ordering::Relaxed);
    let solve_at_hand = with_cached_masts(state, |_| ()).is_some();
    with_panel(|panel| {
        panel.epoch == Some(epoch)
            && panel
                .space
                .as_ref()
                .is_some_and(|space| space.serves(&design, vary, solve_at_hand))
    })
}

/// Brings the tab up to date with `state`: the panel's own memory follows the design, the
/// "Vary anchored tiers" default applies, and availability, the ranges table, the time
/// estimate and the stale flag are redone. Called with every panel refresh.
pub(in crate::gui::editor) fn refresh(ui: &MainWindow, state: &EditorState, hinges: Hinges<'_>) {
    refresh_with(ui, state, hinges, false);
}

/// [`refresh`], optionally rebuilding the ranges table's rows from what the cutter typed
/// (the table was just opened, or reset). `hinges` says where the hinges of the anchored tiers
/// come from, when the kept search space does not already hold them.
fn refresh_with(
    ui: &MainWindow,
    state: &EditorState,
    hinges: Hinges<'_>,
    rebuild_ranges: bool,
) {
    let model = ui.global::<OptimizeModel>();
    let epoch = state.design_epoch.load(Ordering::Relaxed);
    let new_design = with_panel(|panel| {
        let changed = panel.epoch != Some(epoch);
        if changed {
            panel.reset_for_new_design(epoch);
        }
        changed
    });
    if new_design {
        clear_results_ui(ui);
    }
    let wanted = default_vary_anchored(&state.design);
    model.set_vary_default(wanted);
    if !with_panel(|panel| panel.vary_touched) && model.get_vary_anchored() != wanted {
        model.set_vary_anchored(wanted);
    }
    model.set_ranges_customised(with_panel(|panel| {
        panel
            .ranges
            .as_ref()
            .is_some_and(|table| simple_mode::ranges_customised(&table.inputs_for(&state.design)))
    }));
    let vary = model.get_vary_anchored();
    let editor = ui.global::<EditorModel>();
    let budget = parse_budget(&editor.get_optimize_budget_text()).unwrap_or(DEFAULT_BUDGET);
    let space = search_space(state, vary, hinges);
    let scope = selected_scope(editor.get_optimize_only_selected(), &state.multi_selected);
    let (available, hint) = scoped_availability(&state.design, budget, &space, scope.as_ref());
    editor.set_optimize_available(available);
    editor.set_optimize_hint(hint.into());
    sync_ranges(ui, &state.design, &space, rebuild_ranges);
    set_estimate(ui, &state.design, &space, scope.as_ref());
    let results_outdated = push_result_state(ui, state);
    if results_outdated {
        invalidate_inline_comparison(ui);
        // The rows already on show go with the next pick, as the other rows do.
        clear_explore_paths_offer(ui);
        show_pattern_rows_note(ui, false);
        pattern_job::reset();
    }
    refresh_tone(ui, state);
}

/// The Tone note and its visibility: shown when a tone preset is chosen or the Custom Tone
/// slider is away from zero.
///
/// The note is rated under the grading tray, as a run is. The material is resolved against the
/// window's list of custom materials. Its color pattern is applied, so a zoned stone's note
/// says the objective rates its base color only (see [`tone_note_for`]).
fn refresh_tone(ui: &MainWindow, state: &EditorState) {
    let model = ui.global::<OptimizeModel>();
    let editor = ui.global::<EditorModel>();
    let preset = usize::try_from(model.get_preset_index()).unwrap_or(0);
    let active = weights_for_preset(preset).is_some_and(|weights| signed_tone(&weights) != 0.0)
        || editor.get_optimize_weight_tone().abs() > 0.05;
    // `tone_active` is what shows the note, so it stays on for a zoned stone: the note is the
    // place that says why the objective is unreliable there.
    model.set_tone_active(active);
    model.set_tone_note(tone_note(state, active).into());
}

/// The note for the open design, the kept one while the design and the list are the same.
/// Nothing is resolved while the objective is off, or before the window has its render context.
fn tone_note(state: &EditorState, active: bool) -> String {
    if !active {
        return String::new();
    }
    let Some(ctx) = auto_solve::render_ctx() else {
        return String::new();
    };
    let custom = RenderContext::custom_catalog(&ctx);
    let design = state.current_design_id();
    if let Some(text) = with_panel(|panel| kept_tone(panel.tone.as_ref(), &design, &custom)) {
        return text;
    }
    let text = tone_note_for(&state.design, &custom, true);
    with_panel(|panel| {
        panel.tone = Some(ToneNote {
            design,
            custom,
            text: text.clone(),
        });
    });
    text
}

/// The note under the Tone slider for `design` against the custom materials `custom`: empty
/// while the objective is off.
///
/// The material is the design's own, color pattern included (at the girdle width, 7 mm when
/// none is set), so [`tone_scale_note`] can tell a zoned stone from a plain one.
fn tone_note_for(design: &Design, custom: &[GemMaterial], active: bool) -> String {
    if !active {
        return String::new();
    }
    let width_mm = design
        .girdle_diameter_mm
        .filter(|mm| *mm > 0.0 && mm.is_finite())
        .unwrap_or(7.0);
    // An unusable material is refused with the editor's sentence, never replaced by another
    // (the run refuses it the same way).
    match design_stone_material(design, custom) {
        Ok(stone) => tone_scale_note(design, &stone.rendered(width_mm)),
        Err(problem) => problem.sentence(),
    }
}

/// The tab read into a draft of the run, for the open design and the selection. Nothing is
/// solved: the worker completes the draft with its one solve.
///
/// # Errors
///
/// A message naming the field that cannot be read (a weight, the budget, the seed or an
/// angle range), for a toast.
pub(in crate::gui::editor) fn draft_from_ui(
    ui: &MainWindow,
    state: &EditorState,
    boxes: WeightBoxes<'_>,
) -> Result<RunDraft, String> {
    let design = &state.design;
    let model = ui.global::<OptimizeModel>();
    let editor = ui.global::<EditorModel>();
    let vary = model.get_vary_anchored();
    // The typed ranges count only for the tiers they were typed for, found by identity in
    // THIS design.
    let typed: Vec<RangeInput> = with_panel(|panel| {
        panel
            .ranges
            .as_ref()
            .map_or_default(|table| table.inputs_for(design))
    });
    let budget_text = editor.get_optimize_budget_text();
    let seed_text = editor.get_optimize_seed_text();
    let starts = parse_starts(&model.get_starts_text())?;
    let form = RunForm {
        preset_index: usize::try_from(model.get_preset_index()).unwrap_or(0),
        weight_windowing: boxes.windowing,
        weight_extinction: boxes.extinction,
        weight_tilt_brilliance: boxes.tilt_brilliance,
        yield_weight: boxes.yield_weight,
        tone: boxes.tone,
        weight_lively: editor.get_optimize_weight_lively(),
        toggles: Toggles::NONE
            .with(Toggle::VaryAnchored, vary)
            .with(Toggle::KeepGirdle, model.get_keep_girdle())
            .with(Toggle::KeepLook, model.get_keep_look())
            .with(Toggle::Polish, editor.get_optimize_polish_enabled()),
        budget_text: &budget_text,
        starts,
        seed_text: &seed_text,
        candidates: usize::try_from(model.get_candidates()).unwrap_or(DEFAULT_CANDIDATES),
        ranges: &typed,
    };
    // Every optimization rates under the same conditions: the grading tray, as Retarget does,
    // whatever lighting the viewport shows.
    let scope = selected_scope(editor.get_optimize_only_selected(), &state.multi_selected);
    read_run_form(design, &form, scope.as_ref())
}

#[cfg(test)]
pub(in crate::gui::editor) mod tests;
