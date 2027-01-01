//! Scenarios: the overlay table and the main window's overlays (editor, library and data-free
//! ones) and the update notice.

mod sections;
mod walking;

pub(in crate::scenarios) use self::walking::{click_backdrop, open_overlay};
pub(super) use self::walking::{run_overlay, run_overlays};

use self::sections::{narrow_side_panel, preferences_updates_section};
use super::job_overlays::{job_dialog_overlays, queue_jobs, ri_batch_overlays, ri_chart_overlays};
use super::press_last_or_report;
use crate::scenarios::editor::{Card, template_design};
use crate::support::{
    self, Ctx, HarnessApp,
    app::pump,
    waits::WORKER,
};
use pleochroma_cut::{
    harness_effects::judges::dialogs::{gear_remap_problem, metadata_problem, other_gear},
    BatchModel, CommandPaletteModel, CuttingModeModel, DesignSheetModel, EditorModel, ExportModel,
    HelpModel, JobEditModel, LibraryModel, MainWindow, PreferencesModel, RawTextModel,
    RemoteWorkerModel, RenderJobsModel, RetargetModel, ShortcutsModel, SweepModel, TiltModel,
    TutorialsModel, UpdateModel, ViewportModel, harness_support,
};
use slint::{
    ComponentHandle, LogicalPosition, Model,
    platform::WindowEvent,
};
use std::time::Duration;
use uiprobe::AccessibleRole;

// ---------------------------------------------------------------------------------------------
// The overlay table
// ---------------------------------------------------------------------------------------------

/// One overlay of the main window and how to drive it.
pub(in crate::scenarios) struct Overlay {
    /// Name used in findings.
    pub(in crate::scenarios) name: &'static str,
    /// The type name of the dialog's root; empty for a surface that is no `ModalScope`.
    pub(in crate::scenarios) component: &'static str,
    /// Its normal route: the callback or function its button calls, or its flag where the button
    /// does nothing else. The error says why the route did not get there.
    pub(in crate::scenarios) open: fn(&MainWindow) -> Result<(), String>,
    /// Its open flag.
    pub(in crate::scenarios) is_open: fn(&MainWindow) -> bool,
    /// Closes it behind a failed test so later checks start clean.
    pub(in crate::scenarios) force_close: fn(&MainWindow),
    /// Close/cancel buttons, as label prefixes in order of preference; empty: none exists.
    pub(in crate::scenarios) close_buttons: &'static [&'static str],
}

/// An overlay that is a boolean property of a global: `get` reads it, `set(true)` opens it.
macro_rules! flag_overlay {
    ($name:expr, $component:expr, $model:ty, $get:ident, $set:ident, $buttons:expr) => {
        flag_overlay!($name, $component, $model, $get, $set, $buttons, |ui: &MainWindow| {
            ui.global::<$model>().$set(true);
            Ok(())
        })
    };
    ($name:expr, $component:expr, $model:ty, $get:ident, $set:ident, $buttons:expr, $open:expr) => {
        Overlay {
            name: $name,
            component: $component,
            open: $open,
            is_open: |ui: &MainWindow| ui.global::<$model>().$get(),
            force_close: |ui: &MainWindow| ui.global::<$model>().$set(false),
            close_buttons: $buttons,
        }
    };
}

/// Opens the Gear Remap dialog as the design sheet does, by asking for another gear, and checks
/// that it shows that step.
fn open_gear_remap(ui: &MainWindow) -> Result<(), String> {
    let (teeth, _) = harness_support::editor_tiers().ok_or("there is no design in the editor")?;
    let to = other_gear(teeth);
    let from = i32::try_from(teeth).map_err(|error| error.to_string())?;
    let editor = ui.global::<EditorModel>();
    editor.invoke_gear_apply(to.to_string().into());
    support::reach("the Gear Remap dialog opens", Duration::from_secs(5), || {
        editor.get_gear_remap_open()
    })?;
    let shown = (
        editor.get_gear_remap_from_gear(),
        editor.get_gear_remap_to_gear(),
    );
    let rows = editor.get_gear_remap_rows().row_count();
    gear_remap_problem(shown, rows, (from, to)).map_or(Ok(()), Err)
}

/// Opens the Material Editor by the function its button calls, which reads the values again.
fn open_material_editor(ui: &MainWindow) -> Result<(), String> {
    let viewport = ui.global::<ViewportModel>();
    viewport.invoke_open_material_editor();
    support::reach("the Material Editor opens", WORKER, || {
        viewport.get_material_editor_open()
    })
}

/// Opens the metadata editor for the first library design, as its button does, and checks that
/// it holds that design.
pub(in crate::scenarios) fn open_metadata_editor(ui: &MainWindow) -> Result<(), String> {
    let library = ui.global::<LibraryModel>();
    let row = library
        .get_diagram_list()
        .row_data(0)
        .ok_or("the library lists no design")?;
    library.invoke_select_diagram(row.id);
    support::reach("the design is selected", WORKER, || {
        library.get_selected_entry_id() == row.id
    })?;
    library.invoke_open_metadata_editor();
    support::reach("the metadata editor opens", WORKER, || {
        library.get_metadata_editor_open()
    })?;
    metadata_problem(library.get_metadata_editor_seed().id, row.id).map_or(Ok(()), Err)
}

/// The overlays that need a design in the editor.
fn editor_overlays() -> Vec<Overlay> {
    let mut overlays = vec![
        flag_overlay!(
            "New Design",
            "NewDesignDialog",
            EditorModel,
            get_new_dialog_open,
            set_new_dialog_open,
            &["Cancel"]
        ),
        flag_overlay!(
            "Retarget",
            "RetargetDialog",
            RetargetModel,
            get_is_open,
            set_is_open,
            &["Cancel", "Close"],
            |ui: &MainWindow| {
                ui.global::<RetargetModel>().invoke_open();
                Ok(())
            }
        ),
        flag_overlay!(
            "Gear remap",
            "GearRemapDialog",
            EditorModel,
            get_gear_remap_open,
            set_gear_remap_open,
            &["Cancel"],
            open_gear_remap
        ),
        flag_overlay!(
            "Material editor",
            "MaterialEditorDialog",
            ViewportModel,
            get_material_editor_open,
            set_material_editor_open,
            &["Cancel"],
            open_material_editor
        ),
        flag_overlay!(
            "Performance graph",
            "PerformanceGraphDialog",
            TiltModel,
            get_dialog_open,
            set_dialog_open,
            &["Close"],
            |ui: &MainWindow| {
                ui.global::<TiltModel>().invoke_toggle_dialog();
                Ok(())
            }
        ),
        flag_overlay!(
            "Anchor explainer",
            "AnchorExplainer",
            EditorModel,
            get_anchor_explainer_open,
            set_anchor_explainer_open,
            &["Got It"]
        ),
        flag_overlay!(
            "Edit as Text",
            "RawTextDialog",
            RawTextModel,
            get_is_open,
            set_is_open,
            &["Close", "Cancel"],
            |ui: &MainWindow| {
                ui.global::<RawTextModel>().invoke_open();
                Ok(())
            }
        ),
        flag_overlay!(
            "Angle Sweep",
            "SweepDialog",
            SweepModel,
            get_dialog_open,
            set_dialog_open,
            &["Close the angle sweep", "Close"],
            |ui: &MainWindow| {
                ui.global::<SweepModel>().invoke_open_dialog();
                Ok(())
            }
        ),
    ];
    overlays.extend(cutting_sheet_and_export_overlays());
    overlays
}

/// Cutting mode, the Design sheet and the Export dialog, the last of the editor's overlays.
fn cutting_sheet_and_export_overlays() -> Vec<Overlay> {
    vec![
        flag_overlay!(
            "Cutting mode",
            "",
            CuttingModeModel,
            get_open,
            set_open,
            &["Close"],
            |ui: &MainWindow| {
                ui.global::<CuttingModeModel>().invoke_open_cutting_mode();
                Ok(())
            }
        ),
        flag_overlay!(
            "Design sheet",
            "DesignSheet",
            DesignSheetModel,
            get_open,
            set_open,
            &["Close Design Settings"]
        ),
        flag_overlay!(
            "Export",
            "ExportDialog",
            ExportModel,
            get_is_open,
            set_is_open,
            &["Close"]
        ),
    ]
}

/// Covers the recovery, write and requeue questions with both close routes.
pub(in crate::scenarios) fn keyboard_questions(ctx: &mut Ctx<'_>) {
    run_overlays(ctx, &question_overlays());
}

/// The questions that need nothing behind them.
fn question_overlays() -> Vec<Overlay> {
    vec![
        flag_overlay!(
            "Write confirm",
            "ConfirmActionDialog",
            EditorModel,
            get_write_confirm_open,
            set_write_confirm_open,
            &["Cancel"],
            |ui: &MainWindow| {
                let editor = ui.global::<EditorModel>();
                editor.set_write_confirm_heading("Write this design?".into());
                editor.set_write_confirm_message("This design has an open surface.".into());
                editor.set_write_confirm_open(true);
                Ok(())
            }
        ),
        Overlay {
            name: "Start-up restore",
            component: "ConfirmActionDialog",
            open: |ui| {
                ui.global::<EditorModel>()
                    .set_startup_restore_path("previous.pleo".into());
                Ok(())
            },
            is_open: |ui| !ui.global::<EditorModel>().get_startup_restore_path().is_empty(),
            force_close: |ui| ui.global::<EditorModel>().set_startup_restore_path("".into()),
            close_buttons: &["Not Now"],
        },
        flag_overlay!(
            "Render this job again?",
            "ConfirmActionDialog",
            JobEditModel,
            get_requeue_question_open,
            set_requeue_question_open,
            &["Cancel"]
        ),
    ]
}

/// The overlays that are best met with a library behind them.
fn library_overlays() -> Vec<Overlay> {
    vec![
        flag_overlay!(
            "Metadata editor",
            "MetadataEditorDialog",
            LibraryModel,
            get_metadata_editor_open,
            set_metadata_editor_open,
            &["Cancel"],
            open_metadata_editor
        ),
        flag_overlay!(
            "Preview batch",
            "PreviewBatchDialog",
            BatchModel,
            get_preview_visible,
            set_preview_visible,
            // The confirm step (the state the opener below builds) closes with "Not Now".
            &["Not Now", "Skip", "Cancel", "Close"],
            |ui: &MainWindow| {
                let batch = ui.global::<BatchModel>();
                batch.set_preview_confirming(true);
                batch.set_preview_offer_count(2);
                batch.set_preview_visible(true);
                Ok(())
            }
        ),
        flag_overlay!(
            "Tilt batch",
            "TiltBatchDialog",
            BatchModel,
            get_tilt_visible,
            set_tilt_visible,
            &["Not Now", "Cancel", "Close"],
            |ui: &MainWindow| {
                let batch = ui.global::<BatchModel>();
                batch.set_tilt_confirming(true);
                batch.set_tilt_offer_count(2);
                batch.set_tilt_visible(true);
                Ok(())
            }
        ),
        flag_overlay!(
            "Render Jobs",
            "RenderJobsPanel",
            RenderJobsModel,
            get_panel_open,
            set_panel_open,
            &["Close the render jobs"]
        ),
        flag_overlay!(
            "Import Designs",
            "ImportDialog",
            LibraryModel,
            get_import_open,
            set_import_open,
            &["Close the import panel"]
        ),
    ]
}

/// The overlays that need no data at all.
fn app_overlays() -> Vec<Overlay> {
    vec![
        flag_overlay!(
            "Shortcuts",
            "ShortcutOverlay",
            ShortcutsModel,
            get_open,
            set_open,
            &["Close the keyboard shortcuts"]
        ),
        flag_overlay!(
            "Preferences",
            "PreferencesDialog",
            PreferencesModel,
            get_dialog_open,
            set_dialog_open,
            &["Done"]
        ),
        // No close button by design (a search box over a list, like the editor's own pickers): it
        // closes with Esc, a click outside the card or by running a command; `run_overlay` drives
        // the first two.
        flag_overlay!(
            "Command palette",
            "",
            CommandPaletteModel,
            get_open,
            set_open,
            &[],
            |ui: &MainWindow| {
                ui.global::<CommandPaletteModel>().invoke_open_palette();
                Ok(())
            }
        ),
        flag_overlay!(
            "Glossary",
            "GlossaryDialog",
            HelpModel,
            get_glossary_open,
            set_glossary_open,
            &["Close the glossary", "Close"],
            |ui: &MainWindow| {
                ui.global::<HelpModel>().invoke_open_glossary("".into());
                Ok(())
            }
        ),
        flag_overlay!(
            "Tutorial browser",
            "TutorialBrowser",
            TutorialsModel,
            get_browser_open,
            set_browser_open,
            &["Close"],
            |ui: &MainWindow| {
                ui.global::<TutorialsModel>().invoke_open_browser();
                Ok(())
            }
        ),
        // Its open flag has no setter, so the entry is written out.
        Overlay {
            name: "Remote Coordinator",
            component: "RemoteWorkerDialog",
            open: |ui: &MainWindow| {
                ui.global::<RemoteWorkerModel>().invoke_open_dialog();
                Ok(())
            },
            is_open: |ui: &MainWindow| ui.global::<RemoteWorkerModel>().get_dialog_open(),
            force_close: |ui: &MainWindow| ui.global::<RemoteWorkerModel>().invoke_close_dialog(),
            close_buttons: &["Close this panel"],
        },
        flag_overlay!(
            "Welcome",
            "WelcomeDialog",
            PreferencesModel,
            get_first_run_tour_pending,
            set_first_run_tour_pending,
            &["Not Now"]
        ),
    ]
}

/// What a set of overlays needs behind it.
#[derive(Clone, Copy)]
pub(in crate::scenarios) enum Behind {
    Design,
    QueuedJobs,
    Library,
}

/// Every overlay of the main window, in the order in which the sets can be prepared.
pub(in crate::scenarios) fn overlay_sets() -> Vec<(Behind, Vec<Overlay>)> {
    let mut design = editor_overlays();
    design.extend(ri_chart_overlays());
    design.extend(app_overlays());
    design.extend(question_overlays());
    let mut library = library_overlays();
    library.extend(ri_batch_overlays());
    vec![
        (Behind::Design, design),
        (Behind::QueuedJobs, job_dialog_overlays()),
        (Behind::Library, library),
    ]
}

/// Prepares the app for a set; `false`: the finding is made.
pub(in crate::scenarios) fn prepare_behind(ctx: &mut Ctx<'_>, behind: Behind) -> bool {
    match behind {
        Behind::Design => template_design(ctx, Card::First),
        Behind::QueuedJobs => queue_jobs(ctx),
        Behind::Library => {
            ctx.relaunch_with_library(&support::library_designs())
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Overlay scenarios
// ---------------------------------------------------------------------------------------------

/// With a template design in the editor, every editor overlay (New Design, Retarget, Gear remap,
/// Material editor, Performance graph, Anchor explainer, Edit as Text, Angle Sweep, Cutting mode,
/// Design sheet, Export) opens, sweeps, and closes with Esc and with its button; then the side
/// panel in a narrow window shows each tab, sweeps and folds away with its button and with Ctrl+E.
pub(super) fn dialogs_editor_overlays(ctx: &mut Ctx<'_>) {
    if !template_design(ctx, Card::First) {
        return;
    }
    ctx.check_health("template design for the overlays");
    run_overlays(ctx, &editor_overlays());
    super::job_overlays::run_ri_chart_and_job_dialogs(ctx);
    narrow_side_panel(ctx);
}

/// A library without preview images makes the start-up scan offer to make them. While the offer
/// is up, no other dialog's close hands the keyboard back. Declines it as Not Now does.
fn decline_the_preview_offer(ctx: &mut Ctx<'_>) -> bool {
    let ui = ctx.app.ui().clone_strong();
    let batch = ui.global::<BatchModel>();
    if !ctx.wait_for("the start-up scan for preview images ends", WORKER, || {
        !harness_support::startup_preview_scan_pending()
    }) {
        return false;
    }
    if !ctx.expect(
        batch.get_preview_visible() || batch.get_preview_confirming(),
        "preview-offer",
        "a library without preview images got no offer",
    ) {
        return false;
    }
    batch.invoke_preview_dismiss_offer();
    ctx.wait_for(
        "the preview offer is declined",
        Duration::from_secs(5),
        || !batch.get_preview_visible() && !batch.get_preview_confirming(),
    )
}

/// Closes the start-up offer for preview images with its own button, for a state without it.
///
/// The offer covers the window, so a pass over the whole window would press nothing but it. An
/// offer that did not come is fine.
///
/// # Errors
///
/// The scan did not end, the button is missing or the offer stayed.
pub(in crate::scenarios) fn close_preview_offer(app: &HarnessApp) -> Result<(), String> {
    support::reach("the start-up scan for preview images ends", WORKER, || {
        !harness_support::startup_preview_scan_pending()
    })?;
    let ui = app.ui().clone_strong();
    let batch = ui.global::<BatchModel>();
    if !batch.get_preview_visible() {
        return Ok(());
    }
    let button = pleochroma_cut::harness_routes::control::Control::named("Not Now")
        .inside_component("PreviewBatchDialog");
    let credit = support::driving::press(app, button)?;
    let closed = support::reach("the preview offer is closed", WORKER, || {
        !batch.get_preview_visible()
    });
    credit.judge(closed.is_ok());
    closed
}

/// With a library behind it, the library overlays (Metadata editor, Preview batch, Tilt batch,
/// Render Jobs) open, sweep and close with Esc and with their buttons.
pub(super) fn dialogs_library_overlays(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library_offered(&support::library_designs()) {
        return;
    }
    if !decline_the_preview_offer(ctx) {
        return;
    }
    run_overlays(ctx, &library_overlays());
    super::job_overlays::run_ri_batch(ctx);
}

/// The confirm step of the tilt batch counts the designs without current tilt curves, in
/// words for one design and for two. Fails when the sentence speaks of curves never computed
/// only, which an outdated design is not.
pub(super) fn the_tilt_batch_offer_says_no_current_curves(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let batch = ui.global::<BatchModel>();
    for (count, sentence) in [
        (
            2,
            "2 designs have no current tilt curves. Compute their full \u{b1}90\u{b0} sweeps now?",
        ),
        (
            1,
            "1 design has no current tilt curves. Compute its full \u{b1}90\u{b0} sweep now?",
        ),
    ] {
        batch.set_tilt_offer_count(count);
        batch.set_tilt_confirming(true);
        batch.set_tilt_visible(true);
        pump(250);
        let shown = ctx.app.main_view().elements().into_iter().any(|element| {
            element.accessible_role() == Some(AccessibleRole::Text)
                && element.accessible_label().as_deref() == Some(sentence)
        });
        ctx.expect(
            shown,
            "tilt-offer-sentence",
            format!("the confirm step for {count} design(s) does not read {sentence:?}"),
        );
    }
    batch.invoke_tilt_dismiss_offer();
    pump(150);
    ctx.check_health("tilt batch offer sentence");
}

/// The data-free overlays (Shortcuts, Preferences, Command palette, Glossary, Tutorial browser,
/// Remote Coordinator, Welcome) open, sweep and close; the Preferences "Updates" section is
/// present and shows the answered "Don't Check" state; the update banner sweeps clean and hides on Later. Neither "Check Now" nor
/// "Check Daily" is ever pressed (no network request).
pub(super) fn dialogs_app_overlays(ctx: &mut Ctx<'_>) {
    run_overlays(ctx, &app_overlays());
    preferences_updates_section(ctx);
    update_banner(ctx);
}

/// Scrolls the scroll area inside the dialog `scope` with the mouse wheel (to the top first, then
/// down in steps) until a control labelled `label` is enumerable.
pub(in crate::scenarios) fn scroll_dialog_until_visible(
    app: &HarnessApp,
    scope: &str,
    label: &str,
) {
    let mut delta = 3000.0_f32;
    for _ in 0..20 {
        if app.main_view().has(label) {
            return;
        }
        let Some(dialog) = app
            .main_view()
            .root
            .query_descendants()
            .match_inherits(scope)
            .find_first()
        else {
            return;
        };
        let area = dialog
            .query_descendants()
            .match_inherits("ScrollView")
            .find_first();
        let element = area.as_ref().unwrap_or(&dialog);
        let origin = element.absolute_position();
        let size = element.size();
        let at = LogicalPosition::new(origin.x + size.width / 2.0, origin.y + size.height / 2.0);
        let window = app.ui().window();
        window.dispatch_event(WindowEvent::PointerMoved { position: at });
        window.dispatch_event(WindowEvent::PointerScrolled {
            position: at,
            delta_x: 0.0,
            delta_y: delta,
        });
        pump(100);
        // The first pass went to the top; every later one moves a screenful down.
        delta = -240.0;
    }
}

/// The update notice under the header: shown by setting its model, swept, hidden by Later.
fn update_banner(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let update = ui.global::<UpdateModel>();
    update.set_notice_text("Version 99.0.0 is available.".into());
    update.set_notice_visible(true);
    pump(250);
    let view = ctx.app.main_view();
    let shown = view.has("Later") && view.has("View Release") && view.has("Skip This Version");
    ctx.expect(
        shown,
        "update-banner-shown",
        "the update notice lacks its three buttons",
    );
    ctx.sweep_main_at_sizes("update notice");
    if let Some(later) = press_last_or_report(ctx, &["Later"], "update-banner-button") {
        let later = later.drives("UpdateModel.later");
        pump(250);
        later.judge(ctx.expect(
            !update.get_notice_visible(),
            "update-banner-later",
            "the update notice is still visible after Later",
        ));
    }
    ctx.check_health("update notice");
}
