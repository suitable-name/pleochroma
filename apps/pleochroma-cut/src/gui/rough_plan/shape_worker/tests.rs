use super::*;
use crate::gui::rough_plan::{
    editing::{install_base, read_inputs},
    editor_link::tests::memory_db,
    host::{close_planner_window, host_for_test},
    session::Session,
};
use glam::DVec3;
use pleochroma_cut_core::{
    rough_plan::{BoxFace, RoughCut, orientation::StoneChoice},
    yield_metrics::carat_weight,
};
use pleochroma_cut_ui_units::{on_ui_thread, pump};
use pleochroma_editor::rough_planner::inputs::built_in_choices;

/// `ask` as a request that stays wanted.
fn wrap(ask: &ShapeAsk) -> ShapeRequest {
    ShapeRequest {
        asked: Asked::always(),
        ask: ask.clone(),
    }
}

/// Evaluates `ask` from scratch, as the worker does for its first request.
fn evaluate(ask: &ShapeAsk) -> ShapeResult {
    evaluate_reusing(&wrap(ask), None).0
}

fn ask(model: RoughModel) -> ShapeAsk {
    ShapeAsk {
        model,
        specific_gravity: 2.65,
        material_name: "Quartz".to_string(),
        weighed_ct: None,
        selected_cut: None,
    }
}

fn block() -> RoughModel {
    RoughModel::new(
        RoughBase::Block {
            x_mm: 10.0,
            y_mm: 8.0,
            z_mm: 6.0,
        },
        Vec::new(),
    )
}

/// [`block`] made 12 mm long.
fn long_block() -> RoughModel {
    RoughModel::new(
        RoughBase::Block {
            x_mm: 12.0,
            y_mm: 8.0,
            z_mm: 6.0,
        },
        Vec::new(),
    )
}

fn pebble_base(x_mm: f64) -> RoughBase {
    RoughBase::Pebble {
        x_mm,
        y_mm: 10.0,
        z_mm: 8.0,
    }
}

fn pebble(x_mm: f64) -> RoughModel {
    RoughModel::new(pebble_base(x_mm), Vec::new())
}

/// The block with a corner cut of setbacks 4, 6 and 3 mm, which removes a tetrahedron of
/// 4 * 6 * 3 / 6 = 12 mm^3.
fn cornered_block() -> RoughModel {
    let mut model = block();
    model.cuts.push(RoughCut::Corner {
        faces: [BoxFace::Top, BoxFace::Front, BoxFace::Right],
        setbacks_mm: [4.0, 6.0, 3.0],
    });
    model
}

#[test]
fn a_refused_thread_is_asked_for_again_by_the_next_request() {
    let worker = ShapeWorker::new(Weak::default());
    let fault = crate::harness_support::refuse_next_thread("rough-shape");
    assert!(matches!(
        worker.submit_changed(ask(block())),
        Submitted::Refused { .. }
    ));
    assert!(fault.reached());
    assert!(matches!(
        worker.submit_changed(ask(cornered_block())),
        Submitted::Sent
    ));
}

#[test]
fn a_plain_block_has_its_box_volume_and_a_centred_mesh() {
    let result = evaluate(&ask(block()));
    let output = result.outcome.expect("a plain block is valid");
    assert!((output.measure.volume_mm3 - 480.0).abs() < 1e-6);
    assert!(
        (output.specific_gravity - 2.65).abs() < 1e-12,
        "the gravity is carried for the removed-volume text"
    );
    assert!(
        output.model_text.contains("480 mm³"),
        "{}",
        output.model_text
    );
    assert!(
        output.model_text.contains("Quartz"),
        "{}",
        output.model_text
    );
    assert_eq!(output.check_level, 0);

    let mut low = DVec3::splat(f64::INFINITY);
    let mut high = DVec3::splat(f64::NEG_INFINITY);
    for &p in &output.mesh.positions {
        low = low.min(p);
        high = high.max(p);
    }
    assert!((low + high).length() < 1e-9, "the box center is the origin");
    assert!((high - low - DVec3::new(10.0, 8.0, 6.0)).length() < 1e-9);
}

#[test]
fn a_block_with_an_inclusion_is_drawn_from_its_planes_like_one_without() {
    use pleochroma_cut_core::rough_plan::{PrimitivePose, PrimitiveShape, primitive_mesh};
    let inclusion = primitive_mesh(
        PrimitiveShape::Box { size_mm: [2.0; 3] },
        PrimitivePose::at([5.0, 4.0, 3.0]),
    )
    .expect("a box");
    let with = block()
        .with_inclusions_added(&[inclusion], 0.0)
        .expect("the inclusion fits");
    assert!(with.mesh().is_some(), "the model has a derived mesh");
    let plain = centred_mesh(&block()).expect("valid");
    let drawn = centred_mesh(&with).expect("valid");
    // Face from View and the hover pick the face by its plane id: the six faces keep theirs,
    // and nothing is drawn as the single id 0 of a mesh rough's surface.
    assert_eq!(drawn.facet_id, plain.facet_id);
    assert_eq!(drawn.rings.len(), plain.rings.len());
    assert!(drawn.piece_normals.is_none());
}

/// The C-shaped mesh rough (a 20 mm cube with a 10 x 10 x 20 mm notch in its `+x`
/// face) with its top 2 mm sawn off by a face cut.
fn cut_c_shape() -> RoughModel {
    RoughModel::new(
        crate::gui::rough_plan::obj_import::mesh_base_of(
            crate::gui::rough_plan::obj_import::C_SHAPE_OBJ,
        ),
        vec![RoughCut::Face {
            normal: [0.0, 1.0, 0.0],
            depth_mm: 2.0,
        }],
    )
}

#[test]
fn a_mesh_rough_is_drawn_from_its_clipped_surface_with_cut_faces_by_cut() {
    let model = cut_c_shape();
    let output = evaluate(&ask(model))
        .outcome
        .expect("a valid mesh rough");
    // The mesh volume, less the 20 x 2 x 20 mm slab: the notch is not in the slab.
    assert!(
        (output.measure.volume_mm3 - 5200.0).abs() < 1e-6,
        "{}",
        output.measure.volume_mm3
    );
    let mesh = &output.mesh;
    let pieces = mesh.piece_normals.as_ref().expect("one normal per ring");
    let visible = mesh.edge_visible.as_ref().expect("one flag list per ring");
    assert_eq!(pieces.len(), mesh.rings.len());
    assert_eq!(visible.len(), mesh.rings.len());
    assert!(visible.iter().all(|flags| flags.len() == 3));
    // The cube has six hull planes, so the cut's face is facet 6 and faces +y; every
    // other triangle is the surface, facet 0.
    let cap: Vec<usize> = (0..mesh.rings.len())
        .filter(|&i| mesh.rings[i].0 == 6)
        .collect();
    assert!(!cap.is_empty(), "the cut leaves a face");
    assert!(cap.iter().all(|&i| (pieces[i] - DVec3::Y).length() < 1e-9));
    assert!(
        mesh.rings.iter().all(|(id, _)| *id == 0 || *id == 6),
        "ids: {:?}",
        mesh.rings
            .iter()
            .map(|(id, _)| *id)
            .collect::<BTreeSet<_>>()
    );
    // Flat runs hide their seams; creases and cap boundaries are drawn.
    let drawn = visible.iter().flatten().filter(|&&d| d).count();
    let hidden = visible.iter().flatten().filter(|&&d| !d).count();
    assert!(drawn > 0 && hidden > 0, "drawn {drawn}, hidden {hidden}");
    // The notch's back wall is in the mesh: x = 10 in the rough frame, 0 centred, over
    // 5 < y < 15 (-5 < y < 5 centred).
    assert!(mesh.rings.iter().any(|(id, ring)| {
        *id == 0
            && ring
                .iter()
                .all(|p| p.x.abs() < 1e-9 && p.y.abs() < 5.0 + 1e-9)
    }));
}

#[test]
fn the_selected_cut_reports_the_volume_it_removes() {
    let mut ask = ask(cornered_block());
    ask.selected_cut = Some(0);
    let output = evaluate(&ask).outcome.expect("valid corner cut");
    assert!((output.measure.volume_mm3 - 468.0).abs() < 1e-6);
    let removed = output.removed_mm3.expect("the selected cut has a volume");
    assert!((removed - 12.0).abs() < 1e-6, "removed {removed}");
    assert_eq!(output.selected_cut, Some(0), "the result names its cut");

    ask.selected_cut = Some(5);
    assert!(
        evaluate(&ask)
            .outcome
            .expect("still valid")
            .removed_mm3
            .is_none()
    );
    ask.selected_cut = None;
    let output = evaluate(&ask).outcome.expect("still valid");
    assert!(output.removed_mm3.is_none());
    assert_eq!(output.selected_cut, None);
}

#[test]
fn a_request_that_only_changes_the_cut_reuses_the_mesh_and_measure() {
    let first = ask(cornered_block());
    let (first_result, kept) = evaluate_reusing(&wrap(&first), None);
    let first_output = first_result.outcome.expect("valid");
    assert!(first_output.removed_mm3.is_none());

    let mut second = first;
    second.selected_cut = Some(0);
    let (second_result, kept) = evaluate_reusing(&wrap(&second), kept.as_ref());
    let second_output = second_result.outcome.expect("valid");
    assert!(
        Arc::ptr_eq(&first_output.mesh, &second_output.mesh),
        "the same model keeps its mesh"
    );
    assert_eq!(first_output.measure, second_output.measure);
    let removed = second_output.removed_mm3.expect("the cut has a volume");
    assert!((removed - 12.0).abs() < 1e-6, "removed {removed}");

    // The figure is remembered with the cut it was measured for.
    let kept = kept.expect("the readout is kept");
    assert_eq!(
        kept.selected_cut,
        Some(0),
        "the kept readout belongs to the second request"
    );

    // A different model measures and meshes afresh.
    let mut third = second;
    third.model = block();
    third.selected_cut = None;
    let (third_result, _) = evaluate_reusing(&wrap(&third), Some(&kept));
    let third_output = third_result.outcome.expect("valid");
    assert!(!Arc::ptr_eq(&second_output.mesh, &third_output.mesh));
    assert!((third_output.measure.volume_mm3 - 480.0).abs() < 1e-6);
}

#[test]
fn a_bad_cut_is_reported_with_its_row() {
    let mut model = block();
    model.cuts.push(RoughCut::Edge {
        faces: [BoxFace::Top, BoxFace::Front],
        setbacks_mm: [1.0, 1.0],
    });
    model.cuts.push(RoughCut::Edge {
        faces: [BoxFace::Top, BoxFace::Front],
        setbacks_mm: [-1.0, 1.0],
    });
    let (result, kept) = evaluate_reusing(&wrap(&ask(model)), None);
    let failure = result.outcome.expect_err("negative setback");
    assert!(kept.is_none(), "an invalid model keeps nothing");
    assert!(
        matches!(
            failure,
            ShapeFailure::Invalid(ShapeError::BadSetback { index: 1, .. })
        ),
        "{failure:?}"
    );
    assert_eq!(failure.row(), Some(1));
    assert_eq!(error_row(&ShapeError::NothingLeft), None);
}

#[test]
fn incomplete_reconstruction_leaves_no_mesh_and_keeps_its_reason() {
    use pleochroma::geometry::stone_metrics::SolidIncompleteReason;

    let reason = SolidIncompleteReason::ResourceLimit;
    let error = ShapeError::Incomplete(reason);
    let failure = ShapeFailure::Invalid(error);
    assert_eq!(failure.row(), None);
    assert!(failure.message().contains(&reason.to_string()));
}

#[test]
fn an_internal_failure_names_no_row_and_tells_the_user_to_edit() {
    let failure = ShapeFailure::Internal;
    assert_eq!(failure.row(), None);
    assert_eq!(
        failure.message(),
        "The model could not be evaluated (internal error); edit the model to retry."
    );
    assert_eq!(
        ShapeFailure::Invalid(ShapeError::NothingLeft).message(),
        ShapeError::NothingLeft.to_string()
    );
}

#[test]
fn the_weight_check_uses_the_weighed_carat() {
    let mut ask = ask(block());
    // 480 mm^3 * 2.65 / 200 = 6.36 ct.
    ask.weighed_ct = Some(6.4);
    let output = evaluate(&ask).outcome.expect("valid");
    assert_eq!(output.check_level, 1);
    ask.weighed_ct = Some(3.0);
    assert_eq!(evaluate(&ask).outcome.expect("valid").check_level, 3);
}

#[test]
fn without_a_material_the_model_is_not_accused_of_the_wrong_weight() {
    let mut ask = ask(block());
    ask.specific_gravity = 0.0;
    ask.material_name = String::new();
    ask.weighed_ct = Some(6.4);
    let output = evaluate(&ask).outcome.expect("valid");
    assert_eq!(output.check_level, 0);
    assert!(output.check_text.is_empty(), "{}", output.check_text);
    assert_eq!(output.model_text, "Model 480 mm³");
}

#[test]
fn a_bad_weighed_field_replaces_only_the_weight_check_line() {
    // A valid or empty field leaves the evaluation's line alone.
    assert_eq!(
        weight_check_lines("", "close".to_string(), 2),
        ("close".to_string(), 2)
    );
    assert_eq!(
        weight_check_lines("8,9", "matches".to_string(), 1),
        ("matches".to_string(), 1)
    );
    // Anything else is reported at the "check the model" level, whatever the model says.
    for typed in ["abc", "0", "-1", "inf"] {
        let (text, level) = weight_check_lines(typed, "matches".to_string(), 1);
        assert_eq!(level, 3, "{typed}");
        assert!(text.contains("Weighed carat"), "{typed}: {text}");
    }
    // The model is still evaluated with such a field: the request carries no weighed
    // carat and a block's figures come out as usual.
    let output = evaluate(&ask(block())).outcome.expect("valid block");
    assert_eq!(output.check_level, 0);
    assert!(output.measure.volume_mm3 > 0.0);
}

#[test]
fn a_repeat_asks_no_new_question() {
    let worker = ShapeWorker::new(Weak::default());
    let a = ask(block());
    assert!(a.same_inputs(&a.clone()));
    assert!(matches!(worker.submit_changed(a.clone()), Submitted::Sent));
    let first = worker.newest_asked();
    assert!(matches!(worker.submit_changed(a.clone()), Submitted::Repeat));
    assert!(first.still_wanted());

    let changed = [
        ShapeAsk {
            selected_cut: Some(0),
            ..a.clone()
        },
        ShapeAsk {
            weighed_ct: Some(1.0),
            ..a.clone()
        },
        ShapeAsk {
            material_name: "Beryl".to_string(),
            ..a.clone()
        },
        ShapeAsk {
            specific_gravity: 2.7,
            ..a.clone()
        },
        ShapeAsk {
            model: long_block(),
            ..a.clone()
        },
    ];
    for other in changed {
        assert!(!a.same_inputs(&other));
        worker.invalidate();
        assert!(matches!(worker.submit_changed(a.clone()), Submitted::Sent));
        let mark = worker.newest_asked();
        assert!(matches!(worker.submit_changed(other), Submitted::Sent));
        assert!(!mark.still_wanted());
    }
}

#[test]
fn a_lock_does_not_make_the_running_measurement_unwanted() {
    let worker = ShapeWorker::new(Weak::default());
    assert!(matches!(
        worker.submit_changed(ask(block())),
        Submitted::Sent
    ));
    let request = ShapeRequest {
        asked: worker.newest_asked(),
        ask: ask(block()),
    };
    let result = evaluate_reusing(&request, None).0;

    let mut session = Session::default();
    let before = session.history.revision;
    assert!(session.history.edit_overrides(|rules| {
        rules.set_stone_choice(
            0,
            0,
            StoneChoice {
                locked: true,
                ..StoneChoice::default()
            },
        );
    }));
    assert!(session.history.revision > before);
    assert!(is_wanted(&result), "a lock leaves the rough as it was");

    assert!(matches!(
        worker.submit_changed(ask(long_block())),
        Submitted::Sent
    ));
    assert!(!is_wanted(&result));
    let request = ShapeRequest {
        asked: worker.newest_asked(),
        ask: ask(long_block()),
    };
    let second = evaluate_reusing(&request, None).0;
    assert!(is_wanted(&second));
    worker.invalidate();
    assert!(!is_wanted(&second));
}

#[test]
fn a_pebbles_old_figures_are_unwanted_before_the_wait_is_over() {
    on_ui_thread(|| {
        let worker = ShapeWorker::new(Weak::default());
        let pending_base = |worker: &ShapeWorker| {
            worker
                .pending
                .borrow()
                .as_ref()
                .map(|request| request.ask.model.base)
        };
        assert!(matches!(
            worker.submit_changed(ask(block())),
            Submitted::Sent
        ));
        let of_block = worker.newest_asked();
        assert!(matches!(
            worker.submit_changed(ask(pebble(18.0))),
            Submitted::Sent
        ));
        assert!(!of_block.still_wanted());
        assert!(matches!(
            worker.submit_changed(ask(pebble(19.0))),
            Submitted::Sent
        ));
        assert!(!of_block.still_wanted());
        pump(59);
        assert_eq!(pending_base(&worker), Some(pebble_base(19.0)));
        pump(1);
        assert_eq!(pending_base(&worker), None);

        assert!(matches!(
            worker.submit_changed(ask(pebble(20.0))),
            Submitted::Sent
        ));
        assert!(matches!(
            worker.submit_changed(ask(long_block())),
            Submitted::Sent
        ));
        assert_eq!(pending_base(&worker), None);
        let of_long_block = worker.newest_asked();
        pump(100);
        assert_eq!(pending_base(&worker), None);
        assert!(of_long_block.still_wanted());
    });
}

/// The evaluation of the session's model, as the worker answers the newest request.
fn result_of(host: &Rc<Host>) -> ShapeResult {
    let inputs = read_inputs(host);
    let request = ShapeRequest {
        asked: host.shape.newest_asked(),
        ask: ShapeAsk {
            model: host.session.borrow().history.model.clone(),
            specific_gravity: inputs.specific_gravity,
            material_name: inputs.material_name,
            weighed_ct: inputs.weighed_ct,
            selected_cut: inputs.selected_cut,
        },
    };
    evaluate_reusing(&request, None).0
}

fn install_block(host: &Rc<Host>, x_mm: f64) {
    install_base(
        host,
        RoughBase::Block {
            x_mm,
            y_mm: 8.0,
            z_mm: 6.0,
        },
    );
}

/// A panic of a withdrawn request changes nothing; one of the newest request is shown, and the
/// same inputs may be sent again.
fn a_panic_is_shown_only_while_its_request_is_wanted(host: &Rc<Host>) {
    let model = host.window.global::<RoughPlanModel>();
    let question = Question::default();
    let withdrawn = question.ask();
    question.ask();
    apply_internal_failure(host, withdrawn);
    assert_eq!(model.get_model_error().as_str(), "");
    assert!(host.shape.last.borrow().is_some());
    apply_internal_failure(host, host.shape.newest_asked());
    assert_eq!(model.get_model_error().as_str(), INTERNAL_ERROR_TEXT);
    assert!(host.shape.last.borrow().is_none());
}

#[test]
fn an_answer_lands_in_the_window_after_a_lock() {
    on_ui_thread(|| {
        let (_main, host) = host_for_test(&memory_db());
        let choices = built_in_choices();
        let quartz = choices
            .iter()
            .position(|choice| choice.name == "Quartz")
            .expect("a built-in material");
        let gravity = choices[quartz].specific_gravity;
        host.session.borrow_mut().choices = choices;
        let model = host.window.global::<RoughPlanModel>();
        model.set_material_index(i32::try_from(quartz).expect("a short list"));

        install_block(&host, 10.0);
        let old = result_of(&host);
        install_block(&host, 12.0);
        {
            let mut session = host.session.borrow_mut();
            assert!(session.history.edit_overrides(|rules| {
                rules.set_stone_choice(
                    0,
                    0,
                    StoneChoice {
                        locked: true,
                        ..StoneChoice::default()
                    },
                );
            }));
            session.after_history();
        }
        let new = result_of(&host);

        apply_result(&host, old);
        assert_eq!(model.get_model_text().as_str(), "");
        apply_result(&host, new);
        let measure = long_block().measure().expect("measures");
        assert_eq!(
            model.get_model_text().as_str(),
            model_text(&measure, gravity, "Quartz")
        );
        assert!(host.session.borrow().model_measure.is_some());

        install_block(&host, 14.0);
        {
            let mut session = host.session.borrow_mut();
            session.fit_pending = true;
            session.carat_shown = Some("8.90".to_string());
        }
        model.set_weighed_ct("3.40".into());
        let third = result_of(&host);
        apply_result(&host, third);
        assert!(!host.session.borrow().fit_pending);
        let volume = host
            .session
            .borrow()
            .history
            .model
            .measure()
            .expect("measures")
            .volume_mm3;
        assert!((carat_weight(volume, gravity) - 3.40).abs() < 0.001);

        a_panic_is_shown_only_while_its_request_is_wanted(&host);
        close_planner_window();
    });
}

#[test]
fn a_refused_measurement_is_told_apart_from_a_repeat() {
    let worker = ShapeWorker::new(Weak::default());
    assert!(matches!(
        worker.submit_changed(ask(block())),
        Submitted::Sent
    ));
    assert!(matches!(
        worker.submit_changed(ask(block())),
        Submitted::Repeat
    ));

    let worker = ShapeWorker::refusing();
    for _ in 0..2 {
        let Submitted::Refused { asked, error } = worker.submit_changed(ask(block())) else {
            panic!("a refusal is neither sent nor a repeat");
        };
        assert!(asked.still_wanted());
        assert_ne!(error, "");
        assert!(worker.last.borrow().is_none());
    }
}

#[test]
fn only_a_judged_model_is_remembered() {
    let found = ShapeFailure::Invalid(ShapeError::NothingLeft)
        .impossible(&block())
        .expect("an invalid model is remembered");
    assert_eq!(
        found.reason_for(&block()),
        Some(ShapeError::NothingLeft.to_string().as_str())
    );
    for failure in [
        ShapeFailure::Internal,
        ShapeFailure::NotStarted("limit".into()),
    ] {
        assert_eq!(failure.impossible(&block()), None);
    }
}

#[test]
fn a_refused_measurement_reads_as_a_model_error() {
    let failure = ShapeFailure::NotStarted("limit".into());
    assert_eq!(
        failure.message(),
        "The rough could not be measured: the worker thread could not be created (limit). \
         Edit the model to try again."
    );
    assert_eq!(failure.row(), None);
}

#[test]
fn a_refusal_after_the_pebbles_wait_reaches_the_window() {
    on_ui_thread(|| {
        let (_main, host) = host_for_test(&memory_db());
        install_base(
            &host,
            RoughBase::Block {
                x_mm: 10.0,
                y_mm: 8.0,
                z_mm: 6.0,
            },
        );
        let model = host.window.global::<RoughPlanModel>();
        let worker = ShapeWorker::refusing();
        assert!(matches!(
            worker.submit_changed(ask(pebble(18.0))),
            Submitted::Sent
        ));
        pump(59);
        assert_eq!(model.get_model_error().as_str(), "");
        pump(1);
        assert!(
            model
                .get_model_error()
                .starts_with("The rough could not be measured: "),
            "{}",
            model.get_model_error()
        );
        assert!(worker.last.borrow().is_none());
        close_planner_window();
    });
}

#[test]
fn the_removed_line_names_volume_and_carats() {
    // 84 * 2.6 / 200 = 1.092 ct.
    assert_eq!(removed_text(84.0, 2.6), "removes 84 mm³ (1.09 ct)");
}
