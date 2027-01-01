//! Keep After and Discard of the two comparisons that can apply.

use pleochroma_web::{
    AppModel, CompareMetricRow, CompareModel, OptimizeModel, RetargetModel, TierTableModel,
    harness::{Browser, Page},
};
use slint::{ComponentHandle, ModelRc, VecModel};

use crate::{
    designs::{center_points, design_text, open},
    stones::{pick_target, propose_quartz, sapphire_stone},
    trials::run_optimize,
};

/// The two features whose change a comparison can keep.
#[derive(Debug, Clone, Copy)]
enum Feature {
    Optimize,
    Retarget,
}

const FEATURES: [Feature; 2] = [Feature::Optimize, Feature::Retarget];

fn finish(page: &Page) {
    page.wait_ms(300);
    page.workers().finish_solves();
    page.wait_ms(300);
}

/// Opens the design with one edit behind it and lets `feature` hold its change.
fn pending(page: &Page, feature: Feature) {
    match feature {
        Feature::Optimize => open(page, &center_points(36.0)),
        Feature::Retarget => open(page, &sapphire_stone()),
    }
    // An edit to undo later, which moves the generation.
    page.ui().global::<TierTableModel>().invoke_move_tier(0, 1);
    finish(page);
    match feature {
        Feature::Optimize => run_optimize(page),
        Feature::Retarget => propose_quartz(page),
    }
}

/// [`pending`] and the comparison open on it.
fn compared(page: &Page, feature: Feature) {
    pending(page, feature);
    let model = page.ui().global::<CompareModel>();
    if matches!(feature, Feature::Optimize) {
        model.invoke_open_optimize();
    }
    finish(page);
    assert!(model.get_is_open(), "{feature:?}");
}

#[test]
fn the_apply_button_waits_and_then_works() {
    const WAITS: &str = "Available when both stones are solved.";
    const APPLY: &str = "Apply This Candidate";
    for feature in FEATURES {
        Browser::new().page(|page| {
            pending(page, feature);
            let model = page.ui().global::<CompareModel>();
            if matches!(feature, Feature::Optimize) {
                model.invoke_open_optimize();
                page.settle();
                assert!(model.get_is_open());
                assert_eq!(model.get_keep_problem(), WAITS);
                assert!(!model.get_can_keep());
                assert_eq!(page.control_enabled(APPLY), Some(false));
                assert_eq!(page.description_of(APPLY), WAITS);
            }
            finish(page);
            assert!(model.get_is_open(), "{feature:?}");
            assert!(model.get_can_keep(), "{feature:?}");
            assert!(model.get_keep_problem().is_empty(), "{feature:?}");
            if matches!(feature, Feature::Optimize) {
                assert_eq!(page.control_enabled(APPLY), Some(true));
                assert_eq!(page.description_of(APPLY), "Apply this candidate to the design as one undo step.");
            }
            model.invoke_close();
            page.settle();
            assert!(!model.get_can_keep(), "{feature:?}");
            assert_eq!(model.get_keep_problem(), WAITS);
        });
    }
}

fn check_split_and_figures(page: &Page) {
    let model = page.ui().global::<CompareModel>();
    assert!(model.get_is_open());
    model.set_metric_note("".into());
    model.set_metric_rows(ModelRc::new(VecModel::from(vec![CompareMetricRow {
        label: "Contrast".into(),
        ..CompareMetricRow::default()
    }])));
    for (after_waiting, before_unavailable) in [(false, false), (true, false), (false, true)] {
        model.set_after_waiting(after_waiting);
        model.set_before_unavailable(before_unavailable);
        page.settle();
        let both = !after_waiting && !before_unavailable;
        assert_eq!(page.has("Split Slider"), both, "{after_waiting} {before_unavailable}");
        assert_eq!(page.has("Contrast"), both, "{after_waiting} {before_unavailable}");
    }
    model.set_before_unavailable(false);
    model.set_metric_rows(ModelRc::default());
    page.settle();
    assert!(page.has("Split Slider"));
    assert!(!page.has("Contrast"));
}

#[test]
fn every_comparison_of_the_page_offers_the_split_and_the_figures() {
    for feature in FEATURES {
        Browser::new().page(|page| {
            compared(page, feature);
            check_split_and_figures(page);
        });
    }
    Browser::new().page(|page| {
        page.resize(840, 850);
        compared(page, Feature::Retarget);
        page.click_control("Comparison");
        check_split_and_figures(page);
    });
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        page.ui().global::<CompareModel>().invoke_open_snapshot();
        finish(page);
        check_split_and_figures(page);
    });
}

/// What the feature's own Apply button makes of the same change.
fn applied_by_the_button(feature: Feature) -> String {
    Browser::new().page(|page| {
        pending(page, feature);
        match feature {
            Feature::Optimize => page.ui().global::<OptimizeModel>().invoke_apply(),
            Feature::Retarget => page.ui().global::<RetargetModel>().invoke_apply(),
        }
        finish(page);
        design_text(page)
    })
}

/// A matched Keep After is the feature's Apply, once, and one Undo takes it back.
#[test]
fn a_matched_keep_is_the_features_apply_in_one_step() {
    for feature in FEATURES {
        let expected = applied_by_the_button(feature);
        Browser::new().page(|page| {
            compared(page, feature);
            let before = design_text(page);
            assert_ne!(before, expected, "{feature:?}");
            page.ui().global::<CompareModel>().invoke_keep();
            finish(page);
            assert_eq!(design_text(page), expected, "{feature:?}");
            let trials = match feature {
                Feature::Optimize => 2,
                Feature::Retarget => 1,
            };
            assert_eq!(page.kept_trials().len(), trials, "{feature:?}");
            page.ui().global::<AppModel>().invoke_undo();
            finish(page);
            assert_eq!(design_text(page), before, "{feature:?}");
        });
    }
}

/// Why the compared change is no longer the pending one.
#[derive(Debug, Clone, Copy)]
enum Change {
    /// Another change is pending at the same generation.
    Substituted,
    /// The design moved on.
    Moved,
}

/// Makes the change the comparison shows stale while the comparison stays open.
fn make_stale(page: &Page, feature: Feature, change: Change) {
    let model = page.ui().global::<CompareModel>();
    if matches!(feature, Feature::Optimize) {
        // A new run or an edit closes the inline pane by itself; without the flag the session
        // stays open, so that the guard alone stands between Keep After and the design.
        model.set_optimizer_inline_open(false);
    }
    match (change, feature) {
        (Change::Substituted, Feature::Optimize) => {
            let optimize = page.ui().global::<OptimizeModel>();
            optimize.set_weight_windowing("3".into());
            run_optimize(page);
        }
        // The picker names another material than the one compared.
        (Change::Substituted, Feature::Retarget) => pick_target(page, "Spinel"),
        (Change::Moved, _) => {
            page.ui().global::<AppModel>().invoke_undo();
            finish(page);
        }
    }
}

/// A Keep After of a change that is not the compared one commits nothing, keeps no
/// trial and warns.
#[test]
fn a_stale_keep_is_refused() {
    for feature in FEATURES {
        for change in [Change::Substituted, Change::Moved] {
            Browser::new().page(|page| {
                compared(page, feature);
                make_stale(page, feature, change);
                let before = design_text(page);
                page.ui().global::<CompareModel>().invoke_keep();
                finish(page);
                assert_eq!(design_text(page), before, "{feature:?} {change:?}");
                assert!(page.kept_trials().is_empty(), "{feature:?} {change:?}");
                let said = page.toasts().pop().expect("a message");
                assert_eq!(said.kind, "warning", "{feature:?} {change:?}");
                assert!(
                    said.message
                        .starts_with("The change you compared is no longer"),
                    "{feature:?} {change:?}: {}",
                    said.message
                );
            });
        }
    }
}

/// Discard takes the comparison away and commits nothing.
#[test]
fn discard_commits_nothing() {
    for feature in FEATURES {
        Browser::new().page(|page| {
            compared(page, feature);
            let before = design_text(page);
            let model = page.ui().global::<CompareModel>();
            model.invoke_discard();
            finish(page);
            assert!(!model.get_is_open(), "{feature:?}");
            assert!(!model.get_optimizer_inline_open(), "{feature:?}");
            assert!(!model.get_embedded_open(), "{feature:?}");
            assert_eq!(design_text(page), before, "{feature:?}");
            assert!(page.kept_trials().is_empty(), "{feature:?}");
        });
    }
}

/// A comparison that only looks refuses Keep After.
#[test]
fn a_view_only_comparison_keeps_nothing() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        let model = page.ui().global::<CompareModel>();
        model.invoke_open_snapshot();
        finish(page);
        assert!(model.get_is_open());
        let before = design_text(page);
        model.invoke_keep();
        finish(page);
        assert_eq!(design_text(page), before);
        assert!(page.kept_trials().is_empty());
        assert_eq!(page.toasts().pop().expect("a message").kind, "warning");
    });
}
