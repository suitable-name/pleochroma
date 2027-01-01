//! Scenarios: tutorials finished end to end.
//!
//! * `tutorial:<id>` -- a built-in tutorial is started through the browser's own callback
//!   (`TutorialsModel.start`), every step is completed by its goal (see `drive`), and the
//!   guide closes, is recorded as done in the browser and leaves no error toast, panic or file
//!   dialog behind. By default five are chosen per run by a seeded shuffle (the Welcome tour and
//!   the worked example are always among them); `PLEOCHROMA_HARNESS_TUTORIALS=all` runs every one.
//! * `build:<design>` -- up to five library designs are turned into a "Build this design"
//!   lesson (`BuildDesignModel.start_selected`) and the lesson is finished the same way; the
//!   built design must match the original (tier rows, closed solid). Designs come from the
//!   fixture library, or from a copy of the database `PLEOCHROMA_HARNESS_LIBRARY` names.
//!
//! Environment: `PLEOCHROMA_HARNESS_SEED` (any text; default fixed),
//! `PLEOCHROMA_HARNESS_TUTORIALS` (`all`), `PLEOCHROMA_HARNESS_TUTORIAL_COUNT` (default 5),
//! `PLEOCHROMA_HARNESS_EXCLUDE` (comma-separated tutorial ids left out, also the two
//! always-included ones), `PLEOCHROMA_HARNESS_LIBRARY` (path of a `facet_diagrams.sqlite`),
//! `PLEOCHROMA_HARNESS_BUILD_COUNT` (default 5).
//!
//! One scenario per tutorial and per design (a fresh app each), so one failure hides no other.

use super::{Piece, Scenario, existing_install, first_run};
use crate::support::{Ctx, app::pump, library_designs, wait_real};
use pleochroma_cut::{
    EditorModel, MainWindow, TutorialsModel,
    harness_effects::{
        judges::lesson_walk::lesson_names,
        steps::{StepKey, StepProblem, completion_note, lesson_manifest, strict_problems},
    },
};
use pleochroma_editor::{
    guide::{
        Goal, Guide, GuideCatalog, GuideCategory, StartingState, WELCOME_TOUR_ID,
        WORKED_EXAMPLE_ID, lesson_start_spec,
    },
    material::gear_index_from_teeth,
};
use slint::{ComponentHandle, Model};
use std::{sync::OnceLock, time::Duration};

mod build;
mod drive;
mod folded_toggle;
mod route_checks;
mod show_me_where;

use crate::support::library_source;
use drive::{RunStats, snap};
use library_source::{LibrarySource, configured_source, harness_seed, shuffled};

/// How many built-in tutorials a default run finishes.
const DEFAULT_TUTORIAL_COUNT: usize = 5;
/// How many library designs a default run builds.
const DEFAULT_BUILD_COUNT: usize = 5;
/// The gallery card the tutorials that need an open design get one from (the Standard Round
/// Brilliant).
const OPEN_DESIGN_CARD: i32 = 1;
/// Salt of the tutorial shuffle.
const SALT_TUTORIALS: u64 = 1;
/// Salt of the library design shuffle.
pub const SALT_DESIGNS: u64 = 2;
/// How long a started tutorial may take to open its first step.
const START_TIMEOUT: Duration = Duration::from_secs(20);
/// The geometry of a built-in lesson: the state the lesson starts from.
const BUILTIN_GEOMETRY: &str = "lesson-start";

/// One library lesson of the run.
#[derive(Clone)]
pub struct BuildPlan {
    /// The scenario name.
    pub name: String,
    /// The fixture design to build (fixture library), or `None` for "the n-th eligible design
    /// of the connected database".
    pub fixture_title: Option<&'static str>,
    /// Which of the usable designs of a connected library this lesson takes (0 for the first;
    /// unused for a fixture).
    pub nth: usize,
}

/// What a run tests, decided once at registration.
pub struct Selection {
    pub seed: u64,
    pub tutorials: Vec<String>,
    pub source: LibrarySource,
    pub builds: Vec<BuildPlan>,
    pub notes: Vec<String>,
    /// Whether the run asked for every lesson (`PLEOCHROMA_HARNESS_TUTORIALS=all`).
    pub all: bool,
    /// The lessons left out on purpose (`PLEOCHROMA_HARNESS_EXCLUDE`).
    pub excluded: Vec<String>,
}

/// The lesson ids `PLEOCHROMA_HARNESS_EXCLUDE` names.
fn excluded_ids() -> Vec<String> {
    std::env::var("PLEOCHROMA_HARNESS_EXCLUDE")
        .unwrap_or_default()
        .split(',')
        .map(|id| id.trim().to_owned())
        .filter(|id| !id.is_empty())
        .collect()
}

static SELECTION: OnceLock<Selection> = OnceLock::new();

/// The selection of this run.
pub fn selection() -> &'static Selection {
    SELECTION.get_or_init(make_selection)
}

/// The pieces of this file.
pub fn pieces() -> Vec<Piece> {
    let selection = selection();
    println!(
        "ui-harness: tutorials: seed {}; built-in {:?}; library source {:?}",
        selection.seed, selection.tutorials, selection.source
    );
    let fixed = vec![Scenario {
        name: "tutorial:show_me_where",
        seed: existing_install,
        run: show_me_where::run,
    }, Scenario {
        name: "tutorial:show_me_where_without_a_design",
        seed: first_run,
        run: show_me_where::run_without_a_design,
    }, Scenario {
        name: "tutorial:show_me_where_from_another_place",
        seed: existing_install,
        run: show_me_where::run_from_another_place,
    }, Scenario {
        name: "tutorial:a_lesson_brings_up_the_pane_of_its_control",
        seed: existing_install,
        run: show_me_where::a_lesson_brings_up_the_pane_of_its_control,
    }, Scenario {
        name: "tutorial:a_step_follows_when_the_window_becomes_short",
        seed: existing_install,
        run: show_me_where::a_step_follows_when_the_window_becomes_short,
    }, Scenario {
        name: "a_lesson_step_points_at_the_folded_toggle",
        seed: existing_install,
        run: folded_toggle::run,
    }, Scenario {
        name: "build:a_ready_lesson_leaves_a_running_tutorial_alone",
        seed: existing_install,
        run: build::a_ready_lesson_leaves_a_running_tutorial_alone,
    }];
    let mut all: Vec<Piece> = fixed
        .into_iter()
        .chain(route_checks::scenarios())
        .map(Piece::from)
        .collect();
    all.extend(lesson_pieces(
        selection.tutorials.clone(),
        selection.builds.clone(),
    ));
    all
}

/// One piece per built-in lesson and per library lesson, each on a fresh app.
fn lesson_pieces(tutorials: Vec<String>, builds: Vec<BuildPlan>) -> Vec<Piece> {
    let build_names: Vec<String> = builds.iter().map(|plan| plan.name.clone()).collect();
    let mut names = lesson_names(&tutorials, &build_names).into_iter();
    let mut pieces: Vec<Piece> = tutorials
        .into_iter()
        .zip(names.by_ref())
        .map(|(id, name)| {
            Piece::new(name, existing_install, move |ctx: &mut Ctx<'_>| {
                announce(ctx);
                run_builtin(ctx, &id);
            })
        })
        .collect();
    pieces.extend(builds.into_iter().zip(names).map(|(plan, name)| {
        Piece::new(name, existing_install, move |ctx: &mut Ctx<'_>| {
            announce(ctx);
            build::run(ctx, &plan);
        })
    }));
    pieces
}

fn env_count(name: &str, default: usize) -> usize {
    std::env::var(name)
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(default)
}

/// Picks the tutorials and library designs of this run.
fn make_selection() -> Selection {
    let seed = harness_seed();
    let mut notes = Vec::new();
    let (tutorials, all) = pick_tutorials(seed);
    let (source, source_note) = configured_source();
    notes.extend(source_note);
    let builds = pick_builds(seed, &source);
    Selection {
        seed,
        tutorials,
        source,
        builds,
        notes,
        all,
        excluded: excluded_ids(),
    }
}

/// The built-in tutorials to finish, in catalogue order, and whether the run asked for every
/// lesson.
fn pick_tutorials(seed: u64) -> (Vec<String>, bool) {
    let catalog = GuideCatalog::new();
    let excluded = excluded_ids();
    let ids: Vec<String> = catalog
        .all()
        .iter()
        .map(|guide| guide.id.clone())
        .filter(|id| !excluded.contains(id))
        .collect();
    let all = std::env::var("PLEOCHROMA_HARNESS_TUTORIALS")
        .is_ok_and(|v| v.trim().eq_ignore_ascii_case("all"));
    let mut chosen: Vec<String> = if all {
        ids.clone()
    } else {
        let want = env_count("PLEOCHROMA_HARNESS_TUTORIAL_COUNT", DEFAULT_TUTORIAL_COUNT);
        let mut picked: Vec<String> = [WELCOME_TOUR_ID, WORKED_EXAMPLE_ID]
            .into_iter()
            .filter(|id| ids.iter().any(|known| known == id))
            .map(str::to_owned)
            .collect();
        let rest: Vec<String> = ids
            .iter()
            .filter(|id| !picked.contains(id))
            .cloned()
            .collect();
        let missing = want.saturating_sub(picked.len());
        picked.extend(
            shuffled(rest, seed, SALT_TUTORIALS)
                .into_iter()
                .take(missing),
        );
        picked
    };
    // Run in catalogue order whatever the shuffle did.
    chosen.sort_by_key(|id| ids.iter().position(|known| known == id));
    (chosen, all)
}

/// The library lessons of this run.
fn pick_builds(seed: u64, source: &LibrarySource) -> Vec<BuildPlan> {
    let want = env_count("PLEOCHROMA_HARNESS_BUILD_COUNT", DEFAULT_BUILD_COUNT);
    match source {
        LibrarySource::Fixtures => {
            let titles: Vec<&'static str> = library_designs()
                .iter()
                .map(|design| design.title)
                .collect();
            shuffled(titles, seed, SALT_DESIGNS)
                .into_iter()
                .take(want)
                .enumerate()
                .map(|(nth, title)| BuildPlan {
                    name: format!("build:{title}"),
                    fixture_title: Some(title),
                    nth,
                })
                .collect()
        }
        LibrarySource::Database(_) => (0..want)
            .map(|nth| BuildPlan {
                name: format!("build:db#{}", nth + 1),
                fixture_title: None,
                nth,
            })
            .collect(),
    }
}

/// Notes the run's selection in the report (once; notes are de-duplicated).
pub fn announce(ctx: &mut Ctx<'_>) {
    let selection = selection();
    ctx.report.note(format!(
        "tutorials: seed {} (PLEOCHROMA_HARNESS_SEED); built-in tutorials {:?}; library source {:?}",
        selection.seed, selection.tutorials, selection.source
    ));
    for note in &selection.notes {
        ctx.report.note(format!("tutorials: {note}"));
    }
    // The typed registry (shared with the video harness) must name
    // only lessons the catalogue has, and an `all` run must cover every one of them.
    let catalog = GuideCatalog::new();
    for id in pleochroma_cut::harness_lessons::registered_lesson_ids() {
        if catalog.get(id).is_none() {
            ctx.report.add_simple(
                "-",
                "tutorial-registry-stale",
                format!("the lesson registry names {id}, which the catalogue does not have"),
            );
        } else if selection.all
            && !selection.excluded.iter().any(|left| left == id)
            && !selection.tutorials.iter().any(|run| run == id)
        {
            ctx.report.add_simple(
                "-",
                "tutorial-coverage",
                format!("an `all` run does not finish the registered lesson {id}"),
            );
        }
    }
    if !selection.excluded.is_empty() {
        ctx.report.note(format!(
            "tutorials: {} lesson(s) excluded by PLEOCHROMA_HARNESS_EXCLUDE: {:?}",
            selection.excluded.len(),
            selection.excluded
        ));
    }
}

/// Finishes the built-in tutorial `id` and checks it was recorded.
fn run_builtin(ctx: &mut Ctx<'_>, id: &str) {
    let scope = format!("tutorial:{id}");
    ctx.report.set_context(scope.clone());
    let catalog = GuideCatalog::new();
    let Some(guide) = catalog.get(id) else {
        ctx.report.add_simple(
            "MainWindow",
            "tutorial-unknown",
            format!("{scope}: the catalog has no guide with this id"),
        );
        return;
    };
    // The library and planner lessons work on the designs of the library.
    if matches!(
        guide.category,
        GuideCategory::Library | GuideCategory::RoughPlanning
    ) && !ctx.relaunch_with_library(&library_designs())
    {
        return;
    }
    if !start_builtin(ctx, &scope, guide) {
        return;
    }
    let goals: Vec<Goal> = guide.steps.iter().map(|step| step.goal.clone()).collect();
    let shown = snap(ctx.app.ui()).total;
    if usize::try_from(shown).ok() != Some(guide.steps.len()) {
        ctx.report.add_simple(
            "MainWindow",
            "tutorial-step-count",
            format!(
                "{scope}: the panel has {shown} step(s), the guide {}",
                guide.steps.len()
            ),
        );
    }
    let stats = drive::drive_guide(ctx, &scope, id, BUILTIN_GEOMETRY, Some(&goals));
    // The request comes from the catalogue, not from what the panel counted.
    let requested = lesson_manifest(id, BUILTIN_GEOMETRY, guide.steps.len());
    verify_finished(ctx, &scope, id, &requested, &stats);
}

/// Opens the browser, checks the guide's row and presses its Start (`TutorialsModel.start`).
fn start_builtin(ctx: &mut Ctx<'_>, scope: &str, guide: &Guide) -> bool {
    if matches!(guide.starting_state, StartingState::RequiresOpenDesign) {
        // A tutorial that works on "the design you have open": open one first, as a learner would.
        create_template_design(ctx.app.ui(), OPEN_DESIGN_CARD);
        let made = wait_real(Duration::from_secs(10), || {
            ctx.app.ui().global::<EditorModel>().get_has_design()
        });
        if !made {
            ctx.report.add_simple(
                "MainWindow",
                "tutorial-prepare",
                format!("{scope}: the design the tutorial needs could not be created"),
            );
            return false;
        }
    }
    ctx.app
        .ui()
        .global::<TutorialsModel>()
        .invoke_open_browser();
    pump(150);
    match browser_row(ctx.app.ui(), &guide.id) {
        None => ctx.report.add_simple(
            "MainWindow",
            "tutorial-not-listed",
            format!("{scope}: the tutorial browser has no row for {}", guide.id),
        ),
        Some(row) => {
            if row.done {
                ctx.report.add_simple(
                    "MainWindow",
                    "tutorial-state",
                    format!("{scope}: the row is marked done in a fresh app"),
                );
            }
            if !row.blocked_reason.is_empty() {
                ctx.report.add_simple(
                    "MainWindow",
                    "tutorial-blocked",
                    format!(
                        "{scope}: the row says it cannot start: {}",
                        row.blocked_reason
                    ),
                );
            }
        }
    }
    ctx.check_health(&format!("{scope}: tutorial browser"));
    ctx.app
        .ui()
        .global::<TutorialsModel>()
        .invoke_start(guide.id.as_str().into());
    let opened = wait_real(START_TIMEOUT, || {
        let s = snap(ctx.app.ui());
        s.open && s.id == guide.id
    });
    if !opened {
        let ui = ctx.app.ui();
        ctx.report.add_simple(
            "MainWindow",
            "tutorial-not-started",
            format!(
                "{scope}: the guide did not open its first step within {} s (toast: {})",
                START_TIMEOUT.as_secs(),
                ui.get_toast_message()
            ),
        );
    }
    opened
}

/// The browser row for guide `id`, if the browser lists it.
pub fn browser_row(ui: &MainWindow, id: &str) -> Option<pleochroma_cut::TutorialRowData> {
    let rows = ui.global::<TutorialsModel>().get_rows();
    (0..rows.row_count())
        .filter_map(|at| rows.row_data(at))
        .find(|row| row.id.as_str() == id)
}

/// After the last step: every requested step was demonstrated (else it is named), the guide is
/// closed, the browser shows the guide as done, and nothing went wrong on the way.
pub fn verify_finished(
    ctx: &mut Ctx<'_>,
    scope: &str,
    id: &str,
    requested: &[StepKey],
    stats: &RunStats,
) {
    ctx.report.set_context(scope.to_owned());
    println!(
        "ui-harness:   {scope}: {} step(s): {} by goal, {} read, {} done by themselves, \
         {} without a route, {} skipped{}",
        stats.steps,
        stats.by_goal,
        stats.read,
        stats.met_on_entry,
        stats.gaps,
        stats.skipped,
        if stats.aborted { ", ABORTED" } else { "" }
    );
    ctx.report.note(format!(
        "{scope}: {} step(s): {} by goal, {} read, {} done by themselves, {} without a route, \
         {} skipped",
        stats.steps,
        stats.by_goal,
        stats.read,
        stats.met_on_entry,
        stats.gaps,
        stats.skipped
    ));
    // Reaching the end, or a browser row marked done, is not a
    // strict completion; an aborted walk still names what it did not demonstrate.
    report_strict(
        ctx,
        scope,
        &strict_problems(requested, &stats.results),
        stats.met_on_entry,
    );
    for why in &stats.why {
        ctx.report
            .add_simple("MainWindow", "tutorial-step-why", why.as_str());
    }
    if stats.aborted {
        return;
    }
    pump(100);
    if snap(ctx.app.ui()).open {
        ctx.report.add_simple(
            "MainWindow",
            "tutorial-not-closed",
            format!("{scope}: the guide panel is still open after its last step"),
        );
    }
    ctx.app
        .ui()
        .global::<TutorialsModel>()
        .invoke_open_browser();
    pump(150);
    match browser_row(ctx.app.ui(), id) {
        Some(row) if row.done => {}
        Some(_) => ctx.report.add_simple(
            "MainWindow",
            "tutorial-not-recorded",
            format!("{scope}: the browser does not show the finished guide as done"),
        ),
        None => ctx.report.add_simple(
            "MainWindow",
            "tutorial-not-listed",
            format!("{scope}: the finished guide is not listed in the browser"),
        ),
    }
    ctx.app
        .ui()
        .global::<TutorialsModel>()
        .invoke_close_browser();
    pump(50);
    ctx.check_health(&format!("{scope}: finished"));
}

/// One finding per kind of problem, naming the steps; a note when the completion is strict.
fn report_strict(
    ctx: &mut Ctx<'_>,
    scope: &str,
    problems: &[(StepProblem, Option<StepKey>)],
    met_on_entry: usize,
) {
    if problems.is_empty() {
        ctx.report
            .note(format!("{scope}: {}", completion_note(met_on_entry)));
        return;
    }
    let kinds = [
        (
            StepProblem::Unsupported,
            "tutorial-unsupported-steps",
            "without a way to drive them",
        ),
        (StepProblem::Failed, "tutorial-failed-steps", "failed"),
        (
            StepProblem::AlreadyMet,
            "tutorial-step-already-met",
            "done before anybody acted",
        ),
        (
            StepProblem::Missing,
            "tutorial-missing-steps",
            "never observed",
        ),
        (
            StepProblem::Repeated,
            "tutorial-step-manifest",
            "observed more than once",
        ),
        (
            StepProblem::NotRequested,
            "tutorial-step-manifest",
            "observed but not requested",
        ),
        (
            StepProblem::Empty,
            "tutorial-step-manifest",
            "a request that names no step",
        ),
    ];
    for (kind, check, what) in kinds {
        let steps: Vec<String> = problems
            .iter()
            .filter(|(found, _)| *found == kind)
            .map(|(_, key)| {
                key.as_ref().map_or_else(
                    || "-".to_owned(),
                    |key| format!("{} [{}] step {}", key.lesson, key.geometry, key.step + 1),
                )
            })
            .collect();
        if !steps.is_empty() {
            ctx.report.add_simple(
                "MainWindow",
                check,
                format!(
                    "{scope}: not a strict completion, {what}: {}",
                    steps.join(", ")
                ),
            );
        }
    }
}

/// New Design with the gallery card `card`, through the dialog's own Create callback.
fn create_template_design(ui: &MainWindow, card: i32) {
    use pleochroma_cut_core::PreformShape;
    let spec = lesson_start_spec(card);
    let shape_index = match spec.preform.shape {
        PreformShape::Cylinder { .. } => 1,
        _ => 0,
    };
    ui.global::<EditorModel>().invoke_new_design_create(
        shape_index,
        spec.preform.half_width.to_string().into(),
        spec.preform.length_over_width.to_string().into(),
        spec.preform.depth.to_string().into(),
        gear_index_from_teeth(spec.gear_teeth),
        spec.gear_teeth.to_string().into(),
        spec.symmetry_order.to_string().into(),
        spec.mirror,
        0,
        card,
    );
}
