//! The browser's command palette (Edit > Command Palette..., Ctrl+K): fills
//! `CommandPaletteModel` and runs the chosen action.
//!
//! The command table is `pleochroma_web_core::palette`, plain data tested natively. This
//! module owns the part that needs the window: it captures the window's state as the shared
//! `CommandState` ([`capture`]), ranks the table for the typed query and pushes the rows, and
//! runs the chosen action through the same Slint calls its menu item or control uses ([`run`]).
//!
//! The palette's UI owns the open state, the typed query and the highlighted row. Choosing a
//! row closes the palette first and runs the action a moment later, on a later pass of the
//! event loop, so an action that opens a dialog or a file picker never runs inside the
//! palette's own handlers.

use crate::{
    AppModel, AppWindow, BaselineModel, CommandPaletteModel, CuttingModeModel, DeepSolveModel,
    DesignSettingsModel, GalleryModel, GlossaryModel, GuideModel, InspectorModel, LibraryModel,
    ManipulateModel, MaterialReferenceModel, OptimizeModel, PaletteRow, PreferencesModel,
    RawTextModel, RetargetModel, RoughPlanModel, ShortcutsModel, SweepModel, TierTableModel,
    TiltModel, TutorialsModel, UserGuideModel,
    app::{
        Ctx,
        push::{MessageKind, show_message},
        state::WebApp,
    },
    editor::guide,
};
use pleochroma_editor::{
    commands::{
        recents::Recents,
        registry::Command,
        rows::{PaletteRow as RowData, blocked_message},
        rules::Reason,
        search::Ranker,
        state::{CommandState, Fact, GuideGroup},
    },
    guide::viewing_events::PALETTE_OPENED,
};
use pleochroma_web_core::{
    guide_judge::{DIAGRAM_TAB, RENDER_TAB, SOLID_TAB},
    palette::{WEB_COMMANDS, WebAction, running_jobs, web_rows_with},
};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::{cell::RefCell, rc::Rc, time::Duration};

/// How long after a command is chosen it runs. Long enough for the palette to close and for
/// the keyboard focus to settle on the window first, so a dialog the command opens is the one
/// that keeps the focus.
const RUN_DELAY: Duration = Duration::from_millis(20);

/// What the palette remembers between keystrokes.
#[derive(Default)]
struct Session {
    /// Indices into `WEB_COMMANDS` for the rows on screen, top first.
    shown: Vec<usize>,
    /// The commands used this session.
    recents: Recents,
    /// The search, with the folded commands it keeps between keystrokes.
    ranker: Ranker,
    /// The Slint row model Rust pushes the rows into.
    model: Option<Rc<VecModel<PaletteRow>>>,
}

thread_local! {
    /// The palette's session state. Slint callbacks all run on the UI thread, so this lives in
    /// a `thread_local`; nothing calls into Slint while it is borrowed.
    static SESSION: RefCell<Session> = RefCell::new(Session::default());
}

/// Snaps the window's state into a [`CommandState`] the shared rules read. Cheap: a few
/// property reads and the app state, so it is safe to call from anywhere on the UI thread.
#[must_use]
pub fn capture(ui: &AppWindow, app: &WebApp) -> CommandState {
    let guide_model = ui.global::<GuideModel>();
    let app_model = ui.global::<AppModel>();
    let solve_running = ui.global::<TierTableModel>().get_status_kind().as_str() == "solving";
    let deep_running = ui.global::<DeepSolveModel>().get_running();
    let optimize_running = ui.global::<OptimizeModel>().get_running();
    let view_tab = app_model.get_view_tab();
    let tier_selected = app.selected_tier.is_some()
        || app
            .design
            .as_ref()
            .is_some_and(|design| design.session.selected_concave.is_some());

    let mut state = CommandState::default();
    state.set(Fact::Editor, true);
    state.set(Fact::Design, app.design.is_some());
    state.set(Fact::TierSelected, tier_selected);
    state.set(Fact::CanUndo, app_model.get_can_undo());
    state.set(Fact::CanRedo, app_model.get_can_redo());
    state.set_running(running_jobs(solve_running, deep_running, optimize_running));
    state.set(Fact::SolveRunning, solve_running);
    state.set(Fact::DeepSolveRunning, deep_running);
    state.set(Fact::OptimizeRunning, optimize_running);
    state.set(
        Fact::BaselineSet,
        ui.global::<BaselineModel>().get_has_baseline(),
    );
    state.set(
        Fact::SimpleInterface,
        ui.global::<PreferencesModel>().get_simple_mode(),
    );
    state.set(Fact::SolidTab, view_tab == SOLID_TAB);
    state.set(Fact::DiagramView, view_tab == DIAGRAM_TAB);
    let library = ui.global::<LibraryModel>();
    state.set(
        Fact::LibrarySelected,
        library.get_open() && library.get_has_selection(),
    );

    // The same `allows_*()` helpers the menu items and controls are enabled through, so a
    // command is locked exactly when its control is. The browser locks no view tab, so a
    // group it has no flag for counts as allowed.
    for (group, allowed) in [
        (
            GuideGroup::NewDesign,
            guide_model.invoke_allows_new_design(),
        ),
        (GuideGroup::TierForm, guide_model.invoke_allows_tier_form()),
        (
            GuideGroup::TierTable,
            guide_model.invoke_allows_tier_table(),
        ),
        (
            GuideGroup::DesignSettings,
            guide_model.invoke_allows_design_settings(),
        ),
        (GuideGroup::Solve, guide_model.invoke_allows_solve()),
        (
            GuideGroup::PreformTab,
            guide_model.invoke_allows_preform_tab(),
        ),
        (GuideGroup::Advanced, guide_model.invoke_allows_advanced()),
        (GuideGroup::ViewTabs, true),
        (GuideGroup::FileOps, guide_model.invoke_allows_file_ops()),
        (GuideGroup::History, guide_model.invoke_allows_history()),
        (
            GuideGroup::ConcaveTier,
            guide_model.invoke_allows_concave_tier(),
        ),
    ] {
        state.set(Fact::Allows(group), allowed);
    }
    state
}

/// One editor row as the Slint struct.
fn to_slint_row(row: &RowData) -> PaletteRow {
    PaletteRow {
        title: row.title.into(),
        category: row.category.into(),
        shortcut: row.shortcut.into(),
        reason: row.reason.as_str().into(),
    }
}

/// Re-ranks the table for the palette's current query and pushes the rows.
fn refresh_rows(ui: &AppWindow, ctx: &Ctx) {
    let palette = ui.global::<CommandPaletteModel>();
    let query = palette.get_query().to_string();
    let state = {
        let app = ctx.state.borrow();
        capture(ui, &app)
    };
    let (order, rows) = SESSION.with(|cell| {
        let mut session = cell.borrow_mut();
        let Session {
            recents, ranker, ..
        } = &mut *session;
        web_rows_with(ranker, &query, recents, &state)
    });
    let slint_rows: Vec<PaletteRow> = rows.iter().map(to_slint_row).collect();
    SESSION.with(|cell| {
        let mut session = cell.borrow_mut();
        session.shown = order;
        if let Some(model) = &session.model {
            model.set_vec(slint_rows);
        }
    });
    palette.set_selected(0);
    palette.set_generation(palette.get_generation().wrapping_add(1));
}

/// Whether `command` can run in the window's state now, or the reason it cannot.
fn availability(
    ui: &AppWindow,
    ctx: &Ctx,
    command: &Command<WebAction>,
) -> Result<(), Reason> {
    let app = ctx.state.borrow();
    let state = capture(ui, &app);
    command.requirements_hold(&state)
}

/// Runs the command shown in row `row` of the palette's list.
fn activate(ctx: &Ctx, row: i32) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let chosen = usize::try_from(row)
        .ok()
        .and_then(|row| SESSION.with(|cell| cell.borrow().shown.get(row).copied()))
        .and_then(|index| WEB_COMMANDS.get(index).map(|command| (index, command)));
    let Some((index, command)) = chosen else {
        return;
    };
    // A command that cannot run keeps the palette open, so the reason shown under it and
    // in the message line can be read and another command picked.
    if let Err(reason) = availability(&ui, ctx, command) {
        show_message(
            ctx,
            MessageKind::Info,
            &blocked_message(command.title, &reason),
        );
        return;
    }
    SESSION.with(|cell| cell.borrow_mut().recents.record(command.id));
    ui.global::<CommandPaletteModel>().invoke_close_palette();
    let c = ctx.clone();
    slint::Timer::single_shot(RUN_DELAY, move || run_after_delay(&c, index));
}

/// Runs command `index` of the table once the palette has closed and the focus has settled,
/// checking it again: a command that can no longer run says why instead of running.
fn run_after_delay(ctx: &Ctx, index: usize) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let Some(command) = WEB_COMMANDS.get(index) else {
        return;
    };
    if let Err(reason) = availability(&ui, ctx, command) {
        show_message(
            ctx,
            MessageKind::Info,
            &blocked_message(command.title, &reason),
        );
        return;
    }
    run(ctx, command.run);
}

/// Shows view tab `tab` the way the Alt+1 / Alt+2 / Alt+3 shortcut does.
fn show_tab(ui: &AppWindow, tab: i32) {
    let app = ui.global::<AppModel>();
    app.set_view_tab(tab);
    app.invoke_view_tab_changed(tab);
}

/// Moves the selected tier row one place in the cutting order, as Alt+Up / Alt+Down do.
fn move_selected_tier(ui: &AppWindow, direction: i32) {
    let table = ui.global::<TierTableModel>();
    let selected = table.get_selected_index();
    if selected >= 0 {
        table.invoke_move_tier(selected, direction);
    }
}

/// Carries out `action` through the same Slint calls its menu item or control uses. Never
/// called for a command whose requirements do not hold (`availability` checked it first).
fn run(ctx: &Ctx, action: WebAction) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    match action {
        WebAction::FileNew => ui.global::<GalleryModel>().set_open(true),
        WebAction::FileOpen => ui.global::<AppModel>().invoke_open_file(),
        WebAction::FileLibrary => ui.global::<LibraryModel>().invoke_open_library(),
        WebAction::FileSaveAsc => ui.global::<AppModel>().invoke_save_asc(),
        WebAction::FileSave => ui.global::<AppModel>().invoke_save_design(),
        WebAction::FileSaveLibrary => ui.global::<LibraryModel>().invoke_save_current(),
        WebAction::FileExportGcs => ui.global::<AppModel>().invoke_save_gcs(),
        WebAction::FileSheetHtml => ui.global::<AppModel>().invoke_download_cutting_sheet(),
        WebAction::FileSheetPdf => ui.global::<AppModel>().invoke_download_cutting_sheet_pdf(),
        WebAction::FileDiagramPng => ui.global::<AppModel>().invoke_download_diagram(),
        WebAction::FileExportPng => ui.global::<AppModel>().invoke_export_png(),
        WebAction::FileRenderJobs => ui.global::<crate::StillJobsModel>().invoke_open_window(),
        WebAction::EditUndo => ui.global::<AppModel>().invoke_undo(),
        WebAction::EditRedo => ui.global::<AppModel>().invoke_redo(),
        WebAction::EditAsText => ui.global::<RawTextModel>().invoke_open(),
        WebAction::EditPreferences => ui.global::<PreferencesModel>().set_dialog_open(true),
        WebAction::EditSimpleInterface => {
            ui.global::<PreferencesModel>()
                .invoke_simple_mode_picked(true);
        }
        WebAction::EditAdvancedInterface => {
            ui.global::<PreferencesModel>()
                .invoke_simple_mode_picked(false);
        }
        WebAction::ViewTabRender => show_tab(&ui, RENDER_TAB),
        WebAction::ViewTabSolid => show_tab(&ui, SOLID_TAB),
        WebAction::ViewTabDiagram => show_tab(&ui, DIAGRAM_TAB),
        WebAction::ViewSlice => {
            let manip = ui.global::<ManipulateModel>();
            manip.set_slice_mode(!manip.get_slice_mode());
            manip.invoke_slice_toggled();
        }
        WebAction::ViewSnap => {
            let manip = ui.global::<ManipulateModel>();
            manip.set_snap_off(!manip.get_snap_off());
            manip.invoke_snap_toggled();
        }
        WebAction::ViewTiltCurve => ui.global::<TiltModel>().invoke_toggle_dialog(),
        WebAction::TierDuplicate => {
            let table = ui.global::<TierTableModel>();
            let selected = table.get_selected_index();
            if selected >= 0 {
                table.invoke_duplicate_tier(selected);
            }
        }
        WebAction::TierDelete => ui.global::<TierTableModel>().invoke_delete_selected(),
        WebAction::TierMoveUp => move_selected_tier(&ui, -1),
        WebAction::TierMoveDown => move_selected_tier(&ui, 1),
        WebAction::TierAdoptAll => ui.global::<TierTableModel>().invoke_adopt_all(),
        WebAction::SolveRun => ui.global::<TierTableModel>().invoke_solve(),
        WebAction::SolveDeep => ui.global::<DeepSolveModel>().invoke_run(),
        WebAction::SolveOptimize => {
            let inspector = ui.global::<InspectorModel>();
            inspector.set_tab(2);
            inspector.set_collapsed(false);
        }
        WebAction::SolveRetarget => ui.global::<RetargetModel>().invoke_open(),
        WebAction::SolveSnapshot => crate::editor::baseline::set_from_design_now(ctx),
        WebAction::SolveCompare => crate::editor::baseline::open_compare(ctx),
        WebAction::ToolsDesignSettings => ui.global::<DesignSettingsModel>().set_open(true),
        WebAction::ToolsMaterialReference => ui.global::<MaterialReferenceModel>().invoke_open(),
        WebAction::ToolsAngleSweep => ui.global::<SweepModel>().invoke_open_dialog(),
        WebAction::ToolsCuttingMode => ui.global::<CuttingModeModel>().invoke_open_cutting_mode(),
        WebAction::LibraryPlanRough => ui.global::<RoughPlanModel>().invoke_open_planner(),
        WebAction::LibraryPlannerExcluded => {
            ui.global::<LibraryModel>().invoke_toggle_planner_excluded();
        }
        WebAction::HelpWalkthrough => ui.global::<GuideModel>().invoke_start(),
        WebAction::HelpTutorials => ui.global::<TutorialsModel>().invoke_open_browser(),
        WebAction::HelpManual | WebAction::HelpContext => {
            ui.global::<UserGuideModel>().set_open(true);
        }
        WebAction::HelpGlossary => {
            let glossary = ui.global::<GlossaryModel>();
            glossary.set_open(true);
            glossary.invoke_opened();
        }
        WebAction::HelpShortcuts => ui.global::<ShortcutsModel>().set_open(true),
        WebAction::HelpLicenses => ui.global::<AppModel>().invoke_open_licenses(),
    }
}

/// Connects the palette: fills its rows when it opens or the query changes, and runs the
/// chosen command. Called once from [`super::wire`].
pub fn wire(ui: &AppWindow, ctx: &Ctx) {
    let model = Rc::new(VecModel::<PaletteRow>::default());
    SESSION.with(|cell| cell.borrow_mut().model = Some(Rc::clone(&model)));
    let palette = ui.global::<CommandPaletteModel>();
    palette.set_rows(ModelRc::from(model));

    let c = ctx.clone();
    palette.on_opened(move || {
        if let Some(ui) = c.ui.upgrade() {
            refresh_rows(&ui, &c);
            // A tutorial step may wait for the palette to open.
            guide::raise(&c, PALETTE_OPENED);
        }
    });
    let c = ctx.clone();
    palette.on_query_changed(move |_query| {
        if let Some(ui) = c.ui.upgrade() {
            refresh_rows(&ui, &c);
        }
    });
    let c = ctx.clone();
    palette.on_activate(move |row| activate(&c, row));
}
