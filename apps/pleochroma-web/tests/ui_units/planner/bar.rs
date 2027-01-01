//! The bottom bar of the 3D view: the layer switches keep their place beside any legend.

use pleochroma_web_ui_units::{
    AccessibleRole, Calls, ElementHandle, KeyboardModel, RoughPlanModel, RoughPlanResult,
    RoughPlanStoneGroup, WebFitViewUnit, exists, find, find_id, focus_path, holds_focus, keys,
    on_ui_thread, pump, resize, step_focus,
};
use slint::{ComponentHandle, ModelRc, VecModel};

fn design_name(number: usize) -> String {
    format!("1 \u{00D7} Portuguese Round Brilliant {number}")
}

/// Makes one result with `count` designs the shown layout.
fn layout_of(ui: &WebFitViewUnit, count: usize, short_names: &[&str]) {
    let groups: Vec<RoughPlanStoneGroup> = (1..=count)
        .map(|number| RoughPlanStoneGroup {
            name: format!("Portuguese Round Brilliant {number}").into(),
            short_name: short_names
                .get(number - 1)
                .copied()
                .unwrap_or_default()
                .into(),
            count: 1,
            ..RoughPlanStoneGroup::default()
        })
        .collect();
    let planner = ui.global::<RoughPlanModel>();
    planner.set_results(ModelRc::new(VecModel::from(vec![RoughPlanResult {
        groups: ModelRc::new(VecModel::from(groups)),
        ..RoughPlanResult::default()
    }])));
    planner.set_view_mode(1);
    planner.set_selected_result(0);
    planner.set_narrow(false);
    pump(0);
}

fn entries_shown(ui: &WebFitViewUnit, count: usize) -> usize {
    (1..=count)
        .filter(|&number| exists(ui, &format!("Highlight {}", design_name(number))))
        .count()
}

fn right_edge(element: &ElementHandle) -> f32 {
    element.absolute_position().x + element.size().width
}

#[test]
fn the_browsers_bar_keeps_its_switches_beside_any_legend() {
    on_ui_thread(|| {
        let ui = WebFitViewUnit::new().expect("the unit is built");
        let weak = ui.as_weak();
        ui.global::<KeyboardModel>().on_step(move |forward| {
            if let Some(ui) = weak.upgrade() {
                step_focus(&ui, forward);
            }
        });
        let planner = ui.global::<RoughPlanModel>();
        let picked = Calls::<i32>::default();
        planner.on_legend_picked(picked.sink());
        for width in [600.0, 900.0, 1300.0] {
            resize!(ui, width, 600.0);
            for count in [1, 2, 5, 12, 99] {
                layout_of(&ui, count, &[]);
                let bar = right_edge(&find_id(&ui, "FitView::bottom_bar"));
                let stones = right_edge(&find(&ui, AccessibleRole::Checkbox, "Stones"));
                assert!(
                    stones <= bar - 5.5,
                    "{width} {count}: {stones} beyond {bar}"
                );
                let shown = entries_shown(&ui, count);
                assert!((1..=count).contains(&shown), "{width} {count}: {shown}");
                if shown < count {
                    let more = format!("+{} More Designs", count - shown);
                    assert!(exists(&ui, &more), "{width} {count}: {more}");
                }
            }
        }

        resize!(ui, 1300.0, 600.0);
        layout_of(&ui, 2, &["Oval", "Pear"]);
        assert_eq!(entries_shown(&ui, 2), 2);
        assert!(!exists(&ui, "+1 More Designs"));
        planner.set_narrow(true);
        pump(0);
        assert_eq!(entries_shown(&ui, 2), 0);

        resize!(ui, 600.0, 600.0);
        layout_of(&ui, 12, &[]);
        planner.set_legend_selected(11);
        pump(0);
        for _ in 0..20 {
            if holds_focus(&ui, "FitView::more") {
                break;
            }
            keys(&ui, "Tab");
        }
        assert!(holds_focus(&ui, "FitView::more"), "{:?}", focus_path(&ui));
        keys(&ui, "Space");
        pump(0);
        for number in 1..=12 {
            let entry = find(&ui, AccessibleRole::Button, &design_name(number));
            assert_eq!(entry.accessible_checked(), Some(number == 12), "{number}");
        }
        keys(&ui, "End");
        keys(&ui, "Return");
        pump(0);
        assert_eq!(picked.take(), [11]);
        assert!(!exists(&ui, &design_name(12)), "the menu is closed");
    });
}
