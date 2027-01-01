//! The step before every action: each typed text is applied as one undo step, a refused text
//! stops the action and stays, and the rest of the form is checked last.

use super::*;
use crate::gui::rough_plan::{
    editor_link::tests::memory_db,
    host::{close_planner_window, host_for_test},
    test_host,
};
use pleochroma_cut_core::{
    crystal_axis::RuleStrength,
    rough_plan::{RoughBase, orientation::RuleChoice},
};
use pleochroma_cut_ui_units::on_ui_thread;
use slint::Model;

/// A planner with `material`, a 40 x 30 x 25 mm block and the axis at 10 / 0.
fn planner(material: &str) -> (crate::MainWindow, Rc<Host>) {
    let (main, host) = host_for_test(&memory_db());
    test_host::sapphire(&host);
    test_host::material(&host, material);
    test_host::block(&host, ["40", "30", "25"]);
    test_host::axis(&host, 10.0, 0.0);
    (main, host)
}

/// The number of undo steps, found by undoing everything and doing it again.
fn undo_steps(host: &Host) -> usize {
    let mut session = host.session.borrow_mut();
    let mut steps = 0;
    while session.history.undo_step() {
        steps += 1;
    }
    for _ in 0..steps {
        session.history.redo_step();
    }
    steps
}

/// The fields inside a step that can be closed name it; the others are on screen already.
#[test]
fn a_field_in_a_closed_place_names_its_step() {
    for (field, home) in [
        ("carat", Some((0, false))),
        ("material", Some((0, false))),
        ("kerf", Some((3, true))),
        ("allowance", Some((3, true))),
        ("skin", Some((3, true))),
        ("min-width", Some((3, true))),
        ("time-limit", Some((3, false))),
        ("axis-tilt", None),
    ] {
        assert_eq!(home_of(field), home, "{field}");
    }
}

#[test]
fn each_typed_text_is_applied_as_one_undo_step_in_order() {
    on_ui_thread(|| {
        let (_main, host) = planner("Tanzanite");
        test_host::layout(&host);
        let model = host.window.global::<RoughPlanModel>();
        model.invoke_rule_edit(-1, 0, "2".into());
        model.invoke_rule_edit(model.get_design_rule_entry(), 0, "2".into());
        let before = {
            let session = host.session.borrow();
            (
                session.history.model.clone(),
                session.history.overrides.clone(),
            )
        };
        let steps = undo_steps(&host);

        model.set_rough_x("42".into());
        model.set_axis_tilt("25".into());
        model.set_axis_azimuth("120".into());
        model.set_axis_second("45".into());
        model.set_plan_rule_tolerance("5".into());
        model.set_plan_rule_weight("2".into());
        model.set_design_rule_tolerance("7".into());
        model.invoke_stone_reason_edited(0, "avoids a crack".into());
        assert_eq!(settle_typed(&host), Ok(()));
        assert_eq!(settle_typed(&host), Ok(()));
        // The same values spelled otherwise are no edit, and the fields take the clean form.
        model.set_axis_tilt("25.0".into());
        model.set_plan_rule_tolerance("5.0".into());
        assert_eq!(settle_typed(&host), Ok(()));
        assert_eq!(model.get_axis_tilt().as_str(), "25");
        assert_eq!(model.get_plan_rule_tolerance().as_str(), "5");

        {
            let session = host.session.borrow();
            assert!(matches!(
                session.history.model.base,
                RoughBase::Block { x_mm, .. } if (x_mm - 42.0).abs() < 1e-9
            ));
            let axis = session.history.model.orientation.expect("an axis");
            assert!((axis.axis.tilt_deg() - 25.0).abs() < 1e-9);
            assert!((axis.axis.azimuth_deg() - 120.0).abs() < 1e-9);
            assert!((axis.second_turn_deg.expect("set") - 45.0).abs() < 1e-9);
            let RuleChoice::Set(plan) = session.history.overrides.plan.choice else {
                panic!("the plan has a rule of its own");
            };
            assert!((plan.tolerance_deg - 5.0).abs() < 1e-9);
            assert!(matches!(
                plan.strength,
                RuleStrength::Preferred { weight_per_deg } if (weight_per_deg - 2.0).abs() < 1e-9
            ));
            let RuleChoice::Set(design) = session.history.overrides.designs[&1].choice else {
                panic!("the design has a rule of its own");
            };
            assert!((design.tolerance_deg - 7.0).abs() < 1e-9);
            let stone = session.history.overrides.stone_choice(0, 0).expect("a choice");
            assert_eq!(stone.reason, "avoids a crack");
        }
        assert_eq!(undo_steps(&host), steps + 8);

        for _ in 0..8 {
            model.invoke_undo_shape();
        }
        let session = host.session.borrow();
        assert_eq!(
            (
                session.history.model.clone(),
                session.history.overrides.clone()
            ),
            before
        );
        drop(session);
        close_planner_window();
    });
}

/// One refused text: the material, the fields to set, the refused field's id and sentence,
/// the reading of that field and a text that is good there.
struct Row {
    material: &'static str,
    custom_angle: bool,
    set: fn(&RoughPlanModel<'_>, &str),
    read: fn(&RoughPlanModel<'_>) -> SharedString,
    bad: &'static str,
    good: &'static str,
    id: &'static str,
    sentence: &'static str,
}

/// Writes `text` into the Tilt field.
fn set_tilt(model: &RoughPlanModel<'_>, text: &str) {
    model.set_axis_tilt(text.into());
}

/// The text of the Tilt field.
fn read_tilt(model: &RoughPlanModel<'_>) -> SharedString {
    model.get_axis_tilt()
}

fn refused_rows() -> [Row; 8] {
    [
        Row {
            material: "Sapphire",
            custom_angle: false,
            set: set_tilt,
            read: read_tilt,
            bad: "abc",
            good: "30",
            id: "axis-tilt",
            sentence: "Tilt must be a number in degrees.",
        },
        Row {
            material: "Sapphire",
            custom_angle: false,
            set: set_tilt,
            read: read_tilt,
            bad: "90.5",
            good: "30",
            id: "axis-tilt",
            sentence: "Tilt must be between 0 and 90 degrees.",
        },
        Row {
            material: "Sapphire",
            custom_angle: false,
            set: |model, text| model.set_axis_azimuth(text.into()),
            read: |model| model.get_axis_azimuth(),
            bad: "361",
            good: "30",
            id: "axis-turn",
            sentence: "Turn must be between 0 and 360 degrees.",
        },
        Row {
            material: "Tanzanite",
            custom_angle: false,
            set: |model, text| model.set_axis_second(text.into()),
            read: |model| model.get_axis_second(),
            bad: "181",
            good: "30",
            id: "axis-second",
            sentence: "Second Axis must be between 0 and 180 degrees.",
        },
        Row {
            material: "Sapphire",
            custom_angle: false,
            set: |model, text| model.set_plan_rule_tolerance(text.into()),
            read: |model| model.get_plan_rule_tolerance(),
            bad: "abc",
            good: "20",
            id: "plan-tolerance",
            sentence: "Tolerance must be a number in degrees.",
        },
        Row {
            material: "Sapphire",
            custom_angle: false,
            set: |model, text| model.set_plan_rule_weight(text.into()),
            read: |model| model.get_plan_rule_weight(),
            bad: "101",
            good: "3",
            id: "plan-weight",
            sentence: "Weight must be between 0 and 100 percent per degree.",
        },
        Row {
            material: "Sapphire",
            custom_angle: true,
            set: |model, text| model.set_plan_rule_tilt(text.into()),
            read: |model| model.get_plan_rule_tilt(),
            bad: "91",
            good: "30",
            id: "plan-tilt",
            sentence: "Tilt must be between 0 and 90 degrees.",
        },
        Row {
            material: "Sapphire",
            custom_angle: true,
            set: |model, text| model.set_plan_rule_azimuth(text.into()),
            read: |model| model.get_plan_rule_azimuth(),
            bad: "x",
            good: "30",
            id: "plan-turn",
            sentence: "Turn must be a number in degrees.",
        },
    ]
}

#[test]
fn a_text_that_is_no_number_stops_the_action_and_stays() {
    for row in refused_rows() {
        on_ui_thread(move || {
            let (_main, host) = planner(row.material);
            let model = host.window.global::<RoughPlanModel>();
            model.invoke_rule_edit(-1, 0, "2".into());
            if row.custom_angle {
                model.invoke_rule_edit(-1, 1, "2".into());
            }
            (row.set)(&model, row.bad);
            model.set_plan_rule_reason("later".into());
            let state = || {
                let session = host.session.borrow();
                (
                    session.history.model.cuts.len(),
                    session.history.can_undo(),
                    session.history.model.base,
                    session.history.overrides.plan.reason.clone(),
                )
            };
            let before = (state(), model.get_open_step());
            let refused = |after: &str| {
                assert_eq!(model.get_refused_field().as_str(), row.id, "{after}");
                assert_eq!(model.get_refused_text().as_str(), row.sentence, "{after}");
                assert_eq!((row.read)(&model).as_str(), row.bad, "{after}");
                assert_eq!((state(), model.get_open_step()), before, "{after}");
                assert_eq!(state().3, "", "{after}");
            };

            model.invoke_undo_shape();
            refused("undo");
            model.invoke_redo_shape();
            refused("redo");
            model.invoke_add_cut(2);
            refused("add cut");
            model.invoke_new_model();
            refused("new");
            host.window.invoke_toggle_step(0);
            refused("toggle step");

            (row.set)(&model, row.good);
            host.window.invoke_toggle_step(0);
            assert_ne!(model.get_open_step(), before.1);
            assert_eq!(model.get_refused_field().as_str(), "");
            close_planner_window();
        });
    }
}

#[test]
fn deleting_the_row_with_the_bad_text_is_allowed() {
    on_ui_thread(|| {
        let (_main, host) = planner("Sapphire");
        let model = host.window.global::<RoughPlanModel>();
        model.invoke_add_cut(2);
        model.invoke_add_cut(2);
        model.invoke_cut_field_edited(0, 5, "abc".into());

        model.invoke_remove_cut(1);
        assert_eq!(model.get_cuts().row_count(), 2);
        model.invoke_remove_cut(0);
        assert_eq!(model.get_cuts().row_count(), 1);
        assert_eq!(settle_typed(&host), Ok(()));
        close_planner_window();
    });
}

#[test]
fn nothing_is_applied_while_a_plan_runs() {
    on_ui_thread(|| {
        let (_main, host) = planner("Sapphire");
        let model = host.window.global::<RoughPlanModel>();
        let tilt = || {
            host.session
                .borrow()
                .history
                .model
                .orientation
                .map(|axis| axis.axis.tilt_deg())
                .expect("an axis")
        };
        model.set_axis_tilt("25".into());
        model.set_running(true);
        assert_eq!(settle_typed(&host), Ok(()));
        assert!(model.invoke_settle_fields());
        assert!((tilt() - 10.0).abs() < 1e-9);
        assert_eq!(model.get_axis_tilt().as_str(), "25");

        model.set_running(false);
        assert_eq!(settle_typed(&host), Ok(()));
        assert!((tilt() - 25.0).abs() < 1e-9);
        close_planner_window();
    });
}

#[test]
fn settle_inputs_checks_the_weight_and_the_material_last() {
    on_ui_thread(|| {
        let (_main, host) = planner("Sapphire");
        let model = host.window.global::<RoughPlanModel>();
        let material = model.get_material_index();

        model.set_weighed_ct("-1".into());
        assert_eq!(
            settle_inputs(&host),
            Err("Weighed carat must be greater than 0 ct.".to_string())
        );
        assert_eq!(model.get_weight_check_level(), 3);

        model.set_weighed_ct("8.9".into());
        model.set_material_index(-1);
        assert_eq!(
            settle_inputs(&host),
            Err(PICK_MATERIAL_MESSAGE.to_string())
        );
        assert_eq!(model.get_error_text().as_str(), PICK_MATERIAL_MESSAGE);

        model.set_rough_x("abc".into());
        model.set_weighed_ct("-1".into());
        assert_eq!(
            settle_inputs(&host),
            Err("Rough X must be a number in mm.".to_string())
        );

        model.set_rough_x("40".into());
        model.set_weighed_ct("8.9".into());
        model.set_material_index(material);
        assert_eq!(settle_inputs(&host), Ok(()));
        close_planner_window();
    });
}
