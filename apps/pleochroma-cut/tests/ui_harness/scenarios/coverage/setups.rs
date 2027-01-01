//! The shared states of the direct-invoke table (see [`Setup`]): each function relaunches the
//! app and navigates to the state, or says why it cannot.

use super::table::Setup;
use crate::support::{
    Ctx, FixtureDesign, app::wait_until, library_designs, reach, seed_library, waits::WORKER,
};
use pleochroma_cut::{
    BaselineModel, BatchModel, CompareModel, EditorModel, HelpModel, LibraryModel, MainWindow,
    RoughPlanModel, ViewportModel, harness_routes::control::Control,
    harness_effects::judges::{baseline::baseline_was_set, rows::click_answer},
    harness_support,
};
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::backend::wait_until_labeled;

/// Relaunches the app into `setup`.
///
/// # Errors
///
/// A message naming the step that did not work.
pub fn prepare(ctx: &mut Ctx<'_>, setup: Setup) -> Result<(), String> {
    match setup {
        Setup::Startup => startup(ctx),
        Setup::Library => library(ctx),
        Setup::Editor => editor(ctx),
        Setup::Planner => planner(ctx),
        Setup::Compare => compare(ctx),
        Setup::Help => help(ctx),
    }
}

/// Whether the state's window (and the main window) are still there.
#[must_use]
pub fn still_usable(ctx: &Ctx<'_>, setup: Setup) -> bool {
    if !ctx.app.is_open() {
        return false;
    }
    match setup {
        Setup::Planner => harness_support::rough_planner_window().is_some(),
        Setup::Compare => harness_support::compare_window().is_some(),
        Setup::Help => harness_support::help_window().is_some(),
        _ => true,
    }
}

fn startup(ctx: &mut Ctx<'_>) -> Result<(), String> {
    ctx.app.relaunch(ctx.profile, &ctx.seed)
}

/// How often the library is seeded and the app relaunched before the setup gives up.
const LIBRARY_ATTEMPTS: u32 = 3;

/// Seeds the fixture designs, relaunches the app and waits (real time, up to 10 s) until the
/// library list MODEL holds them (`row_count` of `LibraryModel.diagram_list`, not drawn items).
/// Returns the row count the model reached.
fn launch_with_library(ctx: &mut Ctx<'_>, designs: &[FixtureDesign]) -> Result<usize, String> {
    ctx.app.relaunch_with(ctx.profile, &ctx.seed, |profile| {
        seed_library(profile, designs).map_err(|e| format!("cannot seed the library: {e}"))
    })?;
    let wanted = designs.len();
    let library = ctx.app.ui().global::<LibraryModel>();
    let list_len = || library.get_diagram_list().row_count();
    let mut shown = list_len();
    let listed = wait_until_labeled("library-load", Duration::from_secs(10), || {
        shown = list_len();
        shown >= wanted
    });
    Ok(if listed { shown } else { list_len() })
}

/// The fixture designs in the library, the first row selected. The relaunch is repeated while the
/// list model falls short of the seeded count; the error names the counts it held.
fn library(ctx: &mut Ctx<'_>) -> Result<(), String> {
    let designs = library_designs();
    let wanted = designs.len();
    let mut counts: Vec<usize> = Vec::new();
    for _ in 0..LIBRARY_ATTEMPTS {
        let shown = launch_with_library(ctx, &designs)?;
        counts.push(shown);
        if shown >= wanted {
            break;
        }
        // The relaunch has already waited up to 10 s for the rows; this gives a late list one
        // more short chance and returns at once when the rows arrive.
        let late = {
            let ui = ctx.app.ui();
            wait_until(Duration::from_millis(500), || {
                ui.global::<LibraryModel>().get_diagram_list().row_count() >= wanted
            })
        };
        if late {
            counts.push(wanted);
            break;
        }
    }
    let shown = counts.last().copied().unwrap_or(0);
    if shown < wanted {
        return Err(format!(
            "the fixture designs did not show up in the library: LibraryModel.diagram_list held \
             {counts:?} row(s) of {wanted} seeded after {LIBRARY_ATTEMPTS} attempt(s)"
        ));
    }
    let ui = ctx.app.ui();
    let model = ui.global::<LibraryModel>();
    let id = model
        .get_diagram_list()
        .row_data(0)
        .map(|row| row.id)
        .ok_or("the library list is empty")?;
    model.invoke_select_diagram(id);
    if !wait_until(Duration::from_secs(5), || {
        ui.global::<LibraryModel>().get_selected_entry_id() == id
    }) {
        return Err(format!("selecting library entry {id} did not take"));
    }
    // The selection is set at once; the detail of the entry (header, angle table, attachment list)
    // follows on a worker and lands in one UI step, so a row that reads the angle table needs it.
    // Waited for by the entry's id, not a title: a short wait can end with an empty table.
    reach(
        "the detail of the selected library design is shown",
        WORKER,
        || ui.global::<LibraryModel>().get_current_detail().id == id,
    )?;
    wait_click_open(ui)?;
    Ok(())
}

/// Waits until the click on a library row has opened the row's design for editing.
///
/// A selection that rests for 250 ms opens its design when nothing can be lost
/// (`gui::editor::open_selection_if_safe`), so the state of a selected row settles only after the
/// design has landed and solved: rows and passes then never meet the design arriving halfway.
/// `false`: the row was held back, and the picture keeps it view-only. A design that was opened
/// and never solves is an error.
pub(in crate::scenarios) fn wait_click_open(ui: &MainWindow) -> Result<bool, String> {
    let opened = wait_until(Duration::from_secs(10), || {
        ui.global::<EditorModel>().get_has_design()
    });
    click_answer(opened, || wait_editor_design(ui))
}

/// How long the solve of a design that was just loaded may take before the viewport shows it
/// (the corpus' slowest design takes about 6 s alone, more with the worker threads of a pass).
const EDITOR_DESIGN_WAIT: Duration = Duration::from_secs(45);

/// Waits until the editor's design is on the picture and no solve runs, each at most `limit`.
///
/// # Errors
///
/// Which of the two was not reached.
pub(super) fn editor_design_shown(ui: &MainWindow, limit: Duration) -> Result<(), String> {
    reach("the editor's design is on the picture", limit, || {
        ui.global::<ViewportModel>().get_shows_editor_design()
    })?;
    reach("the solve of the loaded design has ended", limit, || {
        !ui.global::<EditorModel>().get_solve_running()
    })
}

/// [`editor_design_shown`] with the time a slow design needs.
///
/// The viewport is claimed by the first solve that lands for the design (`push_viewport_owner`),
/// which for a loaded design is a background solve: until then `EditorModel.apply_named_material`
/// answers "Library" and Pin finds no solved mast. A design that is not shown or not solved in
/// this time is an error.
pub(super) fn wait_editor_design(ui: &MainWindow) -> Result<(), String> {
    editor_design_shown(ui, EDITOR_DESIGN_WAIT)
}

/// Waits for the startup scan and answers only its preview offer. A running batch or an import
/// question would be another scenario's state and must remain visible as a setup failure.
fn decline_editor_startup_offer(ctx: &Ctx<'_>) -> Result<(), String> {
    reach("the start-up scan for preview images ends", WORKER, || {
        !harness_support::startup_preview_scan_pending()
    })?;
    let batch = ctx.app.ui().global::<BatchModel>();
    let shown = || batch.get_preview_visible() || batch.get_preview_confirming();
    if !shown() {
        return Ok(());
    }
    if !batch.get_preview_visible() || !batch.get_preview_confirming()
        || batch.get_preview_offer_from_import() || batch.get_preview_offer_regenerate()
    {
        return Err("a dialog other than the startup preview offer covers the editor".to_owned());
    }
    let decline = Control::named("Not Now").inside_component("PreviewBatchDialog");
    super::overlay_states::press_until(ctx.app, decline, "the startup preview offer is declined", || !shown())
}

/// The selected fixture design loaded into the editor: by the click that selected it, or, when
/// that held back, by Load Selected.
fn editor(ctx: &mut Ctx<'_>) -> Result<(), String> {
    library(ctx)?;
    decline_editor_startup_offer(ctx)?;
    let ui = ctx.app.ui();
    if !ui.global::<EditorModel>().get_has_design() {
        ui.global::<EditorModel>().invoke_load_selected();
    }
    if wait_until(Duration::from_secs(10), || {
        ui.global::<EditorModel>().get_has_design()
    }) {
        wait_editor_design(ui)
    } else {
        Err("Load Selected did not install a design in the editor".to_owned())
    }
}

fn planner(ctx: &mut Ctx<'_>) -> Result<(), String> {
    library(ctx)?;
    ctx.app.ui().global::<RoughPlanModel>().invoke_open();
    if wait_until(Duration::from_secs(5), || {
        harness_support::rough_planner_window().is_some()
    }) {
        // The planner lists its materials once it is ready.
        reach("the Rough Planner lists its materials", WORKER, || {
            harness_support::rough_planner_window()
                .is_some_and(|w| w.global::<RoughPlanModel>().get_materials().row_count() > 0)
        })
    } else {
        Err("RoughPlanModel.open did not open the Rough Planner window".to_owned())
    }
}

/// Presses Set Baseline and checks that the Baseline held now is the one just set.
///
/// # Errors
///
/// A message with the line of the figures card when it does not say that a Baseline was set.
pub(super) fn set_baseline(ui: &MainWindow) -> Result<(), String> {
    ui.global::<BaselineModel>().invoke_set_baseline();
    reach("the Baseline just set is held", WORKER, || {
        baseline_was_set(
            &ui.global::<BaselineModel>().get_label(),
            ui.global::<EditorModel>().get_has_snapshot(),
        )
    })
    .map_err(|why| {
        let label = ui.global::<BaselineModel>().get_label();
        format!("{why} (the figures card says {label:?})")
    })
}

/// Sets the Baseline of the editor's design, then opens the Baseline compare window (what
/// "Compare Visually..." does) and waits until it is shown.
///
/// An opened design holds the Baseline of its opening; this sets a new one at the press.
///
/// # Errors
///
/// A message naming the step that did not happen.
pub(super) fn snapshot_and_open_compare(ui: &MainWindow) -> Result<(), String> {
    wait_compare_source(ui)?;
    set_baseline(ui)?;
    open_held_comparison(ui)
}

pub(super) fn wait_compare_source(ui: &MainWindow) -> Result<(), String> {
    wait_editor_design(ui)?;
    reach("the editor's own current solved design is ready to compare", WORKER, || {
        ui.global::<ViewportModel>().get_shows_editor_design()
            && !ui.global::<EditorModel>().get_solve_running()
            && harness_support::solved_masts_match_design()
    })
}

pub(super) fn open_held_comparison(ui: &MainWindow) -> Result<(), String> {
    ui.global::<CompareModel>().invoke_open_snapshot();
    if wait_until_labeled("compare-open", Duration::from_secs(10), || {
        harness_support::compare_window().is_some()
    }) {
        Ok(())
    } else {
        Err(format!(
            "CompareModel.open_snapshot did not open the compare window (Baseline held; toast: \
             {:?})",
            ui.get_toast_message()
        ))
    }
}

/// The Baseline of the loaded design compared with itself in the pop-out window.
fn compare(ctx: &mut Ctx<'_>) -> Result<(), String> {
    editor(ctx)?;
    snapshot_and_open_compare(ctx.app.ui())
}

fn help(ctx: &mut Ctx<'_>) -> Result<(), String> {
    startup(ctx)?;
    ctx.app
        .ui()
        .global::<HelpModel>()
        .invoke_open_context_help();
    if wait_until(Duration::from_secs(5), || {
        harness_support::help_window().is_some()
    }) {
        reach("the Help window is visible", WORKER, || {
            harness_support::help_window().is_some_and(|w| w.window().is_visible())
        })
    } else {
        Err("HelpModel.open_context_help did not open the Help window".to_owned())
    }
}
