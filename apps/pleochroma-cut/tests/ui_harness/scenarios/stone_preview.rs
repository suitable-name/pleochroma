//! What the stone shows while a trial is picked, and what the trial's card says about it.

use super::{
    Scenario, design_helpers::wait_until_solved, dialogs, editor::solved_template,
    existing_install, hdr_lighting::open_design, library::select_row,
};
use crate::support::{Ctx, app::pump, fixtures::template_designs, reach, settle_solid_view};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut::{
    EditorModel, LibraryModel, MainWindow, OptimizeModel, OptimizeRunState, PathsModel,
    SolidPreviewModel, SolverState, TrialsModel, VariantsModel, ViewportModel,
    gui::{harness_optimize_candidate_identity, harness_show_paths_result},
    harness_support,
};
use pleochroma_cut_core::{
    Design,
    native::{DesignExtras, design_to_string},
};
use slint::{
    ComponentHandle, LogicalPosition, Model,
    platform::{PointerEventButton, WindowEvent},
};
use std::{fs, time::Duration};

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "a_picked_trial_says_shown_only_while_it_is",
            seed: existing_install,
            run: a_picked_trial_says_shown_only_while_it_is,
        },
        Scenario {
            name: "a_trial_that_does_not_solve_stays_picked_and_is_not_called_shown",
            seed: existing_install,
            run: a_trial_that_does_not_solve_stays_picked_and_is_not_called_shown,
        },
        Scenario {
            name: "a_preview_keeps_the_stone_until_it_is_ended",
            seed: existing_install,
            run: a_preview_keeps_the_stone_until_it_is_ended,
        },
        Scenario {
            name: "a_candidate_that_does_not_solve_puts_the_design_back_and_says_why",
            seed: existing_install,
            run: a_candidate_that_does_not_solve_puts_the_design_back_and_says_why,
        },
        Scenario {
            name: "a_candidate_preview_whose_thread_is_refused_says_why",
            seed: existing_install,
            run: a_candidate_preview_whose_thread_is_refused_says_why,
        },
    ]
}

/// The History tab on its Trials view.
fn show_trials(ui: &MainWindow) {
    ui.global::<EditorModel>().set_inspector_tab(4);
    ui.global::<VariantsModel>().set_view(2);
    pump(400);
}

/// Keeps the design as a trial and waits until the list holds `count`.
fn keep(ctx: &mut Ctx<'_>, ui: &MainWindow, count: usize) -> bool {
    let trials = ui.global::<TrialsModel>();
    trials.invoke_keep_trial();
    ctx.wait_for("a trial is kept", Duration::from_secs(10), || {
        trials.get_rows().row_count() >= count
    })
}

fn wait_solved(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let editor = ui.global::<EditorModel>();
    pump(400);
    ctx.wait_for("the solve ends", Duration::from_secs(30), || {
        !editor.get_solve_running()
    });
}

fn set_view(ui: &MainWindow, mode: i32) {
    let solid = ui.global::<SolidPreviewModel>();
    solid.set_view_mode(mode);
    solid.invoke_view_mode_changed(mode);
    pump(400);
}

fn optimize(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    optimize_one_candidate(ctx, ui, Duration::from_secs(120))
}

/// Sets the options for a real, single-candidate search without starting it.
pub(super) fn configure_one_candidate(ui: &MainWindow) {
    let editor = ui.global::<EditorModel>();
    let model = ui.global::<OptimizeModel>();
    editor.set_optimize_budget_text("40".into());
    editor.set_optimize_seed_text("0".into());
    model.set_starts_text("1".into());
    model.set_candidates(1);
    editor.set_optimize_polish_enabled(false);
}

/// Runs a real search and selects the one current candidate a scenario needs.
pub(super) fn optimize_one_candidate(ctx: &mut Ctx<'_>, ui: &MainWindow, bound: Duration) -> bool {
    configure_one_candidate(ui);
    let editor = ui.global::<EditorModel>();
    let model = ui.global::<OptimizeModel>();
    editor.invoke_optimize(
        editor.get_optimize_weight_windowing(),
        editor.get_optimize_weight_extinction(),
        editor.get_optimize_weight_tilt_brilliance(),
        editor.get_optimize_weight_yield(),
        editor.get_optimize_weight_tone(),
    );
    if !ctx.expect(
        model.get_run_state() == OptimizeRunState::Running
            && editor.get_optimize_running()
            && model.get_candidate_rows().row_count() == 0,
        "optimize-started",
        format!("status: {}", editor.get_optimize_status()),
    ) {
        return false;
    }
    if !wait_for_optimize(ctx, ui, "the one-candidate Optimize run ends", bound) {
        return false;
    }
    let rows = model.get_candidate_rows();
    let candidate = harness_optimize_candidate_identity(0);
    if !ctx.expect(
        has_one_current_optimize_candidate(ui),
        "optimize-found-a-current-candidate",
        format!(
            "expected one certified current candidate, found {} rows with status {:?}",
            rows.row_count(),
            editor.get_optimize_status(),
        ),
    ) {
        return false;
    }
    if model.get_selected_candidate() != 0 {
        model.invoke_select_candidate(0);
    }
    ctx.expect(
        model.get_selected_candidate() == 0
            && !model.get_results_stale()
            && harness_optimize_candidate_identity(0) == candidate,
        "optimize-candidate-selected",
        format!(
            "expected selection 0 with the same certified current candidate, selected {}",
            model.get_selected_candidate(),
        ),
    )
}

/// Whether the real search published one usable candidate for the current design.
pub(super) fn has_one_current_optimize_candidate(ui: &MainWindow) -> bool {
    let model = ui.global::<OptimizeModel>();
    let rows = model.get_candidate_rows();
    model.get_run_state() == OptimizeRunState::Found
        && model.get_has_results()
        && !model.get_results_stale()
        && rows.row_count() == 1
        && rows.row_data(0).is_some()
        && harness_optimize_candidate_identity(0).is_some()
}

/// Waits for one report from the worker to reach the held delivery gate.
pub(super) fn wait_for_optimize_report(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    hold: &harness_support::DeliveryHold,
    phase: &str,
    bound: Duration,
) -> bool {
    if let Err(timeout) = reach(phase, bound, || hold.parked() == 1) {
        let editor = ui.global::<EditorModel>();
        let model = ui.global::<OptimizeModel>();
        let detail = format!(
            "{timeout}. Request {:?}, parked {}, state {:?}, progress {:.1}%, status {:?}",
            hold.request(),
            hold.parked(),
            model.get_run_state(),
            model.get_progress() * 100.0,
            editor.get_optimize_status(),
        );
        editor.invoke_optimize_cancel();
        return ctx.expect(false, "optimize-report-timeout", detail);
    }
    true
}

/// Waits for the named phase and reports its last live state before cancelling on timeout.
pub(super) fn wait_for_optimize(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    phase: &str,
    bound: Duration,
) -> bool {
    let editor = ui.global::<EditorModel>();
    if let Err(timeout) = reach(phase, bound, || !editor.get_optimize_running()) {
        let model = ui.global::<OptimizeModel>();
        let detail = format!(
            "{timeout}. Optimize state {:?}, progress {:.1}%, status {:?}",
            model.get_run_state(),
            model.get_progress() * 100.0,
            editor.get_optimize_status(),
        );
        editor.invoke_optimize_cancel();
        return ctx.expect(false, "optimize-timeout", detail);
    }
    true
}

fn a_picked_trial_says_shown_only_while_it_is(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    show_trials(&ui);
    if !keep(ctx, &ui, 1) {
        return;
    }
    let editor = ui.global::<EditorModel>();
    editor.invoke_nudge_angle(0, 0.5);
    wait_solved(ctx, &ui);
    if !keep(ctx, &ui, 2) {
        return;
    }
    let trials = ui.global::<TrialsModel>();
    trials.invoke_select(2);
    ctx.wait_for("the trial is on the stone", Duration::from_secs(30), || {
        trials.get_selected_preview() == "shown on the stone"
    });

    editor.invoke_select_tier_range(0);
    pump(400);
    ui.global::<SolidPreviewModel>()
        .invoke_facet_click(200.0, 200.0);
    pump(400);
    ctx.expect(
        trials.get_selected_preview() == "shown on the stone",
        "kept-through-clicks",
        format!("the card says {:?}", trials.get_selected_preview()),
    );
    let holder = harness_support::harness_stone_status(&ui).map(|(owner, _)| owner);
    ctx.expect(
        holder.as_deref() == Some("Trial 2"),
        "stone-holds-the-trial",
        format!("the stone holds {holder:?}"),
    );

    set_view(&ui, 1);
    ctx.expect(
        trials.get_selected_preview() == "shown in the Solid view and the Diagram",
        "other-view",
        format!("the card says {:?}", trials.get_selected_preview()),
    );
    set_view(&ui, 0);

    if !optimize(ctx, &ui) {
        return;
    }
    editor.invoke_optimize_preview_toggled(true);
    if !wait_holds(ctx, &ui, "Optimize candidate", "Shown") {
        return;
    }
    ctx.expect(
        trials.get_selected_preview().is_empty(),
        "candidate-replaces-the-trial",
        format!("the trial's card says {:?}", trials.get_selected_preview()),
    );
    ctx.expect(
        trials.get_selected() == 2,
        "still-picked",
        format!("selected is {}", trials.get_selected()),
    );

    editor.invoke_nudge_angle(0, 0.5);
    wait_solved(ctx, &ui);
    ctx.expect(
        trials.get_selected() == -1,
        "an-edit-clears-the-pick",
        format!("selected is {}", trials.get_selected()),
    );
}

/// Two trials, the second without the table, and the plane counts the stone has for the open
/// design and for trial 2.
struct Trials {
    design_planes: usize,
    trial_planes: usize,
}

/// Waits for the stone to be drawn and reads the plane counts.
fn settled_planes(ctx: &mut Ctx<'_>, ui: &MainWindow) -> Option<(usize, usize)> {
    let settled = settle_solid_view(ui);
    ctx.expect(settled.is_ok(), "stone-settles", format!("{settled:?}"));
    let counts = harness_support::harness_plane_counts();
    ctx.expect(counts.is_some(), "planes-on-screen", "no solid frame was drawn");
    counts
}

/// Keeps the design as trial 1 and the design without its table as trial 2, then undoes.
fn two_trials(ctx: &mut Ctx<'_>, ui: &MainWindow) -> Option<Trials> {
    show_trials(ui);
    let table = harness_support::editor_design()?
        .tiers
        .iter()
        .position(|tier| tier.angle_deg.abs() < 1e-9)
        .and_then(|at| i32::try_from(at).ok());
    if !ctx.expect(table.is_some(), "fixture", "the template has no table") || !keep(ctx, ui, 1) {
        return None;
    }
    let editor = ui.global::<EditorModel>();
    editor.set_selected_tier_index(table?);
    editor.invoke_remove_tier(table?);
    if editor.get_write_confirm_open() {
        editor.invoke_write_confirm_accept();
    }
    wait_solved(ctx, ui);
    let (trial_planes, _) = settled_planes(ctx, ui)?;
    if !keep(ctx, ui, 2) {
        return None;
    }
    editor.invoke_undo();
    wait_solved(ctx, ui);
    let (design_planes, _) = settled_planes(ctx, ui)?;
    ctx.expect(
        design_planes != trial_planes,
        "fixture-planes",
        format!("the design and trial 2 both have {design_planes} planes"),
    )
    .then_some(Trials {
        design_planes,
        trial_planes,
    })
}

/// The holder of the stone and its status, in words.
fn stone(ui: &MainWindow) -> Option<(String, String)> {
    harness_support::harness_stone_status(ui)
        .map(|(owner, status)| (owner, format!("{status:?}")))
}

/// Waits until `owner` holds the stone with `status`.
fn wait_holds(ctx: &mut Ctx<'_>, ui: &MainWindow, owner: &str, status: &str) -> bool {
    let what = format!("{owner} is {status} on the stone");
    ctx.wait_for(&what, Duration::from_secs(30), || {
        stone(ui).is_some_and(|(held, is)| held.starts_with(owner) && is == status)
    })
}

/// Records a finding unless trial 2 is still shown, with its own planes on the screen.
fn expect_trial(ctx: &mut Ctx<'_>, ui: &MainWindow, planes: usize, after: &str) {
    pump(500);
    let counts = settled_planes(ctx, ui);
    let held = stone(ui);
    ctx.expect(
        held == Some(("Trial 2".to_owned(), "Shown".to_owned()))
            && counts.is_some_and(|(shown, _)| shown == planes),
        "the-preview-stays",
        format!("after {after}: the stone reads {held:?}, planes {counts:?}, trial {planes}"),
    );
}

/// Drags over the picture, to the right and down.
fn orbit(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let picture = ctx
        .app
        .main_view()
        .root
        .query_descendants()
        .match_inherits("SolidViewportView")
        .find_first();
    let Some(picture) = picture else {
        ctx.expect(false, "viewport", "no viewport on screen");
        return;
    };
    let origin = picture.absolute_position();
    let size = picture.size();
    let from = LogicalPosition::new(origin.x + size.width / 2.0, origin.y + size.height / 2.0);
    let to = LogicalPosition::new(from.x + 60.0, from.y + 25.0);
    let window = ui.window();
    window.dispatch_event(WindowEvent::PointerMoved { position: from });
    window.dispatch_event(WindowEvent::PointerPressed {
        position: from,
        button: PointerEventButton::Left,
    });
    pump(50);
    window.dispatch_event(WindowEvent::PointerMoved { position: to });
    window.dispatch_event(WindowEvent::PointerReleased {
        position: to,
        button: PointerEventButton::Left,
    });
}

fn a_preview_keeps_the_stone_until_it_is_ended(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&template_designs()) {
        return;
    }
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    if !ctx.expect(
        dialogs::nudge_first_tier(&ui) && ui.global::<EditorModel>().get_is_dirty(),
        "unsaved-editor-design",
        "the tier nudge did not leave an unsaved design for the library hand-over",
    ) || !wait_until_solved(ctx) {
        return;
    }
    let Some(trials_kept) = two_trials(ctx, &ui) else {
        return;
    };
    let trials = ui.global::<TrialsModel>();
    trials.invoke_select(2);
    if !wait_holds(ctx, &ui, "Trial 2", "Shown") {
        return;
    }
    preview_stays(ctx, &ui, trials_kept.trial_planes);
    preview_and_views(ctx, &ui, &trials_kept);
    preview_ends(ctx, &ui, &trials_kept);
    ctx.check_health("a preview from start to end");
}

/// The camera, a tier row, Solve and the Cut slider leave the preview on the stone.
fn preview_stays(ctx: &mut Ctx<'_>, ui: &MainWindow, planes: usize) {
    let editor = ui.global::<EditorModel>();
    let solid = ui.global::<SolidPreviewModel>();
    let tiers = editor.get_tiers().row_count();
    orbit(ctx, ui);
    expect_trial(ctx, ui, planes, "an orbit");
    editor.invoke_select_tier_range(0);
    expect_trial(ctx, ui, planes, "a click on a tier row");
    editor.invoke_solve();
    wait_solved(ctx, ui);
    expect_trial(ctx, ui, planes, "Solve");
    ctx.expect(
        editor.get_tiers().row_count() == tiers && editor.get_solve_state() == SolverState::Solved,
        "the-table-is-the-designs",
        format!(
            "{} rows of {tiers}, solve state {:?}",
            editor.get_tiers().row_count(),
            editor.get_solve_state()
        ),
    );
    let finished = solid.get_tier_cutoff();
    solid.set_tier_cutoff(3);
    solid.invoke_tier_cutoff_changed();
    pump(500);
    ctx.expect(
        stone(ui) == Some(("Trial 2".to_owned(), "Shown".to_owned())),
        "cut-slider",
        format!("at step 3 the stone reads {:?}", stone(ui)),
    );
    solid.set_tier_cutoff(finished);
    solid.invoke_tier_cutoff_changed();
    expect_trial(ctx, ui, planes, "the Cut slider");
}

/// The Diagram keeps the preview, a traced view shows the design, and a press on a row
/// leaves the Diagram as it is and leaves a traced view.
fn preview_and_views(ctx: &mut Ctx<'_>, ui: &MainWindow, kept: &Trials) {
    let solid = ui.global::<SolidPreviewModel>();
    let trials = ui.global::<TrialsModel>();
    set_view(ui, 3);
    expect_trial(ctx, ui, kept.trial_planes, "the change to the Diagram");
    solid.set_diagram_enlarged_panel(0);
    solid.invoke_diagram_enlarged_panel_changed();
    expect_trial(ctx, ui, kept.trial_planes, "the enlarged Crown panel");
    solid.set_diagram_enlarged_panel(-1);
    solid.invoke_diagram_enlarged_panel_changed();
    expect_trial(ctx, ui, kept.trial_planes, "the three panels");

    set_view(ui, 1);
    let traced = harness_support::harness_plane_counts().map(|(_, traced)| traced);
    ctx.expect(
        stone(ui) == Some(("Trial 2".to_owned(), "OtherView".to_owned()))
            && traced == Some(kept.design_planes),
        "traced-shows-the-design",
        format!("the stone reads {:?}, traced planes {traced:?}", stone(ui)),
    );
    set_view(ui, 0);
    expect_trial(ctx, ui, kept.trial_planes, "the return to the Solid view");

    set_view(ui, 3);
    trials.invoke_select(1);
    wait_holds(ctx, ui, "Trial 1", "Shown");
    ctx.expect(
        solid.get_view_mode() == 3,
        "a-press-stays-in-the-diagram",
        format!("the view is {}", solid.get_view_mode()),
    );
    set_view(ui, 1);
    trials.invoke_select(2);
    wait_holds(ctx, ui, "Trial 2", "Shown");
    ctx.expect(
        solid.get_view_mode() == 0,
        "a-press-leaves-a-traced-view",
        format!("the view is {}", solid.get_view_mode()),
    );
}

/// A committed library row takes the picture from the shown trial without opening for editing.
fn library_ends_preview(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let library = ui.global::<LibraryModel>();
    let viewport = ui.global::<ViewportModel>();
    let editor = ui.global::<EditorModel>();
    let edited = harness_support::editor_design_dump();
    let bound = Duration::from_secs(30);
    if !ctx.expect(
        edited.is_some() && editor.get_is_dirty() && viewport.get_view_owner() == 1,
        "editor-before-library-preview",
        "an unsaved editor design must own the picture before the library pick",
    ) || !wait_holds(ctx, ui, "Trial 2", "Shown")
        || !ctx.wait_for("a seeded library design is listed", bound, || {
            library.get_diagram_list().row_count() > 0
        })
    {
        return false;
    }
    let Some((entry, _)) = select_row(ctx, 0) else {
        return ctx.expect(false, "library-row", "could not pick the listed library design");
    };
    let shown = ctx.wait_for("the picked library stone takes the picture", bound, || {
        library.get_selected_entry_id() == entry && library.get_detail_geometry_ready()
            && viewport.get_view_owner() == 2 && viewport.get_view_only_reason() == 1
            && harness_support::held_stone().is_some_and(|(row, _)| row == Some(i64::from(entry)))
    });
    ctx.expect(
        shown && stone(ui).is_none() && editor.get_is_dirty()
            && harness_support::editor_design_dump() == edited,
        "a-library-row-ends-the-preview",
        format!(
            "selected {}, owner {}, view-only reason {}, preview {:?}, unsaved {}",
            library.get_selected_entry_id(), viewport.get_view_owner(), viewport.get_view_only_reason(),
            stone(ui), editor.get_is_dirty(),
        ),
    )
}

/// A library row with a path preview over it, an edit and an Optimize candidate.
fn preview_ends(ctx: &mut Ctx<'_>, ui: &MainWindow, kept: &Trials) {
    let paths = ui.global::<PathsModel>();
    let trials = ui.global::<TrialsModel>();
    let viewport = ui.global::<ViewportModel>();
    let staged = harness_show_paths_result(ui, 2, false);
    pump(400);
    if !ctx.expect(staged, "paths-staged", "no staged result could be shown")
        || !library_ends_preview(ctx, ui)
    {
        return;
    }
    let solid = ui.global::<SolidPreviewModel>();
    let catalogue_frame = solid.get_frame_serial();
    let edited = harness_support::editor_design_dump();
    paths.invoke_preview(0);
    if !ctx.wait_for("the Path preview takes a current frame back from the library", Duration::from_secs(30), || {
        viewport.get_view_owner() == 1 && viewport.get_shows_editor_design()
            && viewport.get_view_only_reason() == 0
            && solid.get_frame_serial() != catalogue_frame
            && stone(ui).is_some_and(|(owner, state)| owner.starts_with("Path ") && state == "Shown")
    }) || !ctx.expect(
        edited.is_some() && harness_support::editor_design_dump() == edited,
        "a-preview-takes-the-picture-back",
        format!("view_owner {}, preview {:?}", viewport.get_view_owner(), stone(ui)),
    ) {
        return;
    }
    paths.invoke_preview(0);
    pump(500);
    let counts = settled_planes(ctx, ui);
    ctx.expect(
        stone(ui).is_none() && counts.is_some_and(|(shown, _)| shown == kept.design_planes),
        "ending-shows-the-design",
        format!("the stone reads {:?}, planes {counts:?}", stone(ui)),
    );

    let editor = ui.global::<EditorModel>();
    trials.invoke_select(1);
    trials.invoke_select(2);
    if !wait_holds(ctx, ui, "Trial 2", "Shown") {
        return;
    }
    editor.invoke_nudge_angle(0, 0.5);
    wait_solved(ctx, ui);
    ctx.expect(
        stone(ui).is_none(),
        "an-edit-ends-the-preview",
        format!("the stone reads {:?}", stone(ui)),
    );

    trials.invoke_select(2);
    if !wait_holds(ctx, ui, "Trial 2", "Shown") || !optimize(ctx, ui) {
        return;
    }
    if !ctx.expect(
        stone(ui).is_some_and(|(owner, status)| owner == "Trial 2" && status == "Shown"),
        "optimize-leaves-the-trial-on-the-stone",
        format!("the stone reads {:?}", stone(ui)),
    ) {
        return;
    }
    editor.invoke_optimize_preview_toggled(true);
    if !wait_holds(ctx, ui, "Optimize candidate", "Shown") {
        return;
    }
    ctx.expect(
        trials.get_selected_preview().is_empty()
            && ui.global::<OptimizeModel>().get_previewing(),
        "the-candidate-takes-the-stone",
        format!("the trial's card says {:?}", trials.get_selected_preview()),
    );
}

const CROWN_ANCHOR_ERROR: &str = "Trial 2 cannot be shown. Crown has no anchor: set one of its \
tiers to Center Point, or give one a depth or a girdle thickness.";
const PREVIEW_PLAN_ERROR: &str = "Trial 2 cannot be shown. The preview of the candidate could \
not be drawn: the worker thread could not be created (refused by the UI harness).";
const PREVIEW_SOLVE_ERROR: &str = "The preview of the candidate could not be drawn: the worker \
thread could not be created (refused by the UI harness).";

/// Checks the exact problem before the harness dismisses its matching card.
fn expect_preview_failure(ctx: &mut Ctx<'_>, mark: usize, sentence: &str) {
    let is_expected = |message: &harness_support::LoggedMessage| {
        message.window == "MainWindow" && message.kind == "error" && message.text == sentence
    };
    let timeout = Duration::from_secs(30);
    if !ctx.wait_for("the exact preview failure is told", timeout, || {
        harness_support::messages_since(mark).iter().any(is_expected)
    }) {
        return;
    }
    pump(400);
    let problems: Vec<_> = harness_support::messages_since(mark)
        .into_iter()
        .filter(|message| matches!(message.kind.as_str(), "error" | "warning"))
        .collect();
    if ctx.expect(
        matches!(problems.as_slice(), [problem] if is_expected(problem)),
        "one-reason",
        format!("expected {sentence:?} once, received {problems:?}"),
    ) {
        ctx.expect_message_within(mark, "error", sentence, timeout);
    }
}

fn a_candidate_that_does_not_solve_puts_the_design_back_and_says_why(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let Some(kept) = two_trials(ctx, &ui) else {
        return;
    };
    let trials = ui.global::<TrialsModel>();
    // The first preview of the window: it starts the planner. A failure over a shown trial is
    // `fails_over_a_shown_trial`.
    let fault = harness_support::refuse_next_thread("preview-plan");
    let mark = harness_support::message_mark();
    trials.invoke_select(2);
    expect_preview_failure(ctx, mark, PREVIEW_PLAN_ERROR);
    ctx.expect(fault.reached(), "plan-refused", "the refusal was not reached");
    let counts = settled_planes(ctx, &ui);
    ctx.expect(
        stone(&ui).is_none() && counts.is_some_and(|(shown, _)| shown == kept.design_planes),
        "the-design-is-back",
        format!("the stone reads {:?}, planes {counts:?}", stone(&ui)),
    );
    // The row stays picked: one press clears the pick, the next asks again.
    trials.invoke_select(2);
    trials.invoke_select(2);
    wait_holds(ctx, &ui, "Trial 2", "Shown");
    ctx.check_health("a refused preview plan");
}

/// The thread that would solve the window's first candidate preview is refused: the reason is
/// told once and the open design stays on the stone.
fn a_candidate_preview_whose_thread_is_refused_says_why(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let Some((design_planes, _)) = settled_planes(ctx, &ui) else {
        return;
    };
    if !optimize(ctx, &ui) {
        return;
    }
    let fault = harness_support::refuse_next_thread("editor-solve");
    let mark = harness_support::message_mark();
    ui.global::<EditorModel>()
        .invoke_optimize_preview_toggled(true);
    expect_preview_failure(ctx, mark, PREVIEW_SOLVE_ERROR);
    ctx.expect(fault.reached(), "solve-refused", "the refusal was not reached");
    let counts = settled_planes(ctx, &ui);
    ctx.expect(
        stone(&ui).is_none() && counts.is_some_and(|(shown, _)| shown == design_planes),
        "the-design-is-back",
        format!("the stone reads {:?}, planes {counts:?}", stone(&ui)),
    );
    ctx.check_health("a refused candidate preview");
}

/// `design` with its first crown tier as the only anchored crown tier, and that tier's place.
/// Without that tier the crown has no anchor, so the design does not solve.
fn one_crown_anchor(mut design: Design) -> Option<(Design, usize)> {
    let mut crown = design
        .tiers
        .iter_mut()
        .enumerate()
        .filter(|(_, tier)| tier.angle_deg.is_sign_positive() && tier.angle_deg < 89.0);
    let anchor = crown.next()?.0;
    let mut others = 0_usize;
    for (_, tier) in crown {
        tier.constraint = MeetConstraint::MeetExisting;
        others += 1;
    }
    (others > 0).then_some((design, anchor))
}

/// Picks trial 2, which does not solve, while trial 1 (the open design) is on the stone: the
/// reason is told and the open design comes back.
fn fails_over_a_shown_trial(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let trials = ui.global::<TrialsModel>();
    let design_planes = settled_planes(ctx, ui).map(|(shown, _)| shown);
    trials.invoke_select(1);
    if !wait_holds(ctx, ui, "Trial 1", "Shown") {
        return;
    }
    let mark = harness_support::message_mark();
    trials.invoke_select(2);
    expect_preview_failure(ctx, mark, CROWN_ANCHOR_ERROR);
    let counts = settled_planes(ctx, ui);
    ctx.expect(
        stone(ui).is_none() && counts.map(|(shown, _)| shown) == design_planes,
        "the-design-is-back",
        format!("the stone reads {:?}, planes {counts:?}", stone(ui)),
    );
}

fn a_trial_that_does_not_solve_stays_picked_and_is_not_called_shown(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let Some((fixture, anchor)) = harness_support::editor_design().and_then(one_crown_anchor)
    else {
        ctx.expect(false, "fixture", "the template has no two crown tiers");
        return;
    };
    let Ok(anchor) = i32::try_from(anchor) else {
        return;
    };
    let path = ctx.scratch_file("one-crown-anchor.psdd");
    let written = design_to_string(&fixture, None, &DesignExtras::default())
        .map_err(|error| error.to_string())
        .and_then(|text| fs::write(&path, text).map_err(|error| error.to_string()));
    if !ctx.expect(
        written.is_ok(),
        "fixture-file",
        format!("the design file was not written: {written:?}"),
    ) || !open_design(ctx, &ui, &path)
    {
        return;
    }
    wait_solved(ctx, &ui);
    show_trials(&ui);
    if !keep(ctx, &ui, 1) {
        return;
    }
    let editor = ui.global::<EditorModel>();
    editor.set_selected_tier_index(anchor);
    editor.invoke_remove_tier(anchor);
    if editor.get_write_confirm_open() {
        editor.invoke_write_confirm_accept();
    }
    wait_solved(ctx, &ui);
    let unsolvable = harness_support::editor_design_dump();
    if !keep(ctx, &ui, 2) {
        return;
    }
    editor.invoke_undo();
    wait_solved(ctx, &ui);

    let trials = ui.global::<TrialsModel>();
    let mark = harness_support::message_mark();
    trials.invoke_select(2);
    expect_preview_failure(ctx, mark, CROWN_ANCHOR_ERROR);
    ctx.expect(
        trials.get_selected() == 2 && trials.get_selected_preview().is_empty(),
        "picked-and-silent",
        format!(
            "selected {}, card {:?}",
            trials.get_selected(),
            trials.get_selected_preview()
        ),
    );
    // No preview holds the stone, so it shows the open design.
    ctx.expect(
        harness_support::harness_stone_status(&ui).is_none(),
        "open-design-on-the-stone",
        "a preview still holds the stone after its solve failed",
    );
    fails_over_a_shown_trial(ctx, &ui);
    trials.invoke_restore();
    wait_solved(ctx, &ui);
    ctx.expect(
        harness_support::editor_design_dump() == unsolvable,
        "restored",
        "Restore did not bring trial 2 back",
    );
}
