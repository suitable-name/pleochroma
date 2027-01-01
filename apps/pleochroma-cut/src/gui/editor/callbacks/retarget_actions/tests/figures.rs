//! What the Retarget dialog shows of a tier, and what opening the dialog does first.

use super::super::{
    apply::setup_retarget_close_callback,
    proposal_view::{RowRisk, risk_item},
    proposal::{
        resolve_plan, setup_retarget_open_callback, setup_retarget_proposal_changed_callback,
    },
    proposal_view::{
        CandidateRowView, RetargetRowView, RetargetView, push_candidates, push_retarget_view,
        retarget_row_items, shown_target_options,
    },
};
use super::*;
use crate::{
    BaselineDiffStatus, RetargetModel, RetargetRisk, TypedDrafts,
    gui::editor::{callbacks::test_window::TestWindow, stale},
};
use pleochroma_cut_core::{Edit, Risk};
use pleochroma_cut_ui_units::{Calls, on_ui_thread, pump};
use pleochroma_editor::snapshot::{DiffRowView, DiffStatus};
use slint::{ComponentHandle, Model};
use std::{rc::Rc, sync::Arc};

/// A window with the open, rebuild and close handlers of the dialog.
fn dialog_window(design: Design) -> TestWindow {
    let window = TestWindow::on(design);
    setup_retarget_open_callback(&window.ui, &window.state, &window.render_ctx);
    setup_retarget_proposal_changed_callback(&window.ui, &window.state, &window.render_ctx);
    setup_retarget_close_callback(&window.ui, &window.state, &window.render_ctx);
    window
}

/// Changes the girdle width under the dialog and does what the refresh after an edit does
/// for the badge.
fn edit_and_badge(window: &TestWindow, millimetres: f64) {
    window
        .state
        .borrow_mut()
        .apply(Edit::SetGirdleDiameterMm {
            girdle_diameter_mm: Some(millimetres),
        })
        .expect("the edit applies");
    let now = window.state.borrow().current_design_id();
    stale::refresh_badges(&window.ui, &now);
}

#[test]
fn recompute_and_a_new_opening_take_the_stale_mark_away() {
    on_ui_thread(|| {
        let window = dialog_window(diamond_design());
        let model = window.ui.global::<RetargetModel>();

        model.invoke_open();
        edit_and_badge(&window, 8.0);
        assert!(model.get_stale(), "after the edit");

        model.invoke_proposal_changed();
        pump(20);
        assert!(!model.get_stale(), "after Recompute");
        assert!(window.state.borrow().pending_retarget.is_some());

        edit_and_badge(&window, 9.0);
        model.invoke_close();
        assert!(!model.get_stale(), "after the close");
        model.invoke_open();
        assert!(!model.get_stale(), "after the second opening");

        // A rebuild posted before the close does nothing.
        model.invoke_proposal_changed();
        model.invoke_close();
        pump(20);
        assert!(!model.get_stale());
        assert!(window.state.borrow().pending_retarget.is_none());

        // No target, and a design index that cannot be used: nothing is shown or stamped.
        let mut no_material = diamond_design();
        no_material.material = MaterialSelection::default();
        let mut bad_index = diamond_design();
        bad_index.material.refractive_index_override = Some(0.5);
        for design in [no_material, bad_index] {
            let window = dialog_window(design);
            let model = window.ui.global::<RetargetModel>();
            model.invoke_open();
            assert!(!model.get_target_material_error().is_empty());
            assert_eq!(model.get_rows().row_count(), 0);
            assert!(window.state.borrow().pending_retarget.is_none());
            edit_and_badge(&window, 8.0);
            assert!(!model.get_stale());
        }
    });
}

#[test]
fn the_seed_rows_of_the_optimize_stage_are_stamped_and_an_unusable_target_is_not() {
    on_ui_thread(|| {
        // Rows: stamped.
        let window = dialog_window(diamond_design());
        let model = window.ui.global::<RetargetModel>();
        model.invoke_open();
        let _fault = crate::harness_support::refuse_next_thread("retarget-probe");
        model.set_mode_index(1);
        model.invoke_proposal_changed();
        pump(20);
        assert_eq!(model.get_rows().row_count(), 1);
        let first = model.get_notes().row_data(0).expect("a note");
        assert!(
            first.starts_with("These are the Shift angles the search starts from."),
            "{first}"
        );
        assert!(!model.get_stale());
        edit_and_badge(&window, 8.0);
        assert!(model.get_stale());

        // A target that cannot be used: no rows, no stamp, in both stages.
        for stage in [1, 0] {
            model.set_mode_index(stage);
            model.set_target_ri_override_text("abc".into());
            model.invoke_proposal_changed();
            pump(20);
            assert_eq!(model.get_rows().row_count(), 0);
            assert!(model.get_target_material_error().contains("abc"));
            edit_and_badge(&window, 9.0 + f64::from(stage));
            assert!(!model.get_stale(), "stage {stage}");
        }

        // An empty plan: no rows, no stamp.
        let window = dialog_window(flat_design());
        let model = window.ui.global::<RetargetModel>();
        model.invoke_open();
        model.set_mode_index(1);
        model.invoke_proposal_changed();
        pump(20);
        assert_eq!(model.get_rows().row_count(), 0);
        let notes = model.get_notes();
        let last = notes.row_data(notes.row_count().saturating_sub(1));
        assert_eq!(
            last.expect("a note").as_str(),
            "Nothing to retarget: no crown or pavilion facet has a slope to shift."
        );
        edit_and_badge(&window, 8.0);
        assert!(!model.get_stale());
    });
}

#[test]
fn the_crown_slider_and_the_closing_ask_for_no_picture() {
    on_ui_thread(|| {
        let window = dialog_window(diamond_design());
        let model = window.ui.global::<RetargetModel>();
        // Generation 1: a plan of generation 0 could not be told from none.
        edit_and_badge(&window, 8.0);

        model.invoke_open();
        model.set_crown_fraction(0.2);
        model.invoke_proposal_changed();
        pump(20);
        assert_eq!(window.planned_generation(), 0);
        model.invoke_close();
        assert_eq!(window.planned_generation(), 0);
        assert!(!model.get_is_open());
        assert!(window.state.borrow().pending_retarget.is_none());
        assert_eq!(model.get_validity_state(), 0);
        assert!(!model.get_stale());
    });
}

#[test]
fn a_rebuild_takes_the_library_list_without_the_lock() {
    on_ui_thread(|| {
        let window = dialog_window(diamond_design());
        let mut material = GemMaterial::diamond();
        material.name = "A".to_string();
        material.dispersion = pleochroma::optics::dispersion::DispersionModel::Cauchy {
            a: 1.60,
            b: 0.0,
            c: 0.0,
        };
        window
            .render_ctx
            .lock()
            .expect("an unpoisoned context")
            .custom_materials = Arc::new(vec![material]);
        let model = window.ui.global::<RetargetModel>();
        model.invoke_open();
        let options = shown_target_options(&window.ui);
        let position = options
            .iter()
            .position(|name| name == "A")
            .expect("the custom material is offered");
        model.set_target_material_index(i32::try_from(position).expect("a short list"));
        model.set_target_ri_override_text("".into());
        let design = diamond_design();

        let (_, custom, _) = resolve_plan(
            &window.ui,
            &window.render_ctx,
            &design,
            CrownShift::default(),
        )
        .expect("a plan for the picked material");
        assert!(Arc::ptr_eq(
            &custom,
            &window
                .render_ctx
                .lock()
                .expect("an unpoisoned context")
                .custom_materials
        ));

        model.set_target_ri_override_text("abc".into());
        let refused = resolve_plan(
            &window.ui,
            &window.render_ctx,
            &design,
            CrownShift::default(),
        );
        assert!(refused.is_none());
        assert!(model.get_target_material_error().contains("abc"));
    });
}

#[test]
fn the_retarget_view_fills_the_retarget_model() {
    on_ui_thread(|| {
        let window = TestWindow::on(diamond_design());
        let model = window.ui.global::<RetargetModel>();
        let design = diamond_design();
        let custom: [GemMaterial; 0] = [];
        let options = design_material_options(&custom);
        let quartz_index = design_material_index_from_name(Some("Quartz"), &options);
        let target = resolve_target_material(&design, &custom, quartz_index, "");
        let plan =
            pleochroma_editor::retarget::build_plan(&design, &target, CrownShift::default(), &[])
                .expect("the fixture design names Diamond");
        let row: RetargetRowView = plan_view(&plan)
            .rows
            .into_iter()
            .next()
            .expect("the plan has a row");

        push_retarget_view(
            &window.ui,
            RetargetView {
                rows: vec![row],
                notes: vec!["N.".to_string()],
                solve_error: "E.".to_string(),
            },
        );
        assert_eq!(model.get_rows().row_count(), 1);
        let notes = model.get_notes();
        assert_eq!(notes.row_count(), 1);
        assert_eq!(notes.row_data(0).expect("a note").as_str(), "N.");

        push_retarget_view(&window.ui, RetargetView::default());
        assert_eq!(model.get_rows().row_count(), 0);
        assert_eq!(model.get_notes().row_count(), 0);
    });
}

#[test]
fn the_first_row_of_the_retarget_table_is_tier_one() {
    let design = diamond_design();
    let custom: [GemMaterial; 0] = [];
    let options = design_material_options(&custom);
    let quartz_index = design_material_index_from_name(Some("Quartz"), &options);
    let target = resolve_target_material(&design, &custom, quartz_index, "");
    let plan =
        pleochroma_editor::retarget::build_plan(&design, &target, CrownShift::default(), &[])
            .expect("the fixture design names Diamond");
    let rows = retarget_row_items(plan_view(&plan).rows);
    assert_eq!(rows[0].place.as_str(), "Tier #1");
    assert_eq!(rows[0].tier_index, 0);
}

#[test]
fn every_risk_reaches_the_table_as_its_own_value() {
    for (risk, state) in [
        (RowRisk::NotChanged, RetargetRisk::NotChanged),
        (RowRisk::NoMeasure, RetargetRisk::NoMeasure),
        (RowRisk::Rated(Risk::Safe), RetargetRisk::Safe),
        (RowRisk::Rated(Risk::Marginal), RetargetRisk::Marginal),
        (RowRisk::Rated(Risk::Windows), RetargetRisk::Windows),
    ] {
        assert_eq!(risk_item(risk), state, "{risk:?}");
    }
    let rows = retarget_row_items(vec![RetargetRowView {
        tier_index: 0,
        block: "Crown",
        name: "Table".to_string(),
        old_angle: "0.00\u{b0}".to_string(),
        new_angle: "0.00\u{b0}".to_string(),
        margin: "\u{2014}".to_string(),
        risk: RowRisk::NotChanged,
        changed: false,
    }]);
    assert_eq!(rows[0].risk, RetargetRisk::NotChanged);
    assert_eq!(rows[0].risk_label.as_str(), "Not changed");
}

#[test]
fn every_status_reaches_the_comparison_as_its_own_value() {
    let table = [tier_for_diff("Table", 0.0)];
    let star = [tier_for_diff("Star", 15.0)];
    let turned = [tier_for_diff("Star", 16.0)];
    let both = [tier_for_diff("Table", 0.0), tier_for_diff("Star", 15.0)];
    let same = baseline_rows(&table, None, &table, None);
    let changed = baseline_rows(&star, None, &turned, None);
    let added = baseline_rows(&table, None, &both, None);
    let removed = baseline_rows(&both, None, &table, None);
    let before = [
        tier_for_diff("A", 30.0),
        tier_for_diff("B", 35.0),
        tier_for_diff("C", 40.0),
    ];
    // A reorder takes each tier's identity along with it.
    let mut reordered = design_of(&before);
    reordered.tiers.rotate_left(1);
    reordered.tier_ids.rotate_left(1);
    let taken = DesignSnapshot {
        design: design_of(&before),
        solved: None,
        label: "Baseline".to_owned(),
        origin: SnapshotOrigin::Taken,
    };
    let moved = compare_row_items(compare_rows(&taken, &reordered, None));
    let moved_row = moved
        .iter()
        .find(|row| row.status == BaselineDiffStatus::Moved)
        .expect("a tier in another place reads Moved");

    for (row, state, word) in [
        (&same[0], BaselineDiffStatus::Same, "Same"),
        (&changed[0], BaselineDiffStatus::Changed, "Changed"),
        (&added[1], BaselineDiffStatus::Added, "Added"),
        (&removed[1], BaselineDiffStatus::Removed, "Removed"),
        (moved_row, BaselineDiffStatus::Moved, "Moved"),
    ] {
        assert_eq!(row.status, state, "{word}");
        assert_eq!(row.status_label.as_str(), word);
    }
    assert!(removed[1].place.ends_with(" of the Baseline"));

    // A concave tier carries a tool badge, and its place says which list it is in.
    let concave = compare_row_items(vec![DiffRowView {
        position_before: Some(0),
        position_after: Some(0),
        name: "Groove".to_owned(),
        old_angle: "40.00\u{b0}".to_owned(),
        new_angle: "41.00\u{b0}".to_owned(),
        mast_delta: "-".to_owned(),
        status: DiffStatus::Changed,
        detail: String::new(),
        badge: "CYL".to_owned(),
    }]);
    assert_eq!(concave[0].place.as_str(), "Concave Tier #1");
    assert_eq!(concave[0].status, BaselineDiffStatus::Changed);
}

/// Whether a candidate can be applied reaches the list beside its word.
#[test]
fn the_flag_of_a_candidate_reaches_the_list() {
    on_ui_thread(|| {
        let ui = crate::MainWindow::new().expect("the window builds");
        let row = |rank: i32, valid: bool, verdict: &str| CandidateRowView {
            rank,
            label: "Balanced".to_string(),
            score: "81.0".to_string(),
            windowing: "1.0 %".to_string(),
            brilliance: "1.0 %".to_string(),
            extinction: "1.0 %".to_string(),
            yield_loss: "1.0 %".to_string(),
            valid,
            verdict: verdict.to_string(),
            look_changed: false,
        };
        push_candidates(
            &ui,
            vec![row(1, false, "Not valid"), row(2, true, "Valid")],
        );

        let list = ui.global::<RetargetModel>().get_candidates();
        assert_eq!(list.row_count(), 2);
        for (index, valid, verdict) in [(0, false, "Not valid"), (1, true, "Valid")] {
            let item = list.row_data(index).expect("the row is there");
            assert_eq!((item.valid, item.verdict.as_str()), (valid, verdict));
            assert_eq!(usize::try_from(item.rank), Ok(index + 1));
            assert_eq!(item.label.as_str(), "Balanced");
            assert_eq!(item.score.as_str(), "81.0");
            for figure in [
                &item.windowing,
                &item.brilliance,
                &item.extinction,
                &item.yield_loss,
            ] {
                assert_eq!(figure.as_str(), "1.0 %");
            }
            assert!(!item.look_changed);
        }
    });
}

/// A solved proposal opens the comparison; a dropped one does not close the surface, which
/// would forget its camera.
#[test]
fn a_dropped_proposal_does_not_close_the_surface() {
    on_ui_thread(|| {
        let ui = crate::MainWindow::new().expect("the window builds");
        let model = ui.global::<crate::CompareModel>();
        let opened = Calls::<()>::default();
        let closed = Calls::<()>::default();
        let (open_sink, close_sink) = (opened.sink(), closed.sink());
        model.on_open_retarget_embedded(move || open_sink(()));
        model.on_close_embedded(move || close_sink(()));

        super::super::sync_embedded_comparison(&ui, true);
        assert_eq!((opened.take().len(), closed.take().len()), (1, 0));
        super::super::sync_embedded_comparison(&ui, false);
        assert_eq!((opened.take().len(), closed.take().len()), (0, 0));
    });
}

#[test]
fn opening_retarget_settles_first_and_stops_at_a_refused_text() {
    on_ui_thread(|| {
        let window = TestWindow::on(diamond_design());
        setup_retarget_open_callback(&window.ui, &window.state, &window.render_ctx);
        let model = window.ui.global::<RetargetModel>();

        // Refused: the dialog stays closed and nothing is built.
        window.answer_settle(2);
        model.invoke_open();
        assert!(!model.get_is_open());
        assert!(window.state.borrow().pending_retarget.is_none());
        assert_eq!(model.get_rows().row_count(), 0);

        // Settled with an edit: the proposal is made for the edited design.
        window.ui.global::<TypedDrafts>().on_settle({
            let state = Rc::clone(&window.state);
            move || {
                let mut tier = state.borrow().design.tiers[0].clone();
                tier.angle_deg = -41.5;
                state
                    .borrow_mut()
                    .apply(Edit::ModifyTier { index: 0, tier })
                    .expect("the edit applies");
                0
            }
        });
        model.invoke_open();
        assert!(model.get_is_open());
        assert!(!model.get_stale());
        let first = model.get_rows().row_data(0).expect("the proposal has a row");
        assert_eq!(first.old_angle.as_str(), "41.50\u{b0}");
    });
}
