//! The desktop's facts: the shared [`CommandState`] read from the main window.
//!
//! The palette never asks the window directly whether a command is available. It captures
//! one [`CommandState`] and the rules of `pleochroma_editor::commands` read only that. The two
//! facts only the browser's commands check (`SolidTab`, `BaselineSet`) are not captured: no
//! desktop command requires them.

use crate::{
    BuildDesignModel, CuttingModeModel, EditorModel, GuideModel, LibraryBatchModel, LibraryModel,
    LibrarySessionModel, LongJobModel, MainWindow, PreferencesModel, RemoteWorkerModel,
    RenderJobsModel, RiChartModel, SolidPreviewModel, ViewportModel, gui::long_jobs,
};
use pleochroma_editor::commands::state::{CommandState, Fact, GuideGroup};
use slint::ComponentHandle;

/// Reads the current state of `ui`. Cheap: a few dozen property reads, no borrow of the
/// editor state, so it is safe to call from anywhere on the UI thread.
#[must_use]
pub fn capture(ui: &MainWindow) -> CommandState {
    // The list of running jobs is no Slint property: reading the counter that moves with it
    // makes a binding that asks for a command be evaluated again when a job starts or ends.
    let _ = ui.global::<LongJobModel>().get_generation();
    let editor = ui.global::<EditorModel>();
    let mut state = CommandState::default();
    state.set_running(long_jobs::running());

    state.set(Fact::Editor, editor.get_enabled());
    state.set(Fact::Design, editor.get_has_design());
    let selected = editor.get_selected_tier_index();
    state.set(Fact::TierSelected, selected >= 0);
    // The count is a property of its own: reading the rows here would register no dependency.
    state.set(
        Fact::FlatTierSelected,
        (0..editor.get_flat_tier_count()).contains(&selected),
    );
    state.set(Fact::CanUndo, editor.get_can_undo());
    state.set(Fact::CanRedo, editor.get_can_redo());
    state.set(Fact::SolveRunning, editor.get_solve_running());
    state.set(Fact::DeepSolveRunning, editor.get_deep_solve_running());
    state.set(Fact::OptimizeRunning, editor.get_optimize_running());
    state.set(Fact::DeepSolveAvailable, editor.get_deep_solve_available());
    state.set(Fact::OptimizeAvailable, editor.get_optimize_available());
    state.set(Fact::HasSnapshot, editor.get_has_snapshot());
    state.set(Fact::HasLastSaved, !editor.get_last_saved_path().is_empty());
    state.set(
        Fact::LibrarySelected,
        ui.global::<LibraryModel>().get_selected_entry_id() >= 0,
    );
    state.set(Fact::InstructionsReady, editor.get_instructions_ready());
    state.set(
        Fact::LibraryIsRemote,
        ui.global::<RemoteWorkerModel>().get_library_is_remote(),
    );
    let jobs = ui.global::<RenderJobsModel>();
    state.set(Fact::HasJobs, jobs.get_has_jobs());
    state.set(Fact::JobViewShown, jobs.get_job_view_id() >= 0);
    state.set(Fact::JobViewCanUpdate, jobs.get_job_view_can_update());
    state.set(
        Fact::CanQueueCheckSet,
        ui.global::<RiChartModel>().get_can_queue_check_set(),
    );
    state.set(
        Fact::SimpleInterface,
        ui.global::<PreferencesModel>().get_simple_mode(),
    );
    let tab = ui.get_active_tab();
    state.set(Fact::EditView, tab == 0);
    state.set(
        Fact::EditorDesignShown,
        ui.global::<ViewportModel>().get_view_owner() == 1,
    );
    state.set(Fact::CuttingTablePage, tab == 1);
    state.set(Fact::FilesPage, tab == 2);
    state.set(
        Fact::DiagramView,
        crate::gui::view_modes::EditViewMode::from_raw(
            ui.global::<SolidPreviewModel>().get_view_mode(),
        ) == crate::gui::view_modes::EditViewMode::Diagram,
    );
    let preview = ui.global::<SolidPreviewModel>();
    state.set(
        Fact::CleanPicture,
        preview.get_traced() && !preview.get_combined(),
    );
    capture_guide_locks(&ui.global::<GuideModel>(), &mut state);
    capture_window_facts(ui, &mut state);
    state
}

/// The facts about what lies over the window and what it waits for, with the editor's own
/// sentences for the checks that have one.
fn capture_window_facts(ui: &MainWindow, state: &mut CommandState) {
    let editor = ui.global::<EditorModel>();
    state.set(
        Fact::AdvancedShown,
        ui.global::<GuideModel>().invoke_shows_advanced(),
    );
    state.set(
        Fact::LibraryOpen,
        !ui.global::<LibrarySessionModel>().get_blocked(),
    );
    state.set(Fact::QuestionOpen, ui.get_question_open());
    state.set(Fact::BuildBusy, ui.global::<BuildDesignModel>().get_busy());
    state.set(
        Fact::BatchHidden,
        ui.global::<LibraryBatchModel>().get_chip_visible(),
    );
    let cutting = ui
        .global::<CuttingModeModel>()
        .invoke_unavailable_reason();
    state.set(Fact::CuttingReady, cutting.is_empty());
    state.explain(Fact::CuttingReady, &cutting);
    state.explain(Fact::DeepSolveAvailable, &editor.get_deep_solve_hint());
    state.explain(Fact::OptimizeAvailable, &editor.get_optimize_hint());
    let dialog = ui.get_open_dialog();
    state.set(Fact::DialogOpen, !dialog.is_empty());
    state.explain(Fact::DialogOpen, &dialog);
}

#[cfg(test)]
mod tests;

/// The same `allows_*()` helpers the menu items and buttons are enabled through, so a command
/// is locked exactly when its button is.
fn capture_guide_locks(guide: &GuideModel<'_>, state: &mut CommandState) {
    for group in GuideGroup::ALL {
        let allowed = match group {
            GuideGroup::NewDesign => guide.invoke_allows_new_design(),
            GuideGroup::TierForm => guide.invoke_allows_tier_form(),
            GuideGroup::TierTable => guide.invoke_allows_tier_table(),
            GuideGroup::DesignSettings => guide.invoke_allows_design_settings(),
            GuideGroup::Solve => guide.invoke_allows_solve(),
            GuideGroup::PreformTab => guide.invoke_allows_preform_tab(),
            GuideGroup::Advanced => guide.invoke_allows_advanced(),
            GuideGroup::ViewTabs => guide.invoke_allows_view_tabs(),
            GuideGroup::FileOps => guide.invoke_allows_file_ops(),
            GuideGroup::History => guide.invoke_allows_history(),
            GuideGroup::ConcaveTier => guide.invoke_allows_concave_tier(),
        };
        state.set(Fact::Allows(group), allowed);
    }
}
