use super::*;
use crate::gui::rough_plan::{
    carat,
    editor_link::tests::memory_db,
    host::{close_planner_window, host_for_test},
    mesh_task::BUSY_MESSAGE,
    shape_worker::Measured,
};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::rough_planner::inputs::built_in_choices;

/// A 10 x 8 x 6 mm block without cuts or inclusions.
fn block() -> RoughModel {
    let base = RoughBase::Block {
        x_mm: 10.0,
        y_mm: 8.0,
        z_mm: 6.0,
    };
    RoughModel::new(base, Vec::new())
}

/// A sphere of 1 mm in the middle of the block.
fn sphere() -> RoughMesh {
    primitive_in_rough(
        InclusionKind::Sphere,
        ["1", "", ""],
        [Some(5.0), Some(4.0), Some(3.0)],
        &block().base,
    )
    .expect("a sphere")
}

#[test]
fn locating_is_offered_for_a_rough_with_a_mesh_and_nothing_is_built() {
    use crate::gui::rough_plan::obj_import::{C_SHAPE_OBJ, CUBE_OBJ, mesh_base_of};

    on_ui_thread(|| {
        let (_main, host) = host_for_test(&memory_db());
        let model = host.window.global::<RoughPlanModel>();
        for (base, locate, placement) in [
            (block().base, false, true),
            (mesh_base_of(CUBE_OBJ), false, false),
            (mesh_base_of(C_SHAPE_OBJ), true, false),
        ] {
            host.session.borrow_mut().history.model = RoughModel::new(base, Vec::new());
            push(&host);
            assert_eq!(model.get_locate_possible(), locate, "{base:?}");
            assert_eq!(
                model.get_inclusion_placement_possible(),
                placement,
                "{base:?}"
            );
        }
        close_planner_window();
    });
}

/// Every way into a mesh job shows the refusal and leaves the running one and the model alone.
#[test]
fn the_callers_show_a_refusal_and_keep_the_running_read() {
    on_ui_thread(|| {
        let (_main, host) = host_for_test(&memory_db());
        let model = host.window.global::<RoughPlanModel>();
        let with_sphere = add_inclusion(&block(), &sphere(), 0.3).expect("fits");
        {
            let mut session = host.session.borrow_mut();
            session.choices = built_in_choices();
            session.history.model = with_sphere.clone();
        }
        model.set_material_index(0);
        resync(&host, true);
        {
            let mut session = host.session.borrow_mut();
            session.model_measure = Some(Measured {
                measure: with_sphere.measure().expect("measures"),
                asked: host.shape.newest_asked(),
            });
            session.mesh_jobs.begin().expect("free");
        }
        model.set_weighed_ct("5".into());
        model.set_scan_progress(0.4);

        let refused = |call: &dyn Fn()| {
            model.set_error_text("".into());
            call();
            assert_eq!(model.get_error_text(), BUSY_MESSAGE);
            assert!((model.get_scan_progress() - 0.4).abs() < f32::EPSILON);
            assert_eq!(host.session.borrow().history.model, with_sphere);
        };
        refused(&|| {
            read_inclusion(
                &host,
                PathBuf::from("second.obj"),
                MeshUnit::Millimetre,
                0.3,
                [None; 3],
            );
        });
        refused(&|| remove(&host, 0));
        refused(&|| add_inclusion_to_rough(&host, sphere(), 0.3));
        refused(&|| carat::fit_to_weight(&host));

        let notified = Rc::new(std::cell::Cell::new(false));
        let flag = Rc::clone(&notified);
        let started = add_inclusion_notify(&host, sphere(), 0.3, move |_, _| flag.set(true));
        assert_eq!(started, Err(BUSY_MESSAGE.to_owned()));
        assert!(!notified.get());
        close_planner_window();
    });
}

/// A number of the new inclusion that cannot be read marks its field.
#[test]
fn the_refused_number_of_a_new_inclusion_is_marked() {
    use crate::gui::rough_plan::test_host;

    type Typed = fn(&RoughPlanModel<'_>);

    on_ui_thread(|| {
        let (_main, host) = host_for_test(&memory_db());
        test_host::sapphire(&host);
        test_host::block(&host, ["40", "30", "25"]);
        let model = host.window.global::<RoughPlanModel>();
        let good = || {
            model.set_inclusion_kind_index(3);
            model.set_inclusion_margin("0.3".into());
            model.set_inclusion_x_mm("10".into());
            model.set_inclusion_y_mm("10".into());
            model.set_inclusion_z_mm("10".into());
            model.set_inclusion_size_x_mm("3".into());
            model.set_inclusion_size_y_mm("3".into());
            model.set_inclusion_size_z_mm("3".into());
        };
        let rows: [(Typed, &str); 9] = [
            (|m| m.set_inclusion_margin("x".into()), "inclusion-margin"),
            (|m| m.set_inclusion_x_mm("x".into()), "inclusion-x"),
            (|m| m.set_inclusion_y_mm("x".into()), "inclusion-y"),
            (|m| m.set_inclusion_z_mm("x".into()), "inclusion-z"),
            (|m| m.set_inclusion_size_x_mm("".into()), "inclusion-size-x"),
            (|m| m.set_inclusion_size_y_mm("".into()), "inclusion-size-y"),
            (|m| m.set_inclusion_size_z_mm("".into()), "inclusion-size-z"),
            (
                |m| {
                    m.set_inclusion_kind_index(1);
                    m.set_inclusion_size_x_mm("".into());
                    m.set_inclusion_size_y_mm("".into());
                },
                "inclusion-size-x",
            ),
            (
                |m| {
                    m.set_inclusion_kind_index(1);
                    m.set_inclusion_size_y_mm("".into());
                },
                "",
            ),
        ];
        for (typed, field) in rows {
            good();
            typed(&model);

            start_add(&host);

            assert_eq!(model.get_refused_field().as_str(), field);
            assert_eq!(model.get_error_text().is_empty(), field.is_empty(), "{field}");
            if field == "inclusion-x" {
                assert_eq!(
                    model.get_error_text(),
                    "The inclusion's X position must be a number in mm. Leave it empty for the \
                     rough's center."
                );
            }
        }
        mesh_task::cancel(&host);
        close_planner_window();
    });
}

/// Each kind reads the sizes it takes, a mesh file none.
#[test]
fn a_kind_reads_only_its_own_sizes() {
    assert_eq!(
        refused_number(InclusionKind::MeshFile, ["10"; 3], [""; 3]),
        None
    );
    assert_eq!(
        refused_number(InclusionKind::Ellipsoid, ["10"; 3], ["3", "0", ""]),
        Some("inclusion-size-y")
    );
}

/// The four ends of an inclusion job.
#[test]
fn the_end_of_an_inclusion_job_reaches_the_window_and_the_locate_tool() {
    on_ui_thread(|| {
        let (_main, host) = host_for_test(&memory_db());
        let model = host.window.global::<RoughPlanModel>();
        let before = block();
        let updated = add_inclusion(&before, &sphere(), 0.3).expect("fits");
        host.session.borrow_mut().history.model = before.clone();
        host.session.borrow_mut().history.commit();
        let end = |result| {
            model.set_error_text("".into());
            finish(
                &host,
                &before,
                result,
                "Inclusion not added:",
                "Inclusion added.",
            )
        };

        assert_eq!(end(Ok(updated.clone())), Ok(()));
        assert_eq!(host.session.borrow().history.model.inclusions, updated.inclusions);
        assert_eq!(model.get_status_text(), "Inclusion added.");
        assert!(host.session.borrow_mut().history.undo_step());
        assert_eq!(host.session.borrow().history.model, before);

        assert_eq!(end(Err(JobEnd::Failed("x".into()))), Err("x".to_owned()));
        assert_eq!(model.get_error_text(), "Inclusion not added: x");

        assert_eq!(
            end(Err(JobEnd::RoughReplaced)),
            Err("The rough was replaced meanwhile, so nothing was added.".to_owned())
        );
        assert_eq!(model.get_error_text(), "");

        host.session.borrow_mut().history.model.base = RoughBase::Block {
            x_mm: 11.0,
            y_mm: 8.0,
            z_mm: 6.0,
        };
        let changed = host.session.borrow().history.model.clone();
        assert_eq!(end(Ok(updated)), Err(ROUGH_CHANGED_MESSAGE.to_owned()));
        assert_eq!(model.get_error_text(), ROUGH_CHANGED_MESSAGE);
        assert_eq!(host.session.borrow().history.model, changed);
        close_planner_window();
    });
}
