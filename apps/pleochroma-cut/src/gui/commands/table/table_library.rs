//! Commands of the library and its selected design, the render queue and the remote coordinator.

use pleochroma_editor::{commands::rules::Check, long_jobs::LongJob};
use slint::ComponentHandle as _;

use super::{
    Category, Command, MainWindow, Run, command,
    requires::{
        CHECK_SET, JOBS_BACK_TO_VIEW, JOBS_LOAD_VIEW, JOBS_UPDATE_FROM_VIEW, NONE, RI_CHART,
    },
    run,
};

/// The requirements of the commands that only hide or show the selected design.
const LIBRARY_SELECTED: &[Check] = &[Check::LibrarySelected];

pub(super) const fn generate_previews() -> Command<Run> {
    command(
        "library.generate_previews",
        "Selected Library Design: Generate Previews",
        Category::Tools,
        "preview images pictures thumbnails regenerate",
        None,
        &[
            Check::LibrarySelected,
            Check::CanStart(LongJob::PreviewBatch),
        ],
        |ui: &MainWindow| {
            run::with_selected_design(ui, |library, id| {
                library.invoke_generate_previews_for_entry(id);
            });
        },
    )
}

pub(super) const fn compute_tilt_curves() -> Command<Run> {
    command(
        "library.compute_tilt_curves",
        "Selected Library Design: Compute Tilt Curves",
        Category::Tools,
        "tilt performance batch brilliance",
        None,
        &[Check::LibrarySelected, Check::CanStart(LongJob::TiltBatch)],
        |ui: &MainWindow| {
            run::with_selected_design(ui, |library, id| {
                library.invoke_compute_tilt_curves_for_entry(id);
            });
        },
    )
}

pub(super) const fn toggle_ignored() -> Command<Run> {
    command(
        "library.toggle_ignored",
        "Selected Library Design: Ignore or Un-Ignore",
        Category::Tools,
        "hide list show again",
        None,
        LIBRARY_SELECTED,
        |ui: &MainWindow| {
            run::with_selected_design(ui, |library, id| {
                library.invoke_toggle_ignored(id);
            });
        },
    )
}

pub(super) const fn toggle_planner() -> Command<Run> {
    command(
        "library.toggle_planner",
        "Selected Library Design: Exclude from or Include in Planner",
        Category::Tools,
        "rough planner leave out",
        None,
        LIBRARY_SELECTED,
        |ui: &MainWindow| {
            run::with_selected_design(ui, |library, id| {
                library.invoke_toggle_planner_excluded(id);
            });
        },
    )
}

pub(super) const fn delete_selected() -> Command<Run> {
    command(
        "library.delete_selected",
        "Selected Library Design: Delete...",
        Category::Tools,
        "remove",
        None,
        &[Check::LibrarySelected, Check::LibraryIsLocal],
        // Asks before it deletes.
        call!(LibraryModel.invoke_delete_diagram),
    )
}

pub(super) const fn reload() -> Command<Run> {
    command(
        "library.reload",
        "Reload Library",
        Category::Tools,
        "refresh list designs",
        None,
        NONE,
        call!(LibraryModel.invoke_reload),
    )
}

pub(super) const fn render_jobs() -> Command<Run> {
    command(
        "jobs.open",
        "Render Jobs...",
        Category::Tools,
        "render queue window list batch",
        None,
        NONE,
        set!(RenderJobsModel.set_panel_open(true)),
    )
}

pub(super) const fn remote_rendering() -> Command<Run> {
    command(
        "tools.remote_rendering",
        "Remote Rendering...",
        Category::Tools,
        "coordinator worker network address pairing",
        None,
        NONE,
        call!(RemoteWorkerModel.invoke_open_dialog),
    )
}

// --- Render jobs and the material's RI range ---------------------------------------

pub(super) const fn jobs_load_view() -> Command<Run> {
    command(
        "jobs.load_view",
        "Load Job View...",
        Category::Tools,
        "render job queue show look camera lighting pick view of a job",
        None,
        JOBS_LOAD_VIEW,
        |ui: &MainWindow| {
            let jobs = ui.global::<crate::RenderJobsModel>();
            jobs.set_panel_open(true);
            jobs.set_pick_view_mode(true);
        },
    )
}

pub(super) const fn jobs_back_to_my_view() -> Command<Run> {
    command(
        "jobs.back_to_my_view",
        "Back to My View",
        Category::Tools,
        "render job view return normal look end",
        None,
        JOBS_BACK_TO_VIEW,
        run::back_to_my_view,
    )
}

pub(super) const fn jobs_update_from_view() -> Command<Run> {
    command(
        "jobs.update_from_view",
        "Update Job from This View",
        Category::Tools,
        "render job view save camera lighting capture queue",
        None,
        JOBS_UPDATE_FROM_VIEW,
        run::update_job_from_view,
    )
}

pub(super) const fn material_ri_chart() -> Command<Run> {
    command(
        "material.ri_chart",
        "RI Chart...",
        Category::Tools,
        "refractive index material range windowing brilliance extinction graph",
        None,
        RI_CHART,
        call!(RiChartModel.invoke_open_chart),
    )
}

pub(super) const fn material_queue_check_set() -> Command<Run> {
    command(
        "material.queue_check_set",
        "Queue Material Check Set",
        Category::Tools,
        "refractive index material render jobs queue several stones compare",
        None,
        CHECK_SET,
        call!(RiChartModel.invoke_queue_check_set),
    )
}

#[cfg(test)]
mod tests {
    use pleochroma_editor::commands::state::{CommandState, Fact};

    use super::Category;
    use crate::gui::commands::{registry::Availability as _, table::COMMANDS};

    #[test]
    fn the_command_reload_library_needs_only_the_open_library() {
        let command = COMMANDS
            .iter()
            .find(|command| command.id == "library.reload")
            .expect("the command is in the table");
        assert_eq!(command.title, "Reload Library");
        assert!(matches!(command.category, Category::Tools));
        assert_eq!(command.availability(&CommandState::ready()), Ok(()));
        let closed = CommandState::ready().with(Fact::LibraryOpen, false);
        assert_eq!(
            command.availability(&closed),
            Err("The library is not open yet".into())
        );
    }
}
