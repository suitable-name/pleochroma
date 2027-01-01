//! A library design turned into a "Build this design" lesson and finished.
//!
//! The design is selected in the library list (`LibraryModel.select_diagram`, what a click on
//! the row does), the lesson is started with `BuildDesignModel.start_selected` (the callback of
//! the detail header's button and the list's context menu), the app generates it on a worker
//! thread, and the lesson is then walked like any tutorial. At the end the built design must
//! match the original: the lesson's own last step is a `DesignRebuilt` goal (assert it passed
//! like every other step), and in addition the tier rows and the closed solid are compared with
//! the original read from the library.

use super::{
    BuildPlan, SALT_DESIGNS, drive,
    drive::snap,
    library_source::{
        LibrarySource, OriginalGeometry, built_geometry, geometry_label, relaunch_with_database,
        same_geometry, shuffled, tier_geometry_in_database, tier_geometry_of_asc,
        tier_rows_in_database, tier_rows_of_asc,
    },
    selection, verify_finished,
};
use crate::support::{Ctx, Skip, app::pump, driving, effects::Credit, library_designs, wait_real};
use pleochroma_cut::{
    BatchModel, BuildDesignModel, EditorModel, SolverState, GuideModel, LibraryModel, MainWindow,
    TutorialsModel, ViewportModel,
    harness_effects::{
        judges::lesson_walk::{entry_problem, too_few_designs},
        steps::lesson_manifest,
    },
    harness_routes::control::Control,
    harness_support,
};
use pleochroma_editor::guide::{REBUILD_MAST_REL_TOL, WELCOME_TOUR_ID, mast_within};
use slint::{ComponentHandle, Model};
use std::{path::PathBuf, time::Duration};

/// How long preparing the library may take (a connected database can be large).
const LIBRARY_TIMEOUT: Duration = Duration::from_secs(60);
/// How long generating the lesson may take.
const GENERATE_TIMEOUT: Duration = Duration::from_secs(60);
/// How long the lesson may take to open after it was generated.
const OPEN_TIMEOUT: Duration = Duration::from_secs(15);
/// How long a library row may take to show its detail after it was selected.
const SELECT_TIMEOUT: Duration = Duration::from_secs(3);
/// How long the detail of a selected library row (its attachment list) may take to arrive.
const DETAIL_TIMEOUT: Duration = Duration::from_secs(10);
/// How long the built design may take to report a closed solid after the last step.
const SOLVE_TIMEOUT: Duration = Duration::from_secs(20);
/// At most this many database rows are tried while looking for designs with an `.asc` file.
const MAX_SCAN: usize = 120;

/// The design chosen for a lesson.
struct Chosen {
    entry_id: i32,
    title: String,
    /// Tier rows of the original, when its `.asc` could be read.
    original_rows: Option<usize>,
    /// The original's flat tiers with their solved masts; `None` when its `.asc` could not be
    /// read.
    original_geometry: Option<OriginalGeometry>,
}

/// Runs the lesson of `plan` end to end.
pub fn run(ctx: &mut Ctx<'_>, plan: &BuildPlan) {
    ctx.report.set_context(plan.name.clone());
    let Some(library) = prepare_library(ctx, plan) else {
        return;
    };
    let Some(chosen) = choose_design(ctx, plan, library.copy_path()) else {
        return;
    };
    let scope = if plan.fixture_title.is_some() {
        plan.name.clone()
    } else {
        format!("{} [{}]", plan.name, chosen.title)
    };
    ctx.report.set_context(scope.clone());
    ctx.report.note(format!(
        "{scope}: library entry {} \"{}\"",
        chosen.entry_id, chosen.title
    ));
    ctx.check_health(&format!("{scope}: design selected"));
    wait_for_click_open(ctx, &scope, OPEN_TIMEOUT);
    let Some(guide_id) = start_lesson(ctx, &scope, &chosen, library.copy_path().is_some()) else {
        return;
    };
    let geometry = format!("library-entry:{}", chosen.entry_id);
    let stats = drive::drive_guide(ctx, &scope, &guide_id, &geometry, None);
    // A generated lesson has no catalogue entry: the panel's own step count is the request.
    let requested = lesson_manifest(&guide_id, &geometry, stats.steps);
    verify_finished(ctx, &scope, &guide_id, &requested, &stats);
    if !stats.aborted {
        compare_with_original(ctx, &scope, &chosen);
    }
}

/// A lesson is asked for and, with no turn between, the welcome tour is started: the ready
/// lesson leaves the tour on screen and the browser lists it as startable.
pub(super) fn a_ready_lesson_leaves_a_running_tutorial_alone(ctx: &mut Ctx<'_>) {
    let name = "build:a_ready_lesson_leaves_a_running_tutorial_alone";
    ctx.report.set_context(name.to_owned());
    let Some(title) = library_designs().first().map(|design| design.title) else {
        ctx.expect(false, "build-library", "the fixture library is empty");
        return;
    };
    let plan = BuildPlan {
        name: name.to_owned(),
        fixture_title: Some(title),
        nth: 0,
    };
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    let Some(chosen) = choose_fixture(ctx, &plan, title) else {
        return;
    };
    wait_for_click_open(ctx, name, OPEN_TIMEOUT);
    let ui = ctx.app.ui().clone_strong();
    let build = ui.global::<BuildDesignModel>();
    build.invoke_start(chosen.entry_id);
    ui.global::<GuideModel>()
        .invoke_start_guide(WELCOME_TOUR_ID.into());
    let done = wait_real(GENERATE_TIMEOUT, || !build.get_busy());
    let opened = wait_real(OPEN_TIMEOUT, || snap(&ui).open);
    let state = snap(&ui);
    ctx.expect(
        done && opened && state.id == WELCOME_TOUR_ID,
        "ready-lesson-waits",
        format!(
            "generation finished: {done}, guide on screen: {} (toast: {})",
            state.id,
            ui.get_toast_message()
        ),
    );
    let tutorials = ui.global::<TutorialsModel>();
    tutorials.invoke_open_browser();
    pump(150);
    let rows = tutorials.get_rows();
    ctx.expect(
        (0..rows.row_count())
            .filter_map(|at| rows.row_data(at))
            .any(|row| row.id.starts_with("build:") && row.blocked_reason.is_empty()),
        "waiting-lesson-listed",
        "the browser does not list the waiting lesson as startable",
    );
    ctx.check_health(name);
}

/// The library the app was launched on for a lesson.
enum PreparedLibrary {
    /// The fixture library: no database file.
    Fixtures,
    /// The profile's copy of the connected database.
    Copy(PathBuf),
}

impl PreparedLibrary {
    /// The database copy's path; `None` for the fixture library.
    fn copy_path(&self) -> Option<&std::path::Path> {
        match self {
            Self::Fixtures => None,
            Self::Copy(path) => Some(path),
        }
    }
}

/// Launches the app on the library of `plan`'s source. Returns the library that was prepared
/// (with the path of the profile's copy of the connected database), or `None` when the library
/// could not be prepared (a finding was recorded).
fn prepare_library(ctx: &mut Ctx<'_>, plan: &BuildPlan) -> Option<PreparedLibrary> {
    match &selection().source {
        LibrarySource::Fixtures => ctx
            .relaunch_with_library(&library_designs())
            .then_some(PreparedLibrary::Fixtures),
        LibrarySource::Database(original) => {
            // The original is opened read-only for the snapshot; the app and the harness use the
            // copy.
            let copy = match relaunch_with_database(ctx, original) {
                Ok(copy) => copy,
                Err(error) => {
                    ctx.report.add_simple(
                        "MainWindow",
                        "build-library",
                        format!("{}: cannot connect the library: {error}", plan.name),
                    );
                    return None;
                }
            };
            let listed = wait_real(LIBRARY_TIMEOUT, || list_rows(ctx.app.ui()) > 0);
            if !listed {
                ctx.report.add_simple(
                    "MainWindow",
                    "build-library",
                    format!("{}: the connected library lists no design", plan.name),
                );
                return None;
            }
            dismiss_idle_startup_preview(ctx).then_some(PreparedLibrary::Copy(copy))
        }
    }
}

/// Declines only a settled startup preview question through its own Not Now button.
fn dismiss_idle_startup_preview(ctx: &mut Ctx<'_>) -> bool {
    if !ctx.wait_for("the startup preview scan finishes", LIBRARY_TIMEOUT, || {
        !harness_support::startup_preview_scan_pending()
    }) {
        return false;
    }
    let ui = ctx.app.ui().clone_strong();
    let batch = ui.global::<BatchModel>();
    if !ctx.expect(
        !batch.get_preview_batch_running() && !batch.get_tilt_batch_running(),
        "build-startup-preview",
        "a catalogue batch is already running before the library lesson",
    ) {
        return false;
    }
    if !batch.get_preview_visible() && !batch.get_preview_confirming() {
        return true;
    }
    let idle_startup = batch.get_preview_visible()
        && batch.get_preview_confirming()
        && batch.get_preview_offer_count() > 0
        && !batch.get_preview_offer_counting()
        && !batch.get_preview_offer_from_import()
        && !batch.get_preview_offer_regenerate()
        && !batch.get_preview_done()
        && !batch.get_pending_tilt()
        && !batch.get_tilt_visible()
        && !batch.get_tilt_confirming();
    if !ctx.expect(
        idle_startup,
        "build-startup-preview",
        "the preview dialog is not an idle startup offer",
    ) {
        return false;
    }
    let control = Control::named("Not Now").inside_component("PreviewBatchDialog");
    let credit = match driving::pointer_press(ctx.app, control) {
        Ok(credit) => credit,
        Err(why) => return ctx.expect(false, "build-startup-preview", why),
    };
    let dismissed = !batch.get_preview_visible()
        && !batch.get_preview_confirming()
        && !batch.get_preview_batch_running()
        && !harness_support::startup_preview_scan_pending();
    credit.judge(dismissed);
    ctx.expect(dismissed, "build-startup-preview", "Not Now did not dismiss the startup offer")
}

fn list_rows(ui: &MainWindow) -> usize {
    ui.global::<LibraryModel>().get_diagram_list().row_count()
}

/// The library rows as (entry id, title).
fn list_items(ui: &MainWindow) -> Vec<(i32, String)> {
    let list = ui.global::<LibraryModel>().get_diagram_list();
    (0..list.row_count())
        .filter_map(|at| list.row_data(at))
        .map(|item| (item.id, item.title.to_string()))
        .collect()
}

/// Selects library entry `id` and waits for its detail. Returns whether it shows an `.asc` file.
fn select_and_check_asc(ctx: &Ctx<'_>, id: i32) -> bool {
    let credit = Credit::callback("LibraryModel.select_diagram");
    ctx.app
        .ui()
        .global::<LibraryModel>()
        .invoke_select_diagram(id);
    let selected = wait_real(SELECT_TIMEOUT, || {
        ctx.app
            .ui()
            .global::<LibraryModel>()
            .get_selected_entry_id()
            == id
    });
    credit.judge(selected);
    // The selection is set at once, but the attachment list follows with the detail from a worker
    // (`gui::library::detail::local_load::apply_metadata`): wait until the detail is the entry's.
    // An unreadable design drops the selection again, which ends the wait too.
    let _ = wait_real(DETAIL_TIMEOUT, || {
        let library = ctx.app.ui().global::<LibraryModel>();
        library.get_current_detail().id == id || library.get_selected_entry_id() != id
    });
    let files = ctx.app.ui().global::<LibraryModel>().get_current_files();
    (0..files.row_count())
        .filter_map(|at| files.row_data(at))
        .any(|file| file.name.to_ascii_lowercase().ends_with(".asc"))
}

/// Picks and selects the design of `plan`.
fn choose_design(
    ctx: &mut Ctx<'_>,
    plan: &BuildPlan,
    copy: Option<&std::path::Path>,
) -> Option<Chosen> {
    if let Some(title) = plan.fixture_title {
        return choose_fixture(ctx, plan, title);
    }
    let copy = copy?;
    let items = shuffled(list_items(ctx.app.ui()), selection().seed, SALT_DESIGNS);
    let tried = items.len().min(MAX_SCAN);
    let mut usable = 0;
    for (id, title) in items.into_iter().take(MAX_SCAN) {
        if !select_and_check_asc(ctx, id) {
            continue;
        }
        if usable == plan.nth {
            return Some(Chosen {
                entry_id: id,
                title,
                original_rows: tier_rows_in_database(copy, i64::from(id)),
                original_geometry: tier_geometry_in_database(copy, i64::from(id)),
            });
        }
        usable += 1;
    }
    ctx.skip(Skip::NotOnThisMachine(too_few_designs(usable, tried)));
    None
}

/// The fixture design called `title`, found in the list and selected.
fn choose_fixture(ctx: &mut Ctx<'_>, plan: &BuildPlan, title: &str) -> Option<Chosen> {
    let designs = library_designs();
    let fixture = designs.iter().find(|design| design.title == title)?;
    let wanted = title.to_lowercase();
    let items = list_items(ctx.app.ui());
    let found = items
        .iter()
        .find(|(_, listed)| listed.to_lowercase() == wanted)
        .or_else(|| {
            items
                .iter()
                .find(|(_, listed)| listed.to_lowercase().contains(&wanted))
        });
    let Some((id, listed)) = found else {
        ctx.report.add_simple(
            "MainWindow",
            "build-library",
            format!("{}: no library row is called \"{title}\"", plan.name),
        );
        return None;
    };
    if !select_and_check_asc(ctx, *id) {
        ctx.report.add_simple(
            "MainWindow",
            "build-library",
            format!(
                "{}: the selected design shows no .asc attachment",
                plan.name
            ),
        );
    }
    Some(Chosen {
        entry_id: *id,
        title: listed.clone(),
        original_rows: tier_rows_of_asc(fixture.file_name, &fixture.asc, None),
        original_geometry: tier_geometry_of_asc(fixture.file_name, &fixture.asc, None),
    })
}

/// A click on a library row opens the design for editing once the selection has rested, and that
/// load must not land after the lesson has started. Waits until the clicked design is the editor's
/// (the picture is the editor's design and the tier table has rows). A design that does not open in
/// time is a finding, because the lesson would be compared with the design before it. The lesson is
/// still tried.
fn wait_for_click_open(ctx: &mut Ctx<'_>, scope: &str, limit: Duration) {
    let ui = ctx.app.ui();
    let settled = wait_real(limit, || {
        ui.global::<ViewportModel>().get_view_owner() == 1
            && ui.global::<EditorModel>().get_tiers().row_count() > 0
    });
    if let Some(problem) = entry_problem(scope, settled, limit) {
        ctx.report
            .add_simple("MainWindow", "build-entry-not-open", problem);
    }
}

/// Whether the main window shows an error toast.
fn error_toast(ui: &MainWindow) -> Option<String> {
    (ui.get_toast_visible() && ui.get_toast_type().as_str() == "error")
        .then(|| ui.get_toast_message().to_string())
}

/// Presses "Build this design" and waits for the lesson to open. Returns its guide id.
fn start_lesson(ctx: &mut Ctx<'_>, scope: &str, chosen: &Chosen, from_database: bool) -> Option<String> {
    // Recheck after the selected design opened. Do not pump again between the cleared offer,
    // the selection readback, and the callback that claims the lesson launch.
    if from_database && !dismiss_idle_startup_preview(ctx) {
        return None;
    }
    let selected = ctx
        .app
        .ui()
        .global::<LibraryModel>()
        .get_selected_entry_id();
    if selected != chosen.entry_id {
        ctx.report.add_simple(
            "MainWindow",
            "build-library",
            format!(
                "{scope}: the selected entry is {selected}, expected {}",
                chosen.entry_id
            ),
        );
        return None;
    }
    let credit = Credit::callback("BuildDesignModel.start_selected");
    ctx.app
        .ui()
        .global::<BuildDesignModel>()
        .invoke_start_selected();
    let ui = ctx.app.ui();
    let generated = wait_real(GENERATE_TIMEOUT, || {
        !ui.global::<BuildDesignModel>().get_busy() || error_toast(ui).is_some()
    });
    let opened = generated
        && wait_real(OPEN_TIMEOUT, || {
            let s = snap(ui);
            (s.open && s.id.starts_with("build:")) || error_toast(ui).is_some()
        });
    let state = snap(ui);
    credit.judge(generated && opened && state.open && error_toast(ui).is_none());
    if let Some(message) = error_toast(ui) {
        ctx.report.add_simple(
            "MainWindow",
            "build-lesson-error",
            format!(
                "{scope}: no lesson for \"{}\" (entry {}): {message}",
                chosen.title, chosen.entry_id
            ),
        );
        return None;
    }
    if !generated || !opened || !state.open {
        ctx.report.add_simple(
            "MainWindow",
            "build-lesson-not-started",
            format!(
                "{scope}: the lesson for \"{}\" did not open (generation finished: {generated}, \
                 guide open: {})",
                chosen.title, state.open
            ),
        );
        return None;
    }
    Some(state.id)
}

/// The built design against the original: same tier rows, a closed solid.
fn compare_with_original(ctx: &mut Ctx<'_>, scope: &str, chosen: &Chosen) {
    let ui = ctx.app.ui();
    let solved = wait_real(SOLVE_TIMEOUT, || {
        let editor = ui.global::<EditorModel>();
        editor.get_solve_state() == SolverState::Solved && !editor.get_status_is_problem()
    });
    let rows = ui.global::<EditorModel>().get_tiers().row_count();
    if !solved {
        ctx.report.add_simple(
            "MainWindow",
            "build-not-solved",
            format!("{scope}: the built design is not a solved, closed stone after the lesson"),
        );
    }
    match chosen.original_rows {
        Some(original) if original != rows => ctx.report.add_simple(
            "MainWindow",
            "build-tier-count",
            format!("{scope}: the built design has {rows} tier row(s), the original {original}"),
        ),
        Some(_) => {}
        None => ctx.report.note(format!(
            "{scope}: the original's tier count could not be read; compared the lesson's own \
             rebuilt goal only"
        )),
    }
    compare_geometry(ctx, scope, chosen);
    ctx.check_health(&format!("{scope}: built design compared"));
}

/// Two solved designs with the same tier count can differ in every
/// angle. The built design's tiers, as the editor stores them (signed angles, raw indices),
/// must contain every flat tier of the original.
fn compare_geometry(ctx: &mut Ctx<'_>, scope: &str, chosen: &Chosen) {
    let Some(original) = &chosen.original_geometry else {
        ctx.report.note(format!(
            "{scope}: the original's tier geometry could not be read; only the count was compared"
        ));
        return;
    };
    let Some((gear, built)) = built_geometry() else {
        ctx.report.add_simple(
            "MainWindow",
            "build-tier-geometry",
            format!("{scope}: the editor has no live design to compare with the original"),
        );
        return;
    };
    if gear != original.gear_teeth {
        ctx.report.add_simple(
            "MainWindow",
            "build-tier-geometry",
            format!(
                "{scope}: the built design's gear is {gear} teeth, the original's {}",
                original.gear_teeth
            ),
        );
        return;
    }
    // Each flat tier row, in stored order, carries the unrounded solved mast (empty until
    // solved); the flat rows come first, matching the design's stored flat tiers.
    let tiers = ctx.app.ui().global::<EditorModel>().get_tiers();
    let masts: Vec<Option<f64>> = (0..tiers.row_count())
        .filter_map(|at| tiers.row_data(at))
        .map(|row| row.mast_full.as_str().trim().parse::<f64>().ok())
        .collect();
    let gear = f64::from(original.gear_teeth);
    let mut used = vec![false; built.len()];
    let mut missing: Vec<String> = Vec::new();
    let mut off: Vec<String> = Vec::new();
    let mut unsolved = 0_usize;
    for wanted in &original.tiers {
        let Some((at, _)) = built
            .iter()
            .enumerate()
            .find(|(at, have)| !used[*at] && same_geometry(have, &wanted.geometry, gear))
        else {
            missing.push(geometry_label(&wanted.geometry));
            continue;
        };
        used[at] = true;
        let got = masts.get(at).copied().flatten();
        // The depth is compared within the lesson's own tolerance (`REBUILD_MAST_REL_TOL`).
        match (wanted.mast, got) {
            (Some(wanted_mast), Some(got))
                if mast_within(got, wanted_mast, REBUILD_MAST_REL_TOL) => {}
            (Some(wanted_mast), got) => off.push(format!(
                "{}: built {got:?}, original {wanted_mast:.4}",
                geometry_label(&wanted.geometry)
            )),
            (None, _) => unsolved += 1,
        }
    }
    if unsolved > 0 {
        ctx.report.note(format!(
            "{scope}: {unsolved} tier(s) of the original have no solved mast; their depth was not compared"
        ));
    }
    let spare: Vec<String> = built
        .iter()
        .enumerate()
        .filter(|(at, _)| !used[*at])
        .map(|(_, tier)| geometry_label(tier))
        .collect();
    if !missing.is_empty() || !spare.is_empty() {
        ctx.report.add_simple(
            "MainWindow",
            "build-tier-geometry",
            format!(
                "{scope}: the built design's tiers differ from the original's (angle|indices): \
                 missing {missing:?}, unexpected {spare:?}"
            ),
        );
    }
    if !off.is_empty() {
        ctx.report.add_simple(
            "MainWindow",
            "build-tier-depth",
            format!(
                "{scope}: solved depths differ from the original's beyond {REBUILD_MAST_REL_TOL}: {off:?}"
            ),
        );
    }
}
