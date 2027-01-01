//! Targeted presses for controls that no click-through state shows enabled (`coverage` gate:
//! elements).
//!
//! Each piece builds the one state a control needs (a design open in the editor behind the Files
//! tab, the side panel folded to its rail, a library design held view-only, a schedule longer than
//! the step strip, a remote design, a paused job, a typed RI range ...),
//! presses or touches the control through its accessible label and waits for what the press is
//! for. A control that is not there, or not enabled, is a `coverage-reach` finding that names
//! it, so a renamed label shows up here and not only at the gate.
//!
//! A press that the app must refuse names the sentence it expects (`press_refused`). Any other
//! warning or error, a panic, a file dialog nobody answered and a copy nobody asked for are
//! findings.

use super::{
    super::{Piece, existing_install, main_window},
    overlay_states::{
        Base, NONE, Scope, State, edit_tab, open_cutting_mode, open_popup,
    },
    overlays,
    setups::wait_editor_design,
    state_pieces,
};
use crate::support::{
    Ctx, HarnessApp, Skip,
    app::{pump, wait_until},
    driving, library_designs, reach,
    driving::wheel_in,
    waits::WORKER,
};
use editor_sheets::{
    command_bar, design_settings, edit_banners, material_delete, quick_add,
    status_details_warning,
};
use helpers::{pointer_copy, press_copies, press_opens, report_unasked_captures};
pub(super) use helpers::{check_shortcuts_copy, copies_within, end_step, judged, opens_within, press_for, press_refused};
use inspector::{
    optimize_keep_look, optimize_run, preform_revert, tier_form, tune_order, variant_menu,
};
use jobs::{planner_unit, render_jobs};
use panes::{edit_pane_switch, side_panel};
use panels::{
    figures_help, held_library_design, preferences_machine, preferences_path_cache, remote_pairing,
    stone_tab,
};
use pleochroma_cut::{
    CuttingModeModel, EditorModel, FileItem, LibraryModel, MainWindow,
    harness_effects::judges::{
        presses::table_copy_problem,
        scrolling::{Scrolled, walk_to},
    },
    harness_routes::control::Control as RouteControl,
    harness_support,
};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::time::Duration;
use uiprobe::AccessibleRole;

mod editor_sheets;
mod header_web;
mod helpers;
mod inspector;
mod jobs;
mod panels;
mod panes;

/// A piece name and its body.
type Reach = (&'static str, fn(&mut Ctx<'_>));

/// The pieces of this file: `coverage_reach:<name>` per targeted pass, and the header menu states
/// (`overlay:reach-header:<state>`).
pub fn pieces() -> Vec<Piece> {
    let reaches: [Reach; 25] = [
        ("files tab", files_tab),
        ("cutting step strip", cutting_strip),
        ("cutting table", cutting_table),
        ("edit pane switch", edit_pane_switch),
        ("side panel", side_panel),
        ("library design held view-only", held_library_design),
        ("command bar menus", command_bar),
        ("design settings", design_settings),
        ("optimize run settings", optimize_run),
        ("optimize keep look", optimize_keep_look),
        ("preform revert", preform_revert),
        ("tier form", tier_form),
        ("tune order", tune_order),
        ("variant menu", variant_menu),
        ("quick add tiers", quick_add),
        ("design viewport banners", edit_banners),
        ("status details warning", status_details_warning),
        ("material editor delete", material_delete),
        ("stone tab", stone_tab),
        ("preferences path cache", preferences_path_cache),
        ("preferences faceting machine", preferences_machine),
        ("remote pairing link", remote_pairing),
        ("render jobs", render_jobs),
        ("planner inclusions", planner_unit),
        ("figures help popover", figures_help),
    ];
    let mut all = state_pieces("reach-header", existing_install, header_states);
    all.push(Piece::new(
        format!("overlay:reach-header:{}", header_web::STATE),
        existing_install,
        header_web::run,
    ));
    for (name, run) in reaches {
        all.push(Piece::new(
            format!("coverage_reach:{name}"),
            existing_install,
            run,
        ));
    }
    all
}

// ---------------------------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------------------------

/// Waits until the editor's design is on the picture and solved; a finding when it does not get
/// there.
fn design_settled(ctx: &mut Ctx<'_>, what: &str) -> bool {
    let ui = ctx.app.ui().clone_strong();
    match wait_editor_design(&ui) {
        Ok(()) => true,
        Err(why) => ctx.expect(false, "coverage-reach", format!("{what}: {why}")),
    }
}

/// Relaunches the app into `base` at the tall size of the click-through passes (a control
/// scrolled out of a `ScrollView` is not enumerated). A failed launch is a finding.
fn launch(ctx: &mut Ctx<'_>, base: Base, what: &str) -> bool {
    match overlays::launch_base(&mut *ctx.app, ctx.profile, &ctx.seed, base) {
        Ok(()) => {
            ctx.app.set_size(overlays::TALL.0, overlays::TALL.1);
            pump(200);
            true
        }
        Err(message) => {
            ctx.report
                .add_simple("-", "launch", format!("{what}: cannot start: {message}"));
            false
        }
    }
}

/// Touches the enabled field, slider, spin box or combo box labelled `label` of the main window
/// with [`driving::touch`] or [`driving::touch_combo`]. A missing one and one that cannot be moved
/// and put back are findings.
fn touch(ctx: &mut Ctx<'_>, what: &str, label: &str) -> bool {
    let view = ctx.app.main_view();
    let found = view.controls().into_iter().find(|control| {
        control.enabled
            && control.label == label
            && matches!(
                control.role,
                AccessibleRole::TextInput
                    | AccessibleRole::Slider
                    | AccessibleRole::Spinbox
                    | AccessibleRole::Combobox
            )
    });
    let Some(control) = found else {
        return ctx.expect(
            false,
            "coverage-reach",
            format!("{what}: no enabled field, slider, spin or combo box {label:?} is showing"),
        );
    };
    let worked = if matches!(control.role, AccessibleRole::Combobox) {
        driving::touch_combo(&view, ctx.app.ui().window(), &control)
    } else {
        driving::touch(&view.root, &control)
    };
    pump(150);
    match worked {
        Ok(()) => true,
        Err(why) => ctx.expect(false, "coverage-reach", format!("{what}: {why}")),
    }
}

/// The Preferences dialog's component name.
const PREFERENCES: &str = "PreferencesDialog";

/// Walks the pane until the legacy predicate matches a visible control.
fn scroll_to_control(app: &HarnessApp, scope: &str, wanted: impl Fn(&str) -> bool) -> bool {
    walk_to(&mut ReachScroll { app, scope, wanted })
}

struct ReachScroll<'a, F> {
    app: &'a HarnessApp,
    scope: &'a str,
    wanted: F,
}

impl<F: Fn(&str) -> bool> Scrolled for ReachScroll<'_, F> {
    fn shows(&self) -> bool {
        self.app.main_view().controls().iter().any(|control| {
            control.width > 0.0 && control.height > 0.0 && (self.wanted)(&control.label)
        })
    }

    fn turn(&mut self, delta: f32) -> bool {
        wheel_in(self.app, self.scope, delta).is_ok()
    }
}

/// Presses `control` with the file dialog cancelled and waits until the app has asked for a file.
/// A press that asks for none is a finding.
///
/// A sheet asks only after a background solve, and perhaps after the traced RI range, so the
/// wait is in real time.
fn press_asks_for_file(ctx: &mut Ctx<'_>, what: &str, control: RouteControl<'_>) -> bool {
    asks_for_file_within(ctx, what, control, WORKER)
}

/// Clears the cancel answer when a checked press ends early or unwinds.
struct ClearPickerAnswers;

impl Drop for ClearPickerAnswers {
    fn drop(&mut self) {
        harness_support::clear_picker_answers();
    }
}

/// [`press_asks_for_file`] with the wait as a parameter.
pub(super) fn asks_for_file_within(
    ctx: &mut Ctx<'_>,
    what: &str,
    control: RouteControl<'_>,
    limit: Duration,
) -> bool {
    harness_support::clear_picker_answers();
    let cleanup = ClearPickerAnswers;
    harness_support::queue_picker_cancel();
    let credit = match driving::press(ctx.app, control) {
        Ok(credit) => credit,
        Err(why) => return ctx.expect(false, "coverage-reach", format!("{what}: {why}")),
    };
    let asked = reach("a file is asked for", limit, || {
        harness_support::pending_picker_answers() == 0
    });
    credit.judge(asked.is_ok());
    if let Err(why) = &asked {
        let label = control.label();
        ctx.expect(false, "coverage-reach", format!("{what}: {label}: {why}"));
    }
    // The cancelled dialog's answer is handled before the queue is emptied.
    pump(300);
    drop(cleanup);
    asked.is_ok()
}

/// Waits (real time, up to 20 s) until the open design is solved and its cutting rows exist.
fn wait_cutting_rows(app: &HarnessApp) -> bool {
    let editor = app.ui().global::<EditorModel>();
    let ready = wait_until(Duration::from_secs(20), || {
        !editor.get_solve_running() && editor.get_cutting_rows().row_count() > 0
    });
    pump(300);
    ready
}

// ---------------------------------------------------------------------------------------------
// The header's Design Actions Menu
// ---------------------------------------------------------------------------------------------

/// Waits (real time, up to 10 s) until the selected library design's details are in the header.
/// They are read on a worker after the row is selected, and the header shows its actions
/// ("Export .asc", "More Actions") only for a design with a title.
pub(super) fn wait_design_detail(a: &HarnessApp) -> Result<(), String> {
    let library = a.ui().global::<LibraryModel>();
    reach(
        "the design's details are in the header",
        Duration::from_secs(10),
        || !library.get_current_detail().title.is_empty(),
    )?;
    pump(300);
    Ok(())
}

/// Opens the header's "..." menu once the selected design's details are showing.
pub(super) fn open_design_actions(a: &HarnessApp) -> Result<(), String> {
    wait_design_detail(a)?;
    open_popup(a, RouteControl::named("More Actions"))?;
    pump(250);
    Ok(())
}

fn header_states() -> Vec<State> {
    vec![
        State {
            // "Delete This Design" closes the menu; the main window asks "Delete Design?" in a
            // dialog.
            name: "Header, Design Actions Menu, delete question",
            base: Base::Library,
            scope: Scope::Component("ConfirmActionDialog"),
            deny: NONE,
            expects: &[],
            open: |a| {
                open_design_actions(a)?;
                let credit = driving::press(a, RouteControl::named("Delete This Design"))?;
                // The question is asked over the write queue of the library.
                let asked = reach(
                    "the question about deleting the design is open",
                    WORKER,
                    || a.ui().global::<EditorModel>().get_write_confirm_open(),
                );
                credit.judge(asked.is_ok());
                asked?;
                pump(250);
                Ok(())
            },
        },

    ]
}

// ---------------------------------------------------------------------------------------------
// Files tab and Cutting Instructions
// ---------------------------------------------------------------------------------------------

/// The link of the made-up file card that has one.
const FILE_LINK: &str = "https://example.invalid/harness.asc";

/// One made-up file card: two cards share a name and differ by id and link.
fn attached_file(id: &str, url: &str) -> FileItem {
    FileItem {
        id: id.into(),
        name: "diagram.gem".into(),
        url: url.into(),
        size_str: "1.0 KB".into(),
    }
}

/// The Files & Downloads place with the selected design open in the editor (the "Make" exports need
/// it) and two files of one name. Only the second has a link, so the one Open and Copy URL that
/// are on are the second card's (an imported file has no link).
fn files_tab(ctx: &mut Ctx<'_>) {
    let what = "files tab";
    if !launch(ctx, Base::Library, what) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    // The base's click opened the selected design for editing; Load Selected stands in when the
    // click held back.
    if !editor.get_has_design() {
        editor.invoke_load_selected();
    }
    if !ctx.wait_for(
        "a design is installed in the editor by the click or by Load Selected",
        Duration::from_secs(20),
        || editor.get_has_design(),
    ) {
        return;
    }
    if !design_settled(ctx, what) {
        return;
    }
    main_window::select_top_tab_model(ctx.app, 2);
    let library = ui.global::<LibraryModel>();
    // The details arrive first; arriving later, they would replace the made-up files.
    if !ctx.wait_for(
        "the design lists an attached file",
        Duration::from_secs(10),
        || library.get_current_files().row_count() > 0,
    ) {
        return;
    }
    let files = vec![attached_file("11", ""), attached_file("12", FILE_LINK)];
    library.set_current_files(ModelRc::new(VecModel::from(files)));
    pump(300);
    press_opens(ctx, what, RouteControl::named("Open").kind("KitButton"), FILE_LINK);
    press_copies(
        ctx,
        what,
        RouteControl::named("Copy URL").kind("KitIconButton"),
        FILE_LINK,
    );
    for label in [
        "Cutting Sheet (PDF)...",
        "Edited .asc...",
        ".gcs...",
    ] {
        // Slint reports the element type of a cell by its own component, not by the button it
        // inherits.
        press_asks_for_file(ctx, what, RouteControl::named(label).kind("MakeCell"));
    }
    end_step(ctx, "Files tab with a design open in the editor");
}

/// The published design with a schedule longer than the step strip.
const LONG_DESIGN: &str = "For Fun";

/// Cutting mode on the fixture with the most tiers: above 20 steps the strip shows a window of
/// 18 with an "Earlier Steps" and a "Later Steps" cell. Needs the published design "For Fun";
/// without it the piece is skipped, and the report says so.
fn cutting_strip(ctx: &mut Ctx<'_>) {
    let what = "cutting step strip";
    report_unasked_captures(ctx, "capture before the Cutting Mode fixture");
    let held = library_designs()
        .iter()
        .any(|design| design.title == LONG_DESIGN);
    if let Some(skip) = Skip::for_missing(&[(LONG_DESIGN, held)]) {
        ctx.skip(skip);
        return;
    }
    if !launch(ctx, Base::Library, what) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    let row = library
        .get_diagram_list()
        .iter()
        .find(|row| row.title.as_str().contains(LONG_DESIGN));
    let Some(row) = row else {
        ctx.expect(
            false,
            "coverage-reach",
            "cutting step strip: the library does not list \"For Fun\"",
        );
        return;
    };
    library.invoke_select_diagram(row.id);
    // Load Selected needs the row's committed detail (selected, its current detail and its
    // revision); the selection alone is not enough.
    if !ctx.wait_for(
        "the row of \"For Fun\" is the committed one",
        Duration::from_secs(10),
        || {
            library.get_selected_entry_id() == row.id
                && library.get_current_detail().id == row.id
                && !library.get_detail_revision().is_empty()
        },
    ) {
        return;
    }
    pump(400);
    let editor = ui.global::<EditorModel>();
    editor.invoke_load_selected();
    // The base's click opened the first row for editing, so a design is there before this row's
    // lands: the wait is for the long schedule, which only this row has.
    let loaded = wait_until(Duration::from_secs(30), || {
        editor.get_has_design() && editor.get_cutting_rows().row_count() > 20
    });
    if !ctx.expect(
        loaded,
        "coverage-reach",
        "cutting step strip: Load Selected installed no design with a long schedule in the editor",
    ) {
        return;
    }
    if !design_settled(ctx, what) {
        return;
    }
    edit_tab(ctx.app);
    if let Err(why) = open_cutting_mode(ctx.app) {
        ctx.expect(false, "coverage-reach", why);
        return;
    }
    report_unasked_captures(ctx, "opening For Fun in Cutting Mode");
    let cutting = ui.global::<CuttingModeModel>();
    let steps = cutting.get_schedule().row_count();
    if !ctx.expect(
        steps > 20,
        "coverage-reach",
        format!(
            "cutting step strip: the schedule has {steps} step(s); the strip shows its window only above 20"
        ),
    ) {
        return;
    }
    for (label, earlier) in [("Earlier Steps", true), ("Later Steps", false)] {
        // Step 11: the window starts after the first step and ends before the last.
        cutting.invoke_jump_to(10);
        pump(400);
        let before = cutting.get_step_index();
        press_for(
            ctx,
            what,
            RouteControl::named(label),
            "the strip moves to another step",
            |_| {
                let now = cutting.get_step_index();
                if earlier {
                    (0..before).contains(&now)
                } else {
                    now > before
                }
            },
        );
        end_step(ctx, label);
    }
}

/// A window width at which the cutting table is at least 1000 px wide beside the open library
/// list, so that its step panel shows.
const STEP_PANEL_WIDTH: u32 = 1800;

/// "Copy Step" of the step panel: the copy names a facet and the angle of the first cutting row.
fn copy_step(ctx: &mut Ctx<'_>, what: &str, ui: &MainWindow) {
    let rows = ui.global::<EditorModel>().get_cutting_rows();
    let angle = rows.row_data(0).map(|row| row.angle);
    let control = RouteControl::named("Copy Step").kind("KitButton");
    if let Some(copy) = press_copies(ctx, what, control, "Facet: ") {
        ctx.expect(
            angle.is_some_and(|angle| copy.contains(angle.as_str())),
            "coverage-reach",
            format!("{what}: Copy Step copied another angle than the first cutting row holds"),
        );
    }
}

/// "Open in Design" of the step panel: the Design place with the tier of the step selected.
fn open_in_design(ctx: &mut Ctx<'_>, what: &str, ui: &MainWindow) {
    let rows = ui.global::<EditorModel>().get_cutting_rows();
    let tier = rows.row_data(0).map(|row| row.table_row);
    press_for(
        ctx,
        what,
        RouteControl::named("Open in Design").kind("KitButton"),
        "the Design place shows the tier of the step",
        |app| {
            let selected = app.ui().global::<EditorModel>().get_selected_tier_index();
            app.ui().get_active_tab() == 0 && tier == Some(selected)
        },
    );
}

fn select_first_cutting_step(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let rows = ui.global::<EditorModel>().get_cutting_rows();
    let Some(row) = rows.row_data(0) else {
        return ctx.expect(false, "coverage-reach", "there is no cutting row to select and copy");
    };
    let label = format!("Step {}: facet {}", row.order_idx + 1, row.code);
    let control = RouteControl::starting(&label).role(AccessibleRole::ListItem)
        .inside_component("CuttingTableView");
    let prefix = format!("Facet: {}, Angle: {}, Index: ", row.code, row.angle);
    pointer_copy(ctx, "selecting and copying the first cutting step", control, &prefix).is_some()
}

fn open_cutting_note(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let editor = ui.global::<EditorModel>();
    let Some(row) = editor.get_cutting_rows().row_data(0) else {
        ctx.expect(false, "coverage-reach", "there is no first cutting instruction");
        return;
    };
    editor.set_selected_tier_index(-1);
    pump(100);
    let label = format!("Open {} in Design", row.code);
    let control = RouteControl::named(&label).id("CuttingTableView::note-cell");
    let credit = match driving::pointer_press(ctx.app, control) {
        Ok(credit) => credit.drives("CuttingTableModel.open_tier"),
        Err(why) => {
            ctx.expect(false, "coverage-reach", why);
            return;
        }
    };
    credit.judge(ctx.wait_for("the note opens its exact authored tier", WORKER, || {
        ui.get_active_tab() == 0 && editor.get_selected_tier_index() == row.table_row
    }));
}

/// The Cutting Instructions tab over a design open in the editor: Print / PDF, the step panel's two
/// buttons (the panel shows the row a pointer click picked), Start Cut Mode, and the icon buttons
/// of the narrow layout.
fn cutting_table(ctx: &mut Ctx<'_>) {
    let what = "cutting table";
    if !launch(ctx, Base::Design, what) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let ready = wait_cutting_rows(ctx.app);
    ctx.expect(
        ready,
        "coverage-reach",
        "cutting table: the template design has no cutting rows",
    );
    main_window::select_top_tab_model(ctx.app, 1);
    pump(300);
    press_asks_for_file(
        ctx,
        what,
        RouteControl::named("Print / PDF...").kind("KitButton"),
    );

    // The step panel ("Selected Step") shows from a table width of 1000 px; beside the open
    // library list the table is narrower than that in the 1366 px window.
    ctx.app.set_size(STEP_PANEL_WIDTH, overlays::TALL.1);
    pump(300);
    main_window::select_top_tab_model(ctx.app, 1);
    pump(300);
    if select_first_cutting_step(ctx, &ui) {
        copy_step(ctx, what, &ui);
        open_in_design(ctx, what, &ui);
    }
    main_window::select_top_tab_model(ctx.app, 1);
    pump(300);
    open_cutting_note(ctx, &ui);
    end_step(ctx, "Cutting Instructions, the step panel");

    // The narrow layout: under 520 px the first two buttons are icon buttons.
    main_window::select_top_tab_model(ctx.app, 1);
    let mut narrow = false;
    for width in [900_u32, 720, 600, 480] {
        ctx.app.set_size(width, overlays::TALL.1);
        pump(300);
        narrow =
            ctx.app.main_view().controls().iter().any(|control| {
                control.type_name == "KitIconButton" && control.label == "Copy as Text"
            });
        if narrow {
            break;
        }
    }
    if ctx.expect(
        narrow,
        "coverage-reach",
        "cutting table: no window width down to 480 px showed the icon buttons of the narrow layout",
    ) {
        let control = RouteControl::named("Copy as Text").kind("KitIconButton");
        let copy = press_copies(ctx, what, control, "#\tFacet");
        let rows = ui.global::<EditorModel>().get_cutting_rows().row_count();
        if let Some(why) = copy.and_then(|copy| table_copy_problem(&copy, rows)) {
            ctx.expect(false, "coverage-reach", format!("{what}: {why}"));
        }
        press_asks_for_file(
            ctx,
            what,
            RouteControl::named("Print / PDF...").kind("KitIconButton"),
        );
    }
    ctx.app.set_size(overlays::TALL.0, overlays::TALL.1);
    pump(300);

    let cutting = ui.global::<CuttingModeModel>();
    if press_for(
        ctx,
        what,
        RouteControl::named("Start Cut Mode").kind("KitButton"),
        "cutting mode has its first page",
        |_| cutting.get_open() && !cutting.get_busy() && cutting.get_step_count() > 0,
    ) {
        cutting.invoke_close();
        pump(300);
    }
    end_step(ctx, "Cutting Instructions over a design open in the editor");
}

/// The hint (and accessible label) of the side panel's fold button.
pub(super) const FOLD_PANEL: &str = "Fold the panel away to its rail: the picture takes the room";
