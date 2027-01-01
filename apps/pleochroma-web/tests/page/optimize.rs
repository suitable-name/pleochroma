//! The list of tiers an Optimize result would change.

use pleochroma_web::{
    OptimizeModel, TierTableModel,
    harness::{Browser, Page},
};
use pleochroma_web_core::{
    protocol::FromWorker,
    solve::{AngleChangeData, OptimizeResultData, SolveRequest, SolveResponse},
};
use slint::{ComponentHandle, Model};

use crate::{
    designs::{center_points_design, file_text, open},
    trials::{run_optimize, waiting_jobs},
};

const HEAD: &str = "Tiers This Would Change:";

fn optimize(page: &Page) -> OptimizeModel<'_> {
    page.ui().global::<OptimizeModel>()
}

const fn is_optimize(request: &SolveRequest) -> bool {
    matches!(request, SolveRequest::Optimize { .. })
}

/// An answer with a changed angle and no certificate, which no design accepts.
fn uncertified() -> OptimizeResultData {
    OptimizeResultData {
        provenance: None,
        before: [10.0, 10.0, 80.0],
        before_score: 2.0,
        before_yield_loss_pct: 0.0,
        after: [9.0, 10.0, 80.0],
        after_score: 1.0,
        after_yield_loss_pct: 0.0,
        evaluations: 100,
        changes: vec![AngleChangeData {
            index: 1,
            from_deg: -43.0,
            to_deg: -41.0,
        }],
        cancelled: false,
        polish_evaluations: 0,
        polish_improvement: 0.0,
        material_note: None,
        keep_look: false,
        look_label: None,
        look_lines: Vec::new(),
    }
}

/// The second pavilion tier follows the first. The list marks it, and a result that does not
/// fit the design is a sentence in the place of the list.
#[test]
fn the_changed_tiers_name_the_relation_and_a_refusal() {
    let mut design = center_points_design(43.0);
    design.tiers[2].angle_deg = -44.0;
    let relation = design.parse_relation("P1 + 1").expect("the relation reads");
    design.tier_relations.insert(design.tier_ids[2], relation);
    let text = file_text(&design);

    Browser::new().page(|page| {
        page.click("Advanced Interface");
        open(page, &text);
        page.show_inspector_tab(2);
        page.wait_ms(300);
        optimize(page).set_keep_look(false);
        // Only the first pavilion tier turns, so its follower is in the list.
        page.ui()
            .global::<TierTableModel>()
            .invoke_toggle_multi(1);
        page.scroll_into_view("Only Selected Tiers");
        page.click_control("Only Selected Tiers");
        page.wait_ms(300);

        run_optimize(page);
        let marked = optimize(page)
            .get_change_rows()
            .iter()
            .any(|row| row.follows.as_str() == "follows P1 + 1");
        assert!(marked, "{}", optimize(page).get_status());
        assert_eq!(optimize(page).get_change_note().as_str(), "");
        page.scroll_into_view("follows P1 + 1");
        assert!(page.has("follows P1 + 1"));

        optimize(page).invoke_run();
        page.settle();
        assert!(!page.has(HEAD), "a new run empties the list");
        // The inbox keeps the first run too: the newest job is the one that waits.
        let (worker, job_id) = waiting_jobs(page, is_optimize)
            .into_iter()
            .max_by_key(|&(_, job_id)| job_id)
            .expect("the run waits in a Worker");
        page.workers().answer(
            worker,
            FromWorker::SolveResult {
                job_id,
                response: Box::new(SolveResponse::Optimized(uncertified())),
                elapsed_ms: 0.0,
            },
        );
        page.wait_ms(300);

        let note = optimize(page).get_change_note().to_string();
        assert_ne!(note, "");
        assert_eq!(optimize(page).get_change_rows().row_count(), 0);
        page.scroll_into_view(&note);
        assert!(page.has(&note));
        assert!(!page.has(HEAD));
        assert!(!page.has("follows P1 + 1"));
    });
}
