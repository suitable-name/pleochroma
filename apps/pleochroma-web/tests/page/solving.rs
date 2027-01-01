//! An edit, the solve Worker's answer and the table.

use pleochroma::geometry::tool::ToolPrimitive;
use pleochroma_web::{
    AppModel, OptimizeModel, TierTableModel,
    harness::{Browser, Page},
};
use pleochroma_web_core::{
    host::native::workers::WorkerId,
    protocol::ToWorker,
    scene::{FinishSpec, SceneSpec},
    solve::SolveRequest,
};
use slint::ComponentHandle;

use crate::{
    designs::{ROWS_AT_41, center_points, design_text, open, rows, texts, type_pavilion_angle},
    drags::solid_tab,
    still_queue_parity::worked_design,
};

#[test]
fn a_typed_angle_is_solved_by_the_worker_and_undo_restores_the_design() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        assert_eq!(rows(page), texts(&ROWS_AT_41));
        let before = design_text(page);

        type_pavilion_angle(page, "43");
        page.workers().finish_solves();
        // sin 43, and sin 43 * cos 42 / cos 43.
        let at_43 = [
            ROWS_AT_41[0],
            ("43.00", "0.6820"),
            ("42.00", "0.6930"),
            ROWS_AT_41[3],
            ROWS_AT_41[4],
        ];
        assert_eq!(rows(page), texts(&at_43));
        assert_ne!(design_text(page), before);

        page.press("Ctrl+Z");
        page.wait_ms(300);
        page.workers().finish_solves();
        assert_eq!(design_text(page), before);
        assert_eq!(rows(page), texts(&ROWS_AT_41));
    });
}

/// With Auto-solve Off an opened design is solved once; an edit stays unsolved until Solve is
/// pressed, while a view draws a design too large to solve on the page from masts of its own.
/// Fails when opening leaves the design unsolved, when the view's solve is filed as the
/// design's, or when the view gets no masts.
#[test]
fn auto_solve_off_solves_an_opened_design_and_leaves_an_edit_stale() {
    Browser::new().page(|page| {
        page.resize(1600, 1600);
        page.ui()
            .global::<TierTableModel>()
            .invoke_set_auto_solve_budget_ms(0);
        page.settle();
        open(page, &center_points(41.0));
        assert!(page.app().current_solved().is_some(), "opened");
        solid_tab(page);
        type_pavilion_angle(page, "43");

        for tab in ["Solid", "Render"] {
            page.click_control(tab);
            page.wait_ms(300);
            page.workers().finish_solves();
            page.wait_ms(300);
            let app = page.app();
            assert!(
                app.current_solved().is_none(),
                "{tab}: the design is solved"
            );
            assert!(
                app.drawn_solve().current_solved(app.generation()).is_some(),
                "{tab}: the view has no masts"
            );
            drop(app);
            let status = page.ui().global::<AppModel>().get_solve_status();
            assert!(status.contains("Auto-solve is off"), "{tab}: {status}");
        }

        page.click_control("Solve");
        page.wait_ms(300);
        page.workers().finish_solves();
        page.wait_ms(300);
        assert!(
            page.app().current_solved().is_some(),
            "control: Solve solves"
        );
    });
}

/// The newest scene with cutting tools that waits in a Worker: its id, spec and tools.
fn latest_tool_scene(page: &Page) -> Option<(u64, SceneSpec, Vec<ToolPrimitive>)> {
    let workers = page.workers();
    let _ = workers.boot();
    workers
        .alive()
        .into_iter()
        .flat_map(|worker| workers.inbox(worker.id))
        .filter_map(|message| match message {
            ToWorker::SetGeometryScene {
                scene_id,
                spec,
                tools,
            } => Some((scene_id, spec, tools)),
            _ => None,
        })
        .max_by_key(|scene| scene.0)
}

/// Turns Auto-solve Off.
fn auto_solve_off(page: &Page) {
    page.resize(1600, 1600);
    page.ui()
        .global::<TierTableModel>()
        .invoke_set_auto_solve_budget_ms(0);
    page.settle();
}

/// With Auto-solve Off an edited design still reaches the Workers with its cutting tool and
/// its frosted girdle, from the view's own masts. Fails when the scene is built from the
/// design's stale solve.
#[test]
fn auto_solve_off_renders_an_edited_design_with_its_tools() {
    Browser::new().page(|page| {
        auto_solve_off(page);
        open(page, &worked_design());
        solid_tab(page);
        let before = latest_tool_scene(page).map_or(0, |scene| scene.0);
        type_pavilion_angle(page, "43");

        page.click_control("Render");
        page.wait_ms(300);
        page.workers().finish_solves();
        page.wait_ms(300);
        assert!(page.app().current_solved().is_none(), "control: stale");
        let (id, spec, tools) = latest_tool_scene(page).expect("a scene with tools");
        assert!(id > before, "the edited stone has no scene with tools");
        assert_ne!(tools.len(), 0);
        assert_ne!(spec.finishes, FinishSpec::AllPolished);
    });
}

/// A running Optimize keeps the solve Worker: a view that needs masts waits for it and gets
/// them afterwards. Fails when the view's solve ends the run, or is never asked for again.
#[test]
fn auto_solve_off_views_wait_for_a_running_optimize() {
    Browser::new().page(|page| {
        auto_solve_off(page);
        open(page, &center_points(41.0));
        solid_tab(page);
        type_pavilion_angle(page, "43");
        let running = || page.ui().global::<OptimizeModel>().get_running();
        page.ui().global::<OptimizeModel>().invoke_run();
        page.wait_ms(300);
        assert!(running(), "control: the run started");

        // Render comes last: the Solid view works its masts out itself while it has the last
        // solve's, so after the run only a visible Render view asks for them again.
        for tab in ["Solid", "Render"] {
            page.click_control(tab);
            page.wait_ms(300);
            assert!(running(), "{tab}: the view ended the run");
        }

        for _ in 0..3 {
            page.workers().finish_solves();
            page.wait_ms(300);
        }
        assert!(!running());
        let app = page.app();
        assert!(
            app.drawn_solve().current_solved(app.generation()).is_some(),
            "the view has no masts"
        );
    });
}

/// The Worker that has a plain solve waiting.
fn solving_worker(page: &Page) -> WorkerId {
    let workers = page.workers();
    workers
        .alive()
        .into_iter()
        .find(|worker| {
            workers.inbox(worker.id).iter().any(|message| {
                matches!(
                    message,
                    ToWorker::Solve {
                        request: SolveRequest::Solve,
                        ..
                    }
                )
            })
        })
        .expect("a solve waits in a Worker")
        .id
}

#[test]
fn two_solves_answered_in_reverse_order_leave_the_newer_one() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));

        type_pavilion_angle(page, "43");
        let older = solving_worker(page);
        let held = page
            .workers()
            .compute_next(older)
            .expect("the Worker computes the older solve");
        // Past the time after which a newer solve no longer waits for a running one.
        page.wait_ms(600);

        type_pavilion_angle(page, "44");
        page.workers().finish_solves();
        // sin 44, and sin 44 * cos 42 / cos 44.
        let at_44 = [
            ROWS_AT_41[0],
            ("44.00", "0.6947"),
            ("42.00", "0.7176"),
            ROWS_AT_41[3],
            ROWS_AT_41[4],
        ];
        assert_eq!(rows(page), texts(&at_44));

        page.workers().deliver(held);
        assert!(page.workers().terminated().contains(&older));
        assert_eq!(rows(page), texts(&at_44), "the older answer came last");
    });
}
