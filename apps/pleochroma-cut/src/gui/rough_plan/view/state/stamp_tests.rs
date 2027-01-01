use super::*;
use crate::gui::rough_plan::run::DesignStatus;
use pleochroma_cut_core::rough_plan::saved::fixtures::sample_layout;
use pleochroma_editor::rough_planner::results::local_design_ids;

#[test]
fn a_new_list_tells_the_workers_how_many_designs_it_has() {
    let mut view = ViewState::default();
    view.results_replaced(80);
    assert_eq!(
        view.plan,
        PlanStamp {
            epoch: 1,
            designs: 80
        }
    );
    view.results_replaced(0);
    assert_eq!(
        view.plan,
        PlanStamp {
            epoch: 2,
            designs: 0
        }
    );

    let layout = sample_layout();
    assert_eq!(local_design_ids([&layout], &BTreeMap::new()).len(), 2);
    let gone = BTreeMap::from([(2, DesignStatus::Deleted)]);
    assert_eq!(local_design_ids([&layout], &gone).len(), 1);
}
