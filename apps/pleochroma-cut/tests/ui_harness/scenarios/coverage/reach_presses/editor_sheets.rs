//! Targeted presses of the editor's command bar and sheets: the menus, Design Settings, the Add
//! Tier menu, the viewport banners, the status details and the Material Editor's Delete.

use super::{
    super::{
        super::dialogs,
        overlay_states::{Base, edit_tab},
        common::settle_design,
        setups::set_baseline,
        states_reach::{PIN_REFUSAL, details_warning, status_details_filled},
    },
    end_step, judged, launch, press_copies, press_for, touch, wait_cutting_rows,
};
use crate::support::{
    Ctx, HarnessApp, WindowView,
    app::pump,
    driving,
    waits::WORKER,
};
use pleochroma_cut::{
    EditorModel, MainWindow, RenderJobsModel, RetargetModel, RiChartModel, RiFieldModel,
    VerdictModel, ViewportModel, harness_effects::judges::presses::table_copy_problem,
    harness_routes::control::Control, harness_support,
};
use pleochroma_editor::solve_policy::SOLVE_CANCELLED_TEXT;
use slint::{ComponentHandle, Model, platform::Key};
use std::time::Duration;

/// The main window as a queryable view, for an effect asked while the context is busy.
fn view_of(ui: &MainWindow) -> WindowView {
    WindowView::of("MainWindow", ui)
}

/// The File menu's Copy Cutting Instructions: its copy is the cutting table as text.
fn file_menu_copy(ctx: &mut Ctx<'_>, what: &str, ui: &MainWindow) {
    let item = Control::named("Copy Cutting Instructions").kind("KitMenuItem");
    if !press_for(
        ctx,
        what,
        Control::named("File").kind("BarButton"),
        "the File menu shows its entries",
        |app| !item.find_all(&app.main_view()).is_empty(),
    ) {
        return;
    }
    let copy = press_copies(ctx, what, item, "#\tFacet");
    let rows = ui.global::<EditorModel>().get_cutting_rows().row_count();
    if let Some(why) = copy.and_then(|copy| table_copy_problem(&copy, rows)) {
        ctx.expect(false, "coverage-reach", format!("{what}: {why}"));
    }
}

/// The Solve chevron's Cancel Solve over a solve whose worker is held.
fn cancel_held_solve(ctx: &mut Ctx<'_>, what: &str, ui: &MainWindow) {
    let editor = ui.global::<EditorModel>();
    let hold = harness_support::AUTO_SOLVE_WORKERS.block();
    editor.invoke_solve();
    if !ctx.wait_for("the worker of the solve is held", WORKER, || hold.waiting() == 1) {
        return;
    }
    let item = Control::named("Cancel Solve").kind("KitMenuItem");
    if press_for(
        ctx,
        what,
        Control::named("Auto-Solve"),
        "the menu offers Cancel Solve",
        |app| !item.find_all(&app.main_view()).is_empty(),
    ) {
        press_for(ctx, what, item, "the solve is cancelled", |_| {
            !editor.get_solve_running() && editor.get_status_text() == SOLVE_CANCELLED_TEXT
        });
    }
    drop(hold);
}

/// The Baseline menu's "Compare to Baseline", with a Baseline held.
fn compare_with_baseline(ctx: &mut Ctx<'_>, what: &str, ui: &MainWindow) {
    if let Err(why) = set_baseline(ui) {
        ctx.expect(false, "coverage-reach", format!("{what}: {why}"));
    }
    pump(300);
    let item = Control::named("Compare to Baseline").kind("KitMenuItem");
    let retarget = ui.global::<RetargetModel>();
    if press_for(
        ctx,
        what,
        Control::named("Baseline"),
        "the menu offers Compare to Baseline",
        |app| !item.find_all(&app.main_view()).is_empty(),
    ) {
        press_for(ctx, what, item, "the comparison is open", |_| {
            retarget.get_compare_open()
        });
        retarget.set_compare_open(false);
        pump(200);
    }
}

/// The RI chart's Queue Material Check Set and close button.
fn ri_chart_buttons(ctx: &mut Ctx<'_>, what: &str, ui: &MainWindow) {
    // Queue Material Check Set asks for the export folder first.
    let chart = ui.global::<RiChartModel>();
    chart.invoke_open_chart();
    if !ctx.wait_for("the RI chart is open", WORKER, || chart.get_open()) {
        return;
    }
    pump(300);
    match std::env::current_dir().map(|dir| dir.join("harness_queue_exports")) {
        Ok(dir) => match std::fs::create_dir_all(&dir) {
            Ok(()) => {
                harness_support::queue_picker_path(dir.clone());
                harness_support::queue_picker_path(dir);
            }
            Err(why) => {
                ctx.expect(
                    false,
                    "coverage-reach",
                    format!("{what}: the export folder cannot be made: {why}"),
                );
            }
        },
        Err(why) => {
            ctx.expect(
                false,
                "coverage-reach",
                format!("{what}: no working directory: {why}"),
            );
        }
    }
    let jobs = ui.global::<RenderJobsModel>();
    let before = jobs.get_rows().row_count();
    press_for(
        ctx,
        what,
        Control::named("Queue Material Check Set"),
        "the check set is queued",
        |_| jobs.get_rows().row_count() > before,
    );
    harness_support::clear_picker_answers();
    if !chart.get_open() {
        chart.invoke_open_chart();
        if !ctx.wait_for("the RI chart is open again", WORKER, || chart.get_open()) {
            return;
        }
        pump(300);
    }
    press_for(
        ctx,
        what,
        Control::named("Close the chart. Escape does the same."),
        "the RI chart is closed",
        |_| !chart.get_open(),
    );
}

/// The File menu's Copy Cutting Instructions, the Solve chevron's Cancel Solve over a held solve,
/// the Baseline menu's Compare item with a Baseline held, and the RI chart's Queue Material Check
/// Set and close button.
pub(super) fn command_bar(ctx: &mut Ctx<'_>) {
    let what = "command bar";
    if !launch(ctx, Base::Design, what) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    edit_tab(ctx.app);
    let ready = wait_cutting_rows(ctx.app);
    ctx.expect(
        ready,
        "coverage-reach",
        "command bar: the template design has no cutting rows",
    );
    file_menu_copy(ctx, what, &ui);
    end_step(ctx, "File > Copy Cutting Instructions");
    cancel_held_solve(ctx, what, &ui);
    end_step(ctx, "Solve chevron, Cancel Solve");
    compare_with_baseline(ctx, what, &ui);
    end_step(ctx, "Baseline menu with a Baseline and a snapshot");
    ri_chart_buttons(ctx, what, &ui);
    end_step(ctx, "RI chart buttons");
}

/// The Design Settings sheet with the RI range typed by hand (its two fields exist only then),
/// and the Gear Remap dialog's Rounding box (shown once an index was rounded).
pub(super) fn design_settings(ctx: &mut Ctx<'_>) {
    let what = "design settings";
    if !launch(ctx, Base::Design, what) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    edit_tab(ctx.app);
    let _ = wait_cutting_rows(ctx.app);
    let ri = ui.global::<RiFieldModel>();
    if press_for(
        ctx,
        what,
        Control::named("Edit Design Settings"),
        "the typed RI range is on screen",
        |app| {
            ri.set_source_index(3);
            app.main_view().has("Lowest RI")
        },
    ) {
        pump(300);
        touch(ctx, what, "Lowest RI");
        touch(ctx, what, "Highest RI, optional");
    }
    end_step(ctx, "Design Settings, RI range typed by hand");

    let editor = ui.global::<EditorModel>();
    editor.set_gear_remap_rounded_count(1);
    editor.set_gear_remap_open(true);
    pump(400);
    // A click: the box offers a screen reader "expand" only, which gives it no keyboard.
    let credit = driving::pointer_press(ctx.app, Control::named("Rounding"));
    if judged(
        ctx,
        what,
        credit,
        "the list of the Rounding box is open",
        WORKER,
        |app| app.main_view().has("Floor"),
    ) {
        driving::stroke(ctx.app.ui().window(), Key::Escape);
    }
    editor.set_gear_remap_open(false);
    pump(200);
    end_step(ctx, "Gear Remap, Rounding");
}

/// The Add Tier menu over an empty design: Table and Culet are offered only while the design has
/// no tier of that name (every template has both).
pub(super) fn quick_add(ctx: &mut Ctx<'_>) {
    let what = "quick add tiers";
    if !launch(ctx, Base::Startup, what) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    editor.set_new_template_index(0);
    editor.set_new_dialog_open(true);
    pump(200);
    // The Empty form's create, as in the "Design place, empty design" state.
    editor.invoke_new_design_create(
        1,
        "1.5".into(),
        "1.0".into(),
        "1.5".into(),
        0,
        "96".into(),
        "8".into(),
        true,
        0,
        0,
    );
    if !ctx.wait_for("the empty design is created", Duration::from_secs(15), || {
        editor.get_has_design()
    }) {
        return;
    }
    edit_tab(ctx.app);
    if !ctx.wait_for("the empty design is solved", WORKER, || {
        !editor.get_solve_running()
    }) {
        return;
    }
    pump(400);
    let mut models = Vec::new();
    for label in ["Table", "Culet"] {
        let item = Control::named(label).kind("KitMenuItem");
        if press_for(
            ctx,
            what,
            Control::named("More Ways to Add a Tier"),
            "the Add Tier menu is open",
            |app| {
                app.main_view().controls().iter().any(|control| {
                    control.type_name == "KitMenuItem" && control.label == label
                })
            },
        ) {
            if label == "Culet" {
                let table = ctx.app.main_view().controls().into_iter()
                    .find(|control| control.type_name == "KitMenuItem" && control.label == "Table");
                ctx.expect(
                    table.is_some_and(|control| !control.enabled),
                    "tier-name-follows",
                    "Table should remain visible but disabled after adding the table tier",
                );
            }
            let before = editor.get_tiers().row_count();
            press_for(ctx, what, item, "the design has one tier more, of that name", |_| {
                let tiers = editor.get_tiers();
                tiers.row_count() == before + 1 && tiers.iter().any(|tier| tier.name == label)
            });
            if !ctx.wait_for("the added tier is solved", WORKER, || {
                !editor.get_solve_running()
            }) {
                return;
            }
            pump(400);
            let tiers = editor.get_tiers();
            let count = tiers.row_count();
            models.push((tiers, editor.get_table_rows(), count));
        }
    }
    ctx.expect(
        matches!(models.as_slice(), [first, second]
            if first.0 == second.0 && first.1 == second.1 && second.2 > first.2),
        "tier-rows-kept",
        "Adding Culet should grow the tier list while keeping both row models",
    );
    end_step(ctx, "Add Tier menu over an empty design");
}

/// How often [`press_in_banner`] shows a banner before a missing control is a finding.
const BANNER_TRIES: usize = 3;

/// Shows a banner of the design viewport with `show`, presses the `kind` labelled `label` in it
/// and waits for `effect`.
///
/// `show` writes properties the app writes too: every solve asks for a verdict, which lands after
/// a debounce and a worker and replaces a level written here (and hides a notice, when it is the
/// design's first verdict or the design changed), and the panel refresh of a solve writes
/// `can_undo`. Those writes come from worker threads in real time. A pump only runs what is
/// queued, so such a write can land between the writes here and the press.
/// So the design settles first, which waits in real time for the verdict, and a control that is
/// still missing is shown again: a late write is one event, and a control that never comes stays
/// a finding, which says what decides the two banners at that moment ([`banner_state`]). A press
/// that needed another showing leaves a note.
fn press_in_banner(
    ctx: &mut Ctx<'_>,
    what: &str,
    label: &str,
    kind: &str,
    show: &dyn Fn(),
    effect: &str,
    seen: impl FnMut(&HarnessApp) -> bool,
) -> bool {
    let ui = ctx.app.ui().clone_strong();
    let mut unsettled = None;
    let pressed = (1..=BANNER_TRIES).find_map(|showing| {
        if let Err(why) = settle_design(&ui) {
            unsettled = Some(why);
        }
        show();
        pump(300);
        driving::press(ctx.app, Control::named(label).kind(kind))
            .ok()
            .map(|credit| (showing, credit))
    });
    if let Some(why) = unsettled {
        ctx.expect(false, "coverage-reach", format!("{what}: {why}"));
    }
    let Some((showing, credit)) = pressed else {
        let state = banner_state(ctx.app);
        return ctx.expect(
            false,
            "coverage-reach",
            format!("{what}: no enabled {kind} labelled {label:?} is showing ({state})"),
        );
    };
    if showing > 1 {
        ctx.report.note(format!(
            "coverage reach: {what}: {label:?} was pressed at showing {showing} of its banner"
        ));
    }
    judged(ctx, what, Ok(credit), effect, WORKER, seen)
}

/// What decides the two banners of the design viewport, in words for a finding.
///
/// The notice shows while `vanish_notice_shown` holds and the problem banner does not show. The
/// problem banner shows for a failed solve or a Problem verdict (level 2) that is not out of
/// date, unless its cross hid it or a solve runs. Neither shows while the picture is not the
/// editor's design, view owner 1 (`ui/components/solid_viewport/vanish_notice.slint`,
/// `problem_banner.slint`, `banners.slint`).
fn banner_state(app: &HarnessApp) -> String {
    let ui = app.ui();
    let verdict = ui.global::<VerdictModel>();
    let editor = ui.global::<EditorModel>();
    format!(
        "notice shown {}, verdict level {}, out of date {}, problem banner hidden {}, \
         solve state {:?}, solve running {}, can undo {}, editor enabled {}, view owner {}",
        verdict.get_vanish_notice_shown(),
        verdict.get_level(),
        verdict.get_stale(),
        verdict.get_problem_banner_hidden(),
        editor.get_solve_state(),
        editor.get_solve_running(),
        editor.get_can_undo(),
        editor.get_enabled(),
        ui.global::<ViewportModel>().get_view_owner(),
    )
}

/// The design viewport's two banners over an edited design (their Undo buttons need an edit to take
/// back): the vanished-facet notice, then the problem banner, each with its Undo and its cross
/// and each shown by the properties the verdict presenter writes ([`press_in_banner`]).
pub(super) fn edit_banners(ctx: &mut Ctx<'_>) {
    let what = "design viewport banners";
    if !launch(ctx, Base::Edited, what) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let verdict = ui.global::<VerdictModel>();
    edit_tab(ctx.app);
    // The problem banner has the slot before the notice (`VanishNoticeState.shown`), and it
    // shows for a design with a Problem once the verdict has landed, which every showing waits
    // for. The app remembers a closed problem banner for the problem it words, so a showing of
    // the notice closes that banner first.
    let show_notice = || {
        verdict.invoke_problem_banner_dismiss();
        verdict.set_vanish_notice_text("This cut away Pavilion Main.".into());
        verdict.set_vanish_notice_tier(0);
        verdict.set_vanish_notice_tier_label("Pavilion Main".into());
        verdict.set_vanish_notice_shown(true);
    };
    // The base's edit is taken back by the notice's Undo.
    let edited = harness_support::editor_design_dump();
    press_in_banner(
        ctx,
        what,
        "Undo",
        "KitButton",
        &show_notice,
        "the edit is taken back and can be done again",
        |_| {
            edited.is_some()
                && harness_support::editor_design_dump() != edited
                && editor.get_can_redo()
        },
    );
    ctx.wait_for("the design is solved after Undo", WORKER, || {
        !editor.get_solve_running()
    });
    pump(400);

    // The notice's cross hides it. A cross that is not showing is a finding with the state that
    // decides the two banners.
    press_in_banner(
        ctx,
        what,
        "Dismiss",
        "KitIconButton",
        &show_notice,
        "the notice is hidden",
        |_| !verdict.get_vanish_notice_shown(),
    );

    // The problem banner takes the notice's place while the verdict is a Problem. An out-of-date
    // verdict does not hold the banner up (`ProblemBannerState.shown`), so the mark is cleared
    // with the level, and the cross of an earlier press is taken back (the notice's showings
    // pressed it). The app still remembers that cross and hides the banner again with its next
    // verdict; a showing that loses the banner that way is shown again.
    let show_problem = || {
        verdict.set_vanish_notice_shown(false);
        verdict.set_problem_banner_hidden(false);
        verdict.set_level(2);
        verdict.set_stale(false);
    };
    // A new edit, so that Undo Last Change has one to take back.
    let unedited = harness_support::editor_design_dump();
    let nudged = dialogs::nudge_first_tier(&ui);
    ctx.expect(
        nudged,
        "coverage-reach",
        "design viewport banners: tier 0 could not be edited",
    );
    press_in_banner(
        ctx,
        what,
        "Undo Last Change",
        "KitButton",
        &show_problem,
        "the design is as before the edit",
        |_| harness_support::editor_design_dump() == unedited,
    );
    ctx.wait_for("the design is solved after Undo Last Change", WORKER, || {
        !editor.get_solve_running()
    });
    pump(400);

    // The banner's cross hides it.
    press_in_banner(
        ctx,
        what,
        "Hide This Message",
        "KitIconButton",
        &show_problem,
        "the problem banner is hidden",
        |_| verdict.get_problem_banner_hidden(),
    );
    end_step(ctx, "Design viewport banners");
}

/// The warning line of the status strip's Details popup, which is a button that selects the tier
/// the warning is about.
///
/// The line is pressed by its label right after the popup opens. A line that is not there is a
/// finding.
pub(super) fn status_details_warning(ctx: &mut Ctx<'_>) {
    let what = "status details warning";
    if !launch(ctx, Base::Design, what) {
        return;
    }
    let mark = harness_support::message_mark();
    if let Err(why) = status_details_filled(ctx.app) {
        ctx.expect(false, "coverage-reach", why);
        return;
    }
    ctx.expect_message(mark, "warning", PIN_REFUSAL);
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let Some((warning, tier)) = details_warning(&ui) else {
        ctx.expect(
            false,
            "coverage-reach",
            format!("{what}: the design has no warning"),
        );
        return;
    };
    editor.set_selected_tier_index(-1);
    pump(250);
    press_for(
        ctx,
        what,
        Control::named(&warning),
        "the warning's tier is selected and the popup is closed",
        |_| editor.get_selected_tier_index() == tier && !view_of(&ui).has("Pin Tier #1"),
    );
    end_step(ctx, "Status details warning");
}

/// The Material Editor's Delete: enabled for the stored material the editor was opened on. The
/// press opens the confirmation and deletes nothing.
pub(super) fn material_delete(ctx: &mut Ctx<'_>) {
    const PROBE: &str = "Delete Probe";
    let what = "material editor delete";
    if !launch(ctx, Base::Design, what) {
        return;
    }
    edit_tab(ctx.app);
    let ui = ctx.app.ui().clone_strong();
    let values = crate::support::material_editor::Values::default();
    let opened = crate::support::material_editor::save_new(&ui, PROBE, &values)
        && crate::support::material_editor::open_on(&ui, PROBE);
    if !ctx.expect(opened, "fixtures", "the editor did not open on a stored material") {
        return;
    }
    pump(300);
    let delete = Control::named("Delete").inside_component("MaterialEditorDialog");
    if let Err(why) = driving::scroll_to(ctx.app, "MaterialEditorDialog", delete) {
        ctx.expect(false, "coverage-reach", format!("{what}: {why}"));
    }
    let viewport = ui.global::<ViewportModel>();
    let listed = || {
        viewport
            .get_material_options()
            .iter()
            .any(|name| name == PROBE)
    };
    let asking = |app: &HarnessApp| {
        app.main_view()
            .root
            .query_descendants()
            .match_inherits("ConfirmActionDialog")
            .find_first()
            .is_some()
    };
    if press_for(
        ctx,
        what,
        Control::named("Delete").kind("ActionButton"),
        "the delete question is open and the material is still there",
        |app| asking(app) && listed(),
    ) {
        press_for(
            ctx,
            what,
            Control::named("Cancel").inside_component("ConfirmActionDialog"),
            "the question is closed and the material is still there",
            |app| !asking(app) && listed(),
        );
    }
    end_step(ctx, "Material Editor, Delete");
}
