//! What the result view is asked to draw: the planned stones themselves, or boxes; and what a
//! replaced design hands on.

use pleochroma_web::harness::{Browser, Page};
use pleochroma_web_core::{
    protocol::{FromWorker, ToWorker},
    solve::{
        SolveRequest, SolveResponse,
        rough::{DesignSource, RoughAnswer, RoughJob},
    },
};
use slint::Model;

use crate::planner_setup::{
    answer_until, block, design, entry, file_volume, finish, import, is_meshes, is_plan,
    open_planner, open_saved, planner, posted_meshes, posted_plans, press_control, press_plan,
    run_one, save_as, volume,
};

const fn is_fill(message: &ToWorker) -> bool {
    matches!(
        message,
        ToWorker::Solve {
            request: SolveRequest::RoughPlanner(RoughJob::MeasureRough { .. }),
            ..
        }
    )
}

/// Computes the waiting plan job, then its mesh job, and returns the drawn mesh's volume.
/// The measuring of the layouts' pieces goes first on the lane.
fn drawn_volume(page: &Page) -> f64 {
    let _ = run_one(page, is_plan);
    let _ = run_one(page, is_fill);
    let sent = posted_meshes(page);
    assert!(
        matches!(sent.as_slice(), [(_, DesignSource::Files(_))]),
        "the picture is built from the files"
    );
    let FromWorker::SolveResult { response, .. } = run_one(page, is_meshes) else {
        panic!("expected the mesh answer");
    };
    let SolveResponse::RoughPlanner(RoughAnswer::Meshes(meshes)) = *response else {
        panic!("expected meshes");
    };
    volume(meshes[0].1.as_ref().expect("the design has a mesh"))
}

/// The size text of the first design of the first layout.
fn stone_size(page: &Page) -> String {
    planner(page)
        .get_results()
        .row_data(0)
        .and_then(|row| row.groups.row_data(0))
        .expect("a layout with a design")
        .detail
        .to_string()
}

/// The pavilion angle of the design the editor holds after Open in Editor.
fn opened_pavilion(page: &Page) -> f64 {
    press_control(page, "Open in Editor");
    finish(page);
    let app = page.app();
    let state = app.design.as_ref().expect("a design is open");
    state.session.design.tiers[1].angle_deg.abs()
}

/// A design with a carved recess is drawn with it also when the
/// plan used the cached measurement. A page that sends the measurement for the picture gets
/// no mesh (and before that, the convex hull), so the recess volume is missing.
#[test]
fn a_planned_design_with_a_recess_keeps_it_when_its_measurement_is_cached() {
    let plain = file_volume(design(1, 41.0, false));
    Browser::new().page(|page| {
        import(page, "carved.psdd", &design(1, 41.0, true));
        open_planner(page);
        block(page, "20");
        press_plan(page);
        finish(page);

        press_plan(page);
        assert!(matches!(
            posted_plans(page)[0].designs[0].1,
            DesignSource::Measured(_)
        ));
        let drawn = drawn_volume(page);
        assert!(drawn < plain - 1e-3, "{drawn} against {plain}");
    });
}

/// After a design is replaced under its number, the layout's stone
/// size, the drawn mesh and the design Open in Editor hands over are the new one's. The
/// size is compared with a browser that only ever had the new design; a page that reuses the
/// first measurement or mesh shows the old figures.
#[test]
fn a_replaced_design_gives_its_size_mesh_and_editor_stone() {
    let new_volume = file_volume(design(1, 44.0, false));
    assert!((new_volume - file_volume(design(1, 41.0, false))).abs() > 1e-3);
    let new_size = Browser::new().page(|page| {
        import(page, "a.psdd", &design(1, 44.0, false));
        open_planner(page);
        block(page, "20");
        press_plan(page);
        finish(page);
        stone_size(page)
    });

    Browser::new().page(|page| {
        import(page, "a.psdd", &design(1, 41.0, false));
        open_planner(page);
        block(page, "20");
        press_plan(page);
        finish(page);
        let old_size = stone_size(page);
        assert_ne!(old_size, new_size);

        page.wait_ms(1_000);
        import(page, "a.psdd", &design(1, 44.0, false));
        press_plan(page);
        let drawn = drawn_volume(page);
        assert!(
            (drawn - new_volume).abs() < 1e-9,
            "{drawn} against {new_volume}"
        );
        finish(page);
        assert_eq!(stone_size(page), new_size);
        let angle = opened_pavilion(page);
        assert!((angle - 44.0).abs() < 1e-9, "{angle}");
    });
}

/// A saved plan whose design was replaced in the library since draws a box for it, never the
/// new stone. A page that asks for the mesh of every entry number
/// the layouts name sends the new design.
#[test]
fn a_saved_plan_of_a_replaced_design_does_not_draw_the_new_stone() {
    Browser::new().page(|page| {
        import(page, "a.psdd", &design(1, 41.0, false));
        open_planner(page);
        block(page, "20");
        press_plan(page);
        finish(page);
        let _ = save_as(page, "Kept");

        // Control: unchanged, the saved plan asks for the design's mesh.
        open_saved(page, "Kept");
        // The plan and its designs are read from the store first.
        page.wait_ms(500);
        answer_until(page, |page| !posted_meshes(page).is_empty());
        let id = entry(page, "a.psdd").item.id;
        assert_eq!(
            posted_meshes(page)
                .iter()
                .map(|(id, _)| *id)
                .collect::<Vec<_>>(),
            [id],
            "banner {:?}, results {}, {:?}",
            planner(page).get_loaded_banner(),
            planner(page).get_results().row_count(),
            page.toasts()
        );
        finish(page);

        page.wait_ms(1_000);
        import(page, "a.psdd", &design(1, 44.0, false));
        open_saved(page, "Kept");
        page.wait_ms(500);
        answer_until(page, |page| !posted_meshes(page).is_empty());
        assert_eq!(posted_meshes(page).len(), 0, "the new stone is not drawn");
        let group = planner(page)
            .get_results()
            .row_data(0)
            .and_then(|row| row.groups.row_data(0))
            .expect("the layout's design row");
        assert!(!group.status.is_empty(), "the row says why");
    });
}
