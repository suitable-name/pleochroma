//! The carat field: the model's own weight until a weighed carat is typed over it, and
//! the Fit to Weight action that scales the model to the typed weight.
//!
//! The field follows the model (every size, cut or material change rewrites it with the
//! model's carat for the picked material) as long as it holds the text the window wrote
//! last. Text typed over it is a weighed carat: the field keeps it, the weight check
//! compares it with the model, and Fit to Weight scales every length of the model by the
//! cube root of the carat ratio (one undo step), after which the field follows the model
//! again.

use super::{
    editing::{push_history_flags, read_inputs, readout_inputs_changed, resync},
    host::{Host, answer},
    mesh_task::{self, JobEnd},
    saved::show_error,
    session::Session,
    settle,
    shape_worker::{ShapeOutput, set_weight_check},
};
use crate::{RoughPlanModel, gui::messages::MessageKind};
use pleochroma_cut_core::{
    rough_plan::{RoughMeasure, RoughModel, readout::scaled_model, shape::hull::SourceFrame},
    yield_metrics::carat_weight,
};
use pleochroma_editor::rough_planner::{
    base::plan_refusal,
    carat::{
        NO_WEIGHING_MESSAGE, failure_text, fit_factor, is_typed_text, model_carat_text,
        typed_carat, typed_of,
    },
    inputs::MODEL_CHANGED_MESSAGE,
};
use slint::ComponentHandle;
use std::rc::Rc;

/// Whether the carat field holds a typed weight rather than the carat the window wrote.
fn is_typed(host: &Rc<Host>, text: &str) -> bool {
    is_typed_text(host.session.borrow().carat_shown.as_deref(), text)
}

/// The text typed over the model's own carat, empty while the field holds the carat the
/// window wrote: that display is rounded and may read "0.00", so it is
/// never a weighing, a check input or a saved weighed carat.
pub(super) fn typed_text(host: &Rc<Host>) -> String {
    let text = host.window.global::<RoughPlanModel>().get_weighed_ct();
    typed_of(host.session.borrow().carat_shown.as_deref(), text.as_str()).to_owned()
}

/// Records a write of `text` into the carat field on `session`:
/// `shown` is the text the window calculated for the model (`Some`), which the field follows
/// until the user types over it; `None` for any text the window did not calculate (a
/// weighing opened from a saved plan, or an empty field). Returns `text` for the field.
pub(super) fn mark_field(session: &mut Session, text: String, shown: Option<&str>) -> String {
    session.carat_shown = shown.map(str::to_owned);
    text
}

/// Writes the carat field and its display mark together: `text`
/// goes into the field and `session.carat_shown` is set by [`mark_field`]. Every write of
/// the window's code goes through here, so the field and its mark cannot disagree.
pub(super) fn write_field(host: &Host, text: &str, shown: Option<&str>) {
    let text = mark_field(&mut host.session.borrow_mut(), text.to_owned(), shown);
    host.window
        .global::<RoughPlanModel>()
        .set_weighed_ct(text.into());
}

/// The measurement a Fit to Weight may use.
pub(super) enum FitMeasure {
    /// The measurement belongs to the session's current model.
    Current(RoughMeasure),
    /// There is no measurement of the current model yet: wait for its evaluation.
    Waiting,
}

/// The measurement of the session's current model, or that there is none yet: a measurement of
/// the previous size must never scale the new one. A rough without a size or an impossible one
/// never gets here.
pub(super) fn fit_measure(session: &Session) -> FitMeasure {
    match &session.model_measure {
        Some(measured) if measured.asked.still_wanted() => FitMeasure::Current(measured.measure),
        _ => FitMeasure::Waiting,
    }
}

/// What a Fit to Weight does with the session's measurement.
#[derive(Debug, PartialEq)]
pub(super) enum FitStep {
    /// Fit against this measurement of the current model.
    Run(RoughMeasure),
    /// The measurement is not there yet: the Fit is queued (`fit_pending`) for the next one.
    Queued,
}

/// Decides the step of a Fit to Weight and queues it when there is no current measurement. A
/// rough without a size or an impossible one never gets here.
pub(super) fn fit_step(session: &mut Session) -> FitStep {
    match fit_measure(session) {
        FitMeasure::Current(measure) => FitStep::Run(measure),
        FitMeasure::Waiting => {
            session.fit_pending = true;
            FitStep::Queued
        }
    }
}

/// The weighed carat typed into the carat field: `None` while the field holds the
/// model's own carat (or nothing).
///
/// # Errors
///
/// Returns the message for a typed text that is not a positive number.
pub(super) fn weighed_input(host: &Rc<Host>) -> Result<Option<f64>, String> {
    let text = host.window.global::<RoughPlanModel>().get_weighed_ct();
    let session = host.session.borrow();
    typed_carat(session.carat_shown.as_deref(), text.as_str()).map_err(String::from)
}

/// Shows the carat field and the weight check after an evaluation: a typed weight stays,
/// with the check against the model; otherwise the field is rewritten with the model's
/// carat and no check is shown.
pub(super) fn show(host: &Rc<Host>, model: &RoughPlanModel<'_>, output: &ShapeOutput) {
    let text = model.get_weighed_ct();
    if is_typed(host, text.as_str()) {
        set_weight_check(host, model, output.check_text.clone(), output.check_level);
        return;
    }
    if output.specific_gravity > 0.0 {
        let carat = model_carat_text(output.measure.volume_mm3, output.specific_gravity);
        write_field(host, &carat, Some(&carat));
    }
    set_weight_check(host, model, String::new(), 0);
}

/// Whether scaling `model` rebuilds meshes, which takes a worker thread: an imported mesh
/// (its mesh and its hull) and a rough with inclusions (each shell with its search tree).
///
/// Nothing is built to answer this.
fn scales_in_background(model: &RoughModel) -> bool {
    !model.inclusions.is_empty() || model.base.has_mesh()
}

/// What a Fit to Weight was computed for besides the model: the typed weight and the
/// material's specific gravity.
struct FitInputs {
    text: String,
    specific_gravity: f64,
}

impl FitInputs {
    /// Whether the window still holds the target `typed` and gravity `gravity` the fit was
    /// computed for.
    fn still_current(&self, typed: &str, gravity: f64) -> bool {
        self.text == typed && self.specific_gravity.to_bits() == gravity.to_bits()
    }
}

/// Takes the Fit to Weight that waited for a measurement: true once, when one was queued.
pub(super) fn take_pending_fit(session: &mut Session) -> bool {
    std::mem::take(&mut session.fit_pending)
}

/// Makes `scaled` the session's model, as one undo step, when the model is still
/// `original`: the weighed carat `text` was fitted for that model, and a model that was
/// edited meanwhile (a mesh is scaled in the background) is left as the user made it.
///
/// A refusal shows on the window's error line, like a failed OBJ import, and not as a model
/// error: the model on screen is unchanged and valid, so Plan must stay available (a model
/// error keeps Plan off until the next edit).
fn apply_fitted(
    host: &Rc<Host>,
    original: &RoughModel,
    source: Option<SourceFrame>,
    scaled: RoughModel,
    factor: f64,
    fitted: FitInputs,
) {
    // The target weight and the material are rechecked as well: a mesh is scaled in the
    // background, and a changed target or material makes the factor wrong.
    let unchanged = {
        let session = host.session.borrow();
        session.history.model == *original && session.history.source_frame == source
    } && fitted
        .still_current(&typed_text(host), read_inputs(host).specific_gravity);
    let text = fitted.text;
    if !unchanged {
        show_error(host, MODEL_CHANGED_MESSAGE);
        return;
    }
    let scaled_source = source.map(|source| SourceFrame {
        scale: source.scale * factor,
        offset: source.offset * factor,
    });
    if scaled_source.is_some_and(|frame| {
        !frame.scale.is_finite() || frame.scale <= 0.0 || !frame.offset.is_finite()
    }) {
        show_error(
            host,
            "The scaled scan coordinates are outside the supported range.",
        );
        return;
    }
    let recorded = {
        let mut session = host.session.borrow_mut();
        session.history.model = scaled;
        session.history.source_frame = scaled_source;
        let recorded = session.history.commit();
        session.after_history();
        recorded
    };
    write_field(host, &text, Some(&text));
    if recorded {
        push_history_flags(host);
    }
    resync(host, true);
}

/// The Fit to Weight button: scales every length of the model so that its carat equals
/// the typed weight, as one undo step. A typed weight that already matches the model (the
/// scale is within 0.01 % of 1) only hands the field back to the model.
///
/// A mesh rough and a rough with inclusions are scaled on a worker thread (see
/// [`mesh_task`]); every other rough is scaled at once.
pub(super) fn fit_to_weight(host: &Rc<Host>) {
    if let Err(message) = settle::settle_inputs(host) {
        show_error(host, &message);
        return;
    }
    let Ok(Some(target)) = weighed_input(host) else {
        // `settle_inputs` refused a text that is no weight, so nothing is typed here.
        settle::refuse(host, "carat", NO_WEIGHING_MESSAGE);
        answer(host, NO_WEIGHING_MESSAGE, MessageKind::Info);
        return;
    };
    let refusal = {
        let session = host.session.borrow();
        plan_refusal(
            &session.history.model,
            !session.bad_fields.is_empty(),
            session.impossible.as_ref(),
        )
    };
    if let Some(why) = refusal {
        answer(host, &why, MessageKind::Info);
        return;
    }
    // The step is bound first: the session borrow of the match scrutinee would otherwise live
    // across the arms.
    let step = fit_step(&mut host.session.borrow_mut());
    let measure = match step {
        FitStep::Run(measure) => measure,
        // The measurement of a changed or a new rough is on its way; the Fit runs with it.
        FitStep::Queued => return,
    };
    let text = typed_text(host);
    let specific_gravity = read_inputs(host).specific_gravity;
    let current = carat_weight(measure.volume_mm3, specific_gravity);
    let Some(factor) = fit_factor(current, target) else {
        write_field(host, &text, Some(&text));
        readout_inputs_changed(host);
        return;
    };
    let fitted = FitInputs {
        text,
        specific_gravity,
    };
    // A new attempt clears the last failure, as the OBJ import does.
    show_error(host, "");
    let (original, source) = {
        let session = host.session.borrow();
        (session.history.model.clone(), session.history.source_frame)
    };
    if !scales_in_background(&original) {
        match scaled_model(&original, factor) {
            Ok(scaled) => apply_fitted(host, &original, source, scaled, factor, fitted),
            Err(message) => show_error(host, &failure_text(&message)),
        }
        return;
    }
    let job_model = original.clone();
    let started = mesh_task::spawn(
        host,
        "Scaling the mesh...",
        move || scaled_model(&job_model, factor),
        move |host, result| match result {
            Ok(scaled) => apply_fitted(host, &original, source, scaled, factor, fitted),
            Err(JobEnd::Failed(message)) => show_error(host, &failure_text(&message)),
            Err(JobEnd::RoughReplaced) => {}
        },
    );
    if let Err(refusal) = started {
        show_error(host, &refusal);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        MessageModel,
        gui::{
            background::Question,
            rough_plan::{
                editor_link::tests::memory_db,
                host::{close_planner_window, host_for_test},
                shape_worker::{Measured, answer_now, fail_now},
                test_host,
            },
        },
    };
    use pleochroma_cut_core::rough_plan::{RoughBase, RoughCut};
    use pleochroma_cut_ui_units::on_ui_thread;
    use pleochroma_editor::rough_planner::{
        base::ImpossibleModel,
        inputs::{NO_SIZE_MESSAGE, PICK_MATERIAL_MESSAGE},
        texts::INTERNAL_ERROR_TEXT,
    };

    /// A measurement of the previous size is never handed to Fit to Weight: once a newer one
    /// was asked for, Fit waits for it. The history's revision alone says nothing about it.
    #[test]
    fn fit_to_weight_uses_only_the_measurement_of_the_current_model() {
        let measure = block_with_a_face_cut(10.0).measure().expect("measures");
        let question = Question::default();
        let mut session = Session::default();
        assert!(matches!(fit_measure(&session), FitMeasure::Waiting));
        session.model_measure = Some(Measured {
            measure,
            asked: question.ask(),
        });
        assert!(matches!(fit_measure(&session), FitMeasure::Current(m) if m == measure));
        // A lock or a rule moves the revision on; the rough is the same.
        session.history.revision += 1;
        assert!(matches!(fit_measure(&session), FitMeasure::Current(m) if m == measure));
        // The size was doubled: a newer measurement is under way.
        question.ask();
        assert!(matches!(fit_measure(&session), FitMeasure::Waiting));
    }

    /// The Fit step of a stale measurement queues the Fit and hands back no measure, with no
    /// session borrow held (the step takes the session itself).
    #[test]
    fn a_fit_on_a_stale_measurement_is_queued_and_a_current_one_runs() {
        let measure = block_with_a_face_cut(10.0).measure().expect("measures");
        let question = Question::default();
        let mut session = Session::default();
        assert_eq!(fit_step(&mut session), FitStep::Queued);
        assert!(session.fit_pending);
        session.fit_pending = false;
        session.model_measure = Some(Measured {
            measure,
            asked: question.ask(),
        });
        assert_eq!(fit_step(&mut session), FitStep::Run(measure));
        question.ask();
        assert_eq!(fit_step(&mut session), FitStep::Queued);
        assert!(session.fit_pending);
    }

    /// The write step under `write_field` and `open_carat` marks a
    /// text the window calculated as its display, while a text it did not calculate (a saved
    /// weighing, or an empty field) carries no mark and stays a weighing.
    #[test]
    fn the_display_mark_follows_only_the_texts_the_window_calculated() {
        let mut session = Session::default();
        let text = mark_field(&mut session, "3.40".to_owned(), Some("3.40"));
        assert_eq!(session.carat_shown.as_deref(), Some("3.40"));
        assert_eq!(typed_of(session.carat_shown.as_deref(), &text), "");
        let text = mark_field(&mut session, "8.95".to_owned(), None);
        assert_eq!(session.carat_shown, None);
        assert_eq!(typed_of(session.carat_shown.as_deref(), &text), "8.95");
        let text = mark_field(&mut session, String::new(), None);
        assert_eq!(session.carat_shown, None);
        assert_eq!(typed_of(session.carat_shown.as_deref(), &text), "");
    }

    /// A mesh scale finishing after the target or the material
    /// changed is refused, and a queued Fit runs exactly once.
    #[test]
    fn a_fit_is_recomputed_when_target_or_gravity_changed_during_the_scale() {
        let fitted = FitInputs {
            text: "3.40".to_string(),
            specific_gravity: 2.65,
        };
        assert!(fitted.still_current("3.40", 2.65));
        assert!(!fitted.still_current("3.50", 2.65), "the target changed");
        assert!(!fitted.still_current("3.40", 3.98), "the material changed");
        let mut session = Session::default();
        assert!(!take_pending_fit(&mut session));
        session.fit_pending = true;
        assert!(take_pending_fit(&mut session));
        assert!(!take_pending_fit(&mut session), "a queued Fit runs once");
    }

    fn block_with_a_face_cut(x_mm: f64) -> RoughModel {
        RoughModel::new(
            RoughBase::Block {
                x_mm,
                y_mm: 8.0,
                z_mm: 6.0,
            },
            vec![RoughCut::Face {
                normal: [0.0, 1.0, 0.0],
                depth_mm: 1.0,
            }],
        )
    }

    /// A planner with Sapphire and no size.
    fn planner() -> (crate::MainWindow, Rc<Host>) {
        let (main, host) = host_for_test(&memory_db());
        test_host::sapphire(&host);
        (main, host)
    }

    #[test]
    fn fit_to_weight_takes_the_carat_that_was_just_typed() {
        on_ui_thread(|| {
            let (_main, host) = planner();
            test_host::block(&host, ["40", "30", "25"]);
            answer_now(&host);
            let model = host.window.global::<RoughPlanModel>();
            model.set_weighed_ct("50".into());
            model.invoke_fit_to_weight();
            answer_now(&host);
            assert_ne!(model.get_rough_x().as_str(), "40");
            assert!(model.get_model_text().contains("50.00 ct"));
            assert!(model.get_can_undo());
            model.invoke_undo_shape();
            assert_eq!(model.get_rough_x().as_str(), "40");
            close_planner_window();
        });
    }

    #[test]
    fn fit_to_weight_says_what_is_missing() {
        /// What one press says: the message, the marked field and the error line.
        fn press(prepare: impl FnOnce(&Rc<Host>), said: [&'static str; 3]) {
            let (_main, host) = planner();
            host.window.show().expect("the planner shows");
            prepare(&host);
            let model = host.window.global::<RoughPlanModel>();
            let size = model.get_rough_x();
            model.invoke_fit_to_weight();
            let messages = host.window.global::<MessageModel>();
            assert_eq!(messages.get_text().as_str(), said[0]);
            assert_eq!(model.get_refused_field().as_str(), said[1]);
            assert_eq!(model.get_error_text().as_str(), said[2]);
            assert_eq!(model.get_rough_x(), size);
            assert!(!host.session.borrow().fit_pending);
            close_planner_window();
        }
        fn weigh(host: &Rc<Host>, text: &str) {
            host.window
                .global::<RoughPlanModel>()
                .set_weighed_ct(text.into());
        }
        fn sized(host: &Rc<Host>) {
            test_host::block(host, ["40", "30", "25"]);
        }

        on_ui_thread(|| {
            press(
                |host| {
                    sized(host);
                    answer_now(host);
                },
                [NO_WEIGHING_MESSAGE, "carat", ""],
            );
        });
        on_ui_thread(|| {
            press(|host| weigh(host, "50"), [NO_SIZE_MESSAGE, "", ""]);
        });
        on_ui_thread(|| {
            press(
                |host| {
                    sized(host);
                    let judged = host.session.borrow().history.model.clone();
                    host.session.borrow_mut().impossible = Some(ImpossibleModel::new(
                        judged,
                        "The cuts leave nothing.".into(),
                    ));
                    weigh(host, "50");
                },
                ["The cuts leave nothing.", "", ""],
            );
        });
        on_ui_thread(|| {
            press(
                |host| {
                    sized(host);
                    host.window
                        .global::<RoughPlanModel>()
                        .set_material_index(-1);
                    weigh(host, "50");
                },
                ["", "material", PICK_MATERIAL_MESSAGE],
            );
        });
        on_ui_thread(|| {
            press(
                |host| {
                    sized(host);
                    weigh(host, "abc");
                },
                ["", "carat", "Weighed carat must be a number in ct."],
            );
        });
    }

    #[test]
    fn fit_to_weight_corrects_a_size_first() {
        on_ui_thread(|| {
            let (_main, host) = planner();
            test_host::block(&host, ["40", "30", "25"]);
            answer_now(&host);
            let model = host.window.global::<RoughPlanModel>();
            model.set_rough_x("abc".into());
            model.invoke_base_field_committed();
            assert!(model.get_model_error().starts_with("Rough X"));
            model.set_rough_x("42".into());
            model.set_weighed_ct("50".into());
            model.invoke_fit_to_weight();
            assert!(host.session.borrow().fit_pending);
            answer_now(&host);
            assert!(!host.session.borrow().fit_pending);
            answer_now(&host);
            assert_eq!(model.get_model_error().as_str(), "");
            assert!(model.get_model_text().contains("50.00 ct"));
            close_planner_window();
        });
    }

    /// Sizes and a weight typed into an empty planner, and one press.
    fn pressed_before_any_measurement() -> (crate::MainWindow, Rc<Host>) {
        let (main, host) = planner();
        let model = host.window.global::<RoughPlanModel>();
        model.set_rough_x("40".into());
        model.set_rough_y("30".into());
        model.set_rough_z("25".into());
        model.set_weighed_ct("50".into());
        model.invoke_fit_to_weight();
        assert!(host.session.borrow().fit_pending);
        assert_eq!(model.get_error_text().as_str(), "");
        (main, host)
    }

    #[test]
    fn a_press_before_the_first_measurement_waits_for_it() {
        on_ui_thread(|| {
            let (_main, host) = pressed_before_any_measurement();
            let model = host.window.global::<RoughPlanModel>();
            answer_now(&host);
            answer_now(&host);
            assert!(model.get_model_text().contains("50.00 ct"));
            assert!(!host.session.borrow().fit_pending);
            close_planner_window();
        });
        on_ui_thread(|| {
            let (_main, host) = pressed_before_any_measurement();
            let model = host.window.global::<RoughPlanModel>();
            fail_now(&host);
            assert!(!host.session.borrow().fit_pending);
            assert_eq!(model.get_model_error().as_str(), INTERNAL_ERROR_TEXT);
            assert_eq!(model.get_rough_x().as_str(), "40");
            close_planner_window();
        });
    }

    #[test]
    fn scaling_a_model_multiplies_the_base_and_every_cut_length() {
        let scaled = scaled_model(&block_with_a_face_cut(10.0), 2.0).expect("a valid rough");
        assert_eq!(
            scaled.base,
            RoughBase::Block {
                x_mm: 20.0,
                y_mm: 16.0,
                z_mm: 12.0,
            }
        );
        assert_eq!(
            scaled.cuts,
            vec![RoughCut::Face {
                normal: [0.0, 1.0, 0.0],
                depth_mm: 2.0,
            }]
        );
    }

    #[test]
    fn a_scaled_rough_the_planner_cannot_take_is_refused_with_its_message() {
        let message = scaled_model(&block_with_a_face_cut(1500.0), 2.0)
            .expect_err("3000 mm is over the limit");
        assert_eq!(message, "Dimensions must not exceed 2000 mm.");
    }

    fn block_with_an_inclusion() -> RoughModel {
        use pleochroma_cut_core::rough_plan::{PrimitivePose, PrimitiveShape, primitive_mesh};
        let sphere = primitive_mesh(
            PrimitiveShape::Sphere { radius_mm: 2.0 },
            PrimitivePose::at([5.0, 4.0, 3.0]),
        )
        .expect("a sphere");
        block_with_a_face_cut(10.0)
            .with_inclusions_added(&[sphere], 0.0)
            .expect("the sphere is inside the block")
    }

    #[test]
    fn only_a_mesh_or_an_inclusion_sends_fit_to_weight_to_the_worker() {
        use crate::gui::rough_plan::obj_import::{C_SHAPE_OBJ, CUBE_OBJ, mesh_base_of};
        assert!(!scales_in_background(&block_with_a_face_cut(10.0)));
        // A convex import keeps its hull and no mesh.
        let convex = RoughModel::new(mesh_base_of(CUBE_OBJ), Vec::new());
        assert!(!scales_in_background(&convex));
        assert!(scales_in_background(&block_with_an_inclusion()));
        let mesh_rough = RoughModel::new(mesh_base_of(C_SHAPE_OBJ), Vec::new());
        assert!(scales_in_background(&mesh_rough));
    }

    #[test]
    fn a_rough_with_inclusions_scales_its_shells_with_its_base() {
        let model = block_with_an_inclusion();
        let before = model.inclusion_infos();
        let scaled = scaled_model(&model, 2.0).expect("a block scales");
        assert_eq!(scaled.inclusion_count(), 1);
        let after = scaled.inclusion_infos();
        assert!(
            (after[0].volume_mm3 / before[0].volume_mm3 - 8.0).abs() < 1e-9,
            "{} against {}",
            after[0].volume_mm3,
            before[0].volume_mm3
        );
        assert!((after[0].centre_mm - before[0].centre_mm * 2.0).length() < 1e-9);
        scaled
            .check_inclusions()
            .expect("a shell that was inside the material stays inside");
        // The scaled shells are a different set (the undo and dirty checks see the change).
        assert_ne!(scaled.inclusions, model.inclusions);
    }

    #[test]
    fn a_mesh_rough_is_scaled_with_its_mesh_by_the_job_the_worker_runs() {
        use crate::gui::rough_plan::obj_import::{C_SHAPE_OBJ, mesh_base_of};
        let model = RoughModel::new(mesh_base_of(C_SHAPE_OBJ), Vec::new());
        assert!(model.mesh().is_some(), "the C-shape is a mesh rough");
        let scaled = scaled_model(&model, 2.0).expect("a mesh scales");
        let mesh = scaled.mesh().expect("the scaled rough still has its mesh");
        // 6000 mm^3 of material, every length doubled.
        assert!((mesh.volume() - 48_000.0).abs() < 1e-6, "{}", mesh.volume());
    }
}
