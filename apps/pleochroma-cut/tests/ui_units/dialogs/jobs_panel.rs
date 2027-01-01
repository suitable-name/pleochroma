//! The Render Jobs window: its Compute menu, its pick mode and its status line.

use pleochroma_cut_ui_units::{
    AccessibleRole, ElementHandle, RemoteWorkerModel, RenderJobsModel, RenderJobsPanelUnit, click,
    exists, find, keys, on_ui_thread, pump,
};
use slint::{ComponentHandle as _, LogicalPosition};

use crate::pointer::{tooltips_at, tooltips_over};

const CLOSE: &str = "Close the render jobs. Jobs that are rendering go on.";

fn entry(ui: &RenderJobsPanelUnit, label: &str) -> ElementHandle {
    find(ui, AccessibleRole::Button, label)
}

fn described(element: &ElementHandle) -> String {
    element
        .accessible_description()
        .map_or_default(|text| text.to_string())
}

#[test]
fn cancel_and_close_end_the_pick_mode() {
    on_ui_thread(|| {
        let ui = RenderJobsPanelUnit::new().expect("the unit is built");
        let model = ui.global::<RenderJobsModel>();

        model.set_panel_open(true);
        model.set_pick_view_mode(true);
        pump(0);
        click(&entry(&ui, "Cancel"));
        pump(0);
        assert!(!model.get_pick_view_mode());
        assert!(model.get_panel_open());
        assert!(!exists(&ui, "Cancel"));

        model.set_pick_view_mode(true);
        pump(600);
        click(&entry(&ui, CLOSE));
        pump(0);
        assert!(!model.get_pick_view_mode());
        assert!(!model.get_panel_open());

        model.set_panel_open(true);
        pump(600);
        click(&entry(&ui, CLOSE));
        pump(0);
        assert!(!model.get_panel_open());
    });
}

#[test]
fn the_status_line_shows_its_whole_text_in_the_tooltip() {
    on_ui_thread(|| {
        let ui = RenderJobsPanelUnit::new().expect("the unit is built");
        let model = ui.global::<RenderJobsModel>();
        model.set_panel_open(true);
        let status = "waiting ".repeat(15);
        let away = LogicalPosition::new(1.0, 1.0);
        let mut centers = Vec::new();

        // Beside the buttons, then on a line of its own.
        for running in [false, true] {
            model.set_queue_running(running);
            model.set_job_running(running);
            model.set_queue_status(status.as_str().into());
            pump(0);
            let line = find(&ui, AccessibleRole::Text, &status);
            let (at, size) = (line.absolute_position(), line.size());
            centers.push((
                running,
                LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0),
            ));
            assert_eq!(tooltips_over(&ui, &line), 1, "running {running}");
            assert_eq!(tooltips_at(&ui, away), 0, "running {running}");
        }
        assert!(centers[1].1.y > centers[0].1.y, "the second line is lower");

        model.set_queue_status("".into());
        for (running, center) in centers {
            model.set_queue_running(running);
            model.set_job_running(running);
            pump(0);
            assert_eq!(tooltips_at(&ui, center), 0, "running {running}");
            assert_eq!(tooltips_at(&ui, away), 0, "running {running}");
        }
    });
}

#[test]
fn the_compute_choices_of_a_job_name_the_coordinator() {
    on_ui_thread(|| {
        let ui = RenderJobsPanelUnit::new().expect("the unit is built");
        let model = ui.global::<RenderJobsModel>();
        model.set_panel_open(true);
        model.set_compute_remote_enabled(true);
        pump(0);

        assert_eq!(
            described(&entry(&ui, "Compute")),
            "Set where the waiting, paused and failed jobs compute: on this computer, \
             on the coordinator, or on both."
        );
        click(&entry(&ui, "Compute"));
        assert_eq!(
            described(&entry(&ui, "Remote Only")),
            "Render these jobs on the coordinator."
        );
        assert_eq!(
            described(&entry(&ui, "Local + Remote")),
            "Render these jobs on this computer and on the coordinator."
        );
    });
}

#[test]
fn the_compute_menu_says_how_to_get_a_coordinator() {
    on_ui_thread(|| {
        let ui = RenderJobsPanelUnit::new().expect("the unit is built");
        ui.global::<RemoteWorkerModel>()
            .set_availability_reason("MARK".into());
        let model = ui.global::<RenderJobsModel>();
        model.set_panel_open(true);
        model.set_compute_remote_enabled(false);
        pump(0);

        click(&entry(&ui, "Compute"));
        let local = entry(&ui, "Local Only");
        assert_eq!(local.accessible_enabled(), Some(true));
        assert_ne!(described(&local), "MARK");
        for label in ["Remote Only", "Local + Remote"] {
            let remote = entry(&ui, label);
            assert_eq!(remote.accessible_enabled(), Some(false), "{label}");
            assert_eq!(described(&remote), "MARK", "{label}");
        }
        keys(&ui, "Escape");

        model.set_compute_remote_enabled(true);
        pump(600);
        click(&entry(&ui, "Compute"));
        for label in ["Remote Only", "Local + Remote"] {
            let remote = entry(&ui, label);
            assert_eq!(remote.accessible_enabled(), Some(true), "{label}");
            assert_ne!(described(&remote), "MARK", "{label}");
        }
    });
}
