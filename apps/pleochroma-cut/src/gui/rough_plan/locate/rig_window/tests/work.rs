//! Work the window holds: what counts as unsaved, the question before it is lost, saving a
//! calibrated rig, and which photos fit a view.

use super::*;
use crate::gui::{
    rough_plan::{planner_work_at_risk, saved::fixtures::sample_layout},
    window_close::Risk,
};
use crate::locate_io::calib_marks::CalibMode;
use pleochroma_cut_core::rough_plan::locate::RigProfile;

/// The x position of the first view of `form`, as typed.
fn pos_x(form: &RigForm) -> String {
    form.views[0].fields[1].clone()
}

/// The x position of the stored rig `name`.
fn stored_x(name: &str) -> Option<String> {
    stored_rigs()
        .iter()
        .find(|rig| rig.name == name)
        .map(|rig| pos_x(&RigForm::from_profile(rig)))
}

/// The open rig's name, and whether the question card is up.
fn seen(host: &RigHost) -> (String, bool) {
    (
        host.window.get_name_text().to_string(),
        host.window.get_question_open(),
    )
}

fn error(host: &RigHost) -> String {
    host.window.get_error_text().to_string()
}

/// A calibration of the open rig that waits to be saved, with the first camera moved.
fn wait_calibration(host: &RigHost) {
    read_header(host);
    let fields = calibration::calib_fields(host);
    let mut state = host.state.borrow_mut();
    let mut calibrated = calibrated_for(&state.form);
    calibrated.rig.views[0].position[0] = 12.5;
    calibrated.rig.calibration = Some(calibrated.result.clone());
    state.calibrated_from = Some(CalibStamp {
        form: state.form.clone(),
        fields,
    });
    state.calibrated = Some(calibrated);
}

#[test]
fn an_edited_form_a_waiting_calibration_and_marks_count_as_unsaved() {
    let mut state = State::new(blank_form(&[]));
    assert_eq!(state.unsaved(), None);
    let before = pos_x(&state.form);
    state.form.views[0].fields[1] = "99".to_owned();
    assert_eq!(state.unsaved(), Some(Unsaved::Rig));
    state.form.views[0].fields[1] = before;
    assert_eq!(state.unsaved(), None, "typed back");
    state.form.name = "Bench".to_owned();
    assert_eq!(state.unsaved(), Some(Unsaved::Rig));
    state.opened = state.form.clone();
    assert_eq!(state.unsaved(), None);
    state.calibrated = Some(calibrated_for(&state.form));
    assert_eq!(state.unsaved(), Some(Unsaved::Rig));
    state.forget_calibration();
    state.marks.click(0, CalibMode::Edge, [0.5, 0.5]);
    assert_eq!(state.unsaved(), Some(Unsaved::Marks));
    state.form.views[0].fields[1] = "99".to_owned();
    assert_eq!(state.unsaved(), Some(Unsaved::Rig), "the form counts first");
    assert_eq!(state_with_photo().unsaved(), None, "a photo without marks");
}

#[test]
fn opening_another_rig_drops_the_photos_and_marks_of_the_old_one() {
    let marked = || {
        let mut state = state_with_photo();
        assert_eq!(state.click_marks(CalibMode::Edge, [0.5, 0.5]), Ok(true));
        state.active = 3;
        state.calibrated = Some(calibrated_for(&state.form));
        state
    };
    let mut state = marked();
    let mut other = blank_form(&[]);
    other.views.truncate(4);
    let rig = other.to_profile(None).expect("valid");
    state.open_form(other.clone(), Some(rig));
    assert_eq!(state.photos.len(), 4);
    assert!(state.photos.iter().all(Option::is_none));
    assert!(state.marks.is_empty());
    assert_eq!(state.active, 0);
    assert_eq!(state.opened, other);
    assert!(state.calibrated.is_none());

    let mut state = marked();
    state.form.views = blank_form(&[]).views;
    state.sync_views();
    state.forget_calibration();
    assert!(state.photos[0].is_some());
    assert!(!state.marks.is_empty());
}

/// A window with the stored rigs "Rig 1" and "Rig 2", "Rig 1" open, and the settings it
/// writes to.
fn two_rigs() -> (tempfile::TempDir, Arc<SettingsPersister>, Rc<RigHost>) {
    let (folder, persister) = settings();
    let host = create().expect("the rig window is built");
    for _ in 0..2 {
        new_rig(&host);
        save_rig(&host);
    }
    select_rig(&host, 0);
    (folder, persister, host)
}

/// Types `text` into the x position of the first camera.
fn edit(host: &Rc<RigHost>, text: &str) {
    field_edited(host, 0, 1, text);
}

/// Opens the stored rig `name` without a question.
fn open(host: &Rc<RigHost>, name: &str) {
    question::go(host, Next::Open(name.to_owned()));
}

/// What [`seen`] answers with no question up, with the rig `name` open.
fn kept(name: &str) -> (String, bool) {
    (name.to_owned(), false)
}

#[test]
fn an_edited_form_is_left_only_after_an_answer() {
    on_ui_thread(|| {
        let (_folder, _persister, host) = two_rigs();
        let asked = |name: &str| (name.to_owned(), true);
        let original = stored_x("Rig 1");

        new_rig(&host);
        assert_eq!(seen(&host), kept("Rig 3"));
        select_rig(&host, 0);
        assert_eq!(seen(&host), kept("Rig 1"));

        edit(&host, "99");
        new_rig(&host);
        assert_eq!(seen(&host), asked("Rig 1"));
        assert_eq!(host.window.get_question_heading().as_str(), "Unsaved Rig");
        host.window.invoke_question_cancel();
        assert_eq!(seen(&host), kept("Rig 1"));
        assert_eq!(pos_x(&host.state.borrow().form), "99");

        new_rig(&host);
        host.window.invoke_question_no();
        assert_eq!(seen(&host), kept("Rig 3"));
        assert_eq!(stored_x("Rig 1"), original);

        open(&host, "Rig 1");
        edit(&host, "99");
        select_rig(&host, 1);
        host.window.invoke_question_yes();
        assert_eq!(stored_x("Rig 1").as_deref(), Some("99"));
        assert_eq!(seen(&host), kept("Rig 2"));

        edit(&host, "abc");
        new_rig(&host);
        host.window.invoke_question_yes();
        assert!(error(&host).contains("Pos X"), "{}", error(&host));
        assert_eq!(seen(&host), kept("Rig 2"));
        for _ in 0..2 {
            host.window.invoke_question_no();
            assert_eq!(seen(&host), kept("Rig 2"), "no question, no answer");
        }
        crate::gui::window_local::release_all();
    });
}

#[test]
fn marks_and_a_stored_rig_go_only_after_an_answer() {
    on_ui_thread(|| {
        let (_folder, _persister, host) = two_rigs();
        open(&host, "Rig 2");
        host.state
            .borrow_mut()
            .marks
            .click(0, CalibMode::Edge, [0.5, 0.5]);
        select_rig(&host, 0);
        assert_eq!(host.window.get_question_secondary().as_str(), "Drop Marks");
        host.window.invoke_question_no();
        assert_eq!(seen(&host), kept("Rig 1"));
        assert!(host.state.borrow().marks.is_empty());

        host.state
            .borrow_mut()
            .marks
            .click(0, CalibMode::Edge, [0.5, 0.5]);
        select_rig(&host, 1);
        let second: Option<RigProfile> = stored_rigs().into_iter().find(|rig| rig.name == "Rig 2");
        assert!(update_rigs(|rigs| {
            rig_store::remove(rigs, "Rig 2");
        }));
        host.window.invoke_question_no();
        assert_eq!(error(&host), "The rig \"Rig 2\" is no longer stored.");

        assert!(update_rigs(|rigs| rigs.extend(second)));
        reload_rigs(&host);
        delete_rig(&host);
        assert!(host.window.get_question_open());
        assert!(stored_x("Rig 1").is_some());
        host.window.invoke_question_cancel();
        assert!(stored_x("Rig 1").is_some());
        delete_rig(&host);
        host.window.invoke_question_no();
        assert_eq!(stored_x("Rig 1"), None);
        assert_eq!(host.window.get_message().as_str(), "Deleted the rig Rig 1.");
        assert_eq!(seen(&host), kept("Rig 2"));

        new_rig(&host);
        delete_rig(&host);
        assert_eq!(error(&host), "Pick a stored rig to delete.");
        assert!(!host.window.get_question_open());
        crate::gui::window_local::release_all();
    });
}

#[test]
fn saving_in_the_question_stores_what_is_on_screen() {
    on_ui_thread(|| {
        let (_folder, _persister, host) = two_rigs();
        open(&host, "Rig 2");
        wait_calibration(&host);
        new_rig(&host);
        host.window.invoke_question_yes();
        assert_eq!(stored_x("Rig 2").as_deref(), Some("12.5"));
        assert!(!host.window.get_question_open());
        assert_eq!(host.window.get_rig_index(), -1);

        open(&host, "Rig 2");
        wait_calibration(&host);
        edit(&host, "98");
        new_rig(&host);
        host.window.invoke_question_yes();
        assert_eq!(stored_x("Rig 2").as_deref(), Some("98"));
        assert_eq!(host.window.get_rig_index(), -1);

        open(&host, "Rig 2");
        wait_calibration(&host);
        host.window.set_cube_edge("9".into());
        new_rig(&host);
        host.window.invoke_question_yes();
        assert_eq!(
            error(&host),
            "The rig's fields changed after the calibration. Calibrate again, then save."
        );
        assert_eq!(seen(&host), kept("Rig 2"));
        assert!(host.state.borrow().calibrated.is_some());

        host.state.borrow_mut().job = Some(3);
        new_rig(&host);
        select_rig(&host, 0);
        delete_rig(&host);
        assert_eq!(seen(&host), kept("Rig 2"));
        crate::gui::window_local::release_all();
    });
}

#[test]
fn closing_names_the_unsaved_rig() {
    on_ui_thread(|| {
        crate::gui::window_local::release_all();
        let (_folder, _persister) = settings();
        let (_main, planner) = host_for_test(&memory_db());
        assert_eq!(work_at_risk(), None, "no rig window");
        let host = create().expect("the rig window is built");
        reload_rigs(&host);
        assert_eq!(work_at_risk(), None);
        host.state
            .borrow_mut()
            .marks
            .click(0, CalibMode::Edge, [0.5, 0.5]);
        assert_eq!(work_at_risk(), None, "marks alone");
        field_edited(&host, 0, 1, "99");
        let sentence = "The camera rig \"Rig 1\" has changes that are not saved.";
        assert_eq!(work_at_risk().as_deref(), Some(sentence));
        {
            let _busy = host.state.borrow_mut();
            assert_eq!(work_at_risk(), None);
        }
        assert_eq!(
            planner_work_at_risk(),
            [Risk::Unsaved(sentence.to_owned())]
        );
        {
            let mut session = planner.session.borrow_mut();
            session.run.shown.layouts = vec![sample_layout()];
            session.run.results_unsaved = true;
        }
        assert_eq!(
            planner_work_at_risk(),
            [
                Risk::Unsaved("The Rough Planner has 1 unsaved layout.".to_owned()),
                Risk::Unsaved(sentence.to_owned()),
            ]
        );
        drop(planner);
        close_planner_window();
        crate::gui::window_local::release_all();
    });
}

/// A state with a calibration of the blank rig that moved the first camera, and its report.
fn calibrated_state(fields: &CalibFields) -> (State, RigProfile) {
    let mut state = State::new(blank_form(&[]));
    let mut calibrated = calibrated_for(&state.form);
    calibrated.rig.views[0].position[0] = 12.5;
    let rig = calibrated.rig.clone();
    state.calibrated_from = Some(CalibStamp {
        form: state.form.clone(),
        fields: fields.clone(),
    });
    state.calibrated = Some(calibrated);
    state.report = CalibReport {
        text: "Calibrated. ...".to_owned(),
        rows: vec![
            crate::locate_io::report::Row {
                text: "one".to_owned(),
                warn: false,
            },
            crate::locate_io::report::Row {
                text: "two".to_owned(),
                warn: true,
            },
        ],
    };
    (state, rig)
}

/// The calibration fields a new window shows.
fn start_fields() -> CalibFields {
    ["25.4", "0.1", "1.5168", "10", "2", "false"].map(str::to_owned)
}

#[test]
fn a_saved_calibration_is_the_form_and_no_longer_waits() {
    let fields = start_fields();
    let (mut state, rig) = calibrated_state(&fields);
    state.calibration_saved(&rig);
    assert_eq!(state.form, RigForm::from_profile(&rig));
    assert_eq!(state.opened, state.form);
    assert!(state.calibrated.is_none() && state.calibrated_from.is_none());
    assert_eq!(state.report.rows.len(), 2);
    assert_eq!(state.report.text, "The calibrated rig is saved.");
    assert_eq!(
        state.calibrated_to_save(&fields).err(),
        Some("Calibrate first.".to_owned())
    );
    assert_eq!(state.unsaved(), None);
}

#[test]
fn a_rig_that_could_not_be_stored_changes_nothing() {
    on_ui_thread(|| {
        let host = create().expect("the rig window is built");
        let fields = start_fields();
        let (waiting, _) = calibrated_state(&fields);
        {
            let mut state = host.state.borrow_mut();
            state.calibrated = waiting.calibrated;
            state.calibrated_from = Some(CalibStamp {
                form: state.form.clone(),
                fields: fields.clone(),
            });
            state.report = waiting.report;
        }
        push_calibration(&host);
        let form = host.state.borrow().form.clone();

        assert!(!calibration::save_calibrated(&host));
        assert_eq!(
            error(&host),
            "The settings are not available, so the rig cannot be saved."
        );
        let state = host.state.borrow();
        assert!(state.form == form && state.opened == form);
        assert!(state.calibrated.is_some() && state.calibrated_from.is_some());
        assert_eq!(state.report.text, "Calibrated. ...");
        assert!(state.calibrated_to_save(&fields).is_ok());
        assert!(host.window.get_can_save_calibrated());
        let row = host.window.get_view_rows().row_data(0).expect("a view");
        assert_eq!(
            row.fields.row_data(1).as_deref(),
            Some(form.views[0].fields[1].as_str())
        );
        crate::gui::window_local::release_all();
    });
}

#[test]
fn the_button_goes_off_after_the_save() {
    on_ui_thread(|| {
        let (_folder, persister) = settings();
        let host = create().expect("the rig window is built");
        let message = || host.window.get_message().to_string();
        let shown_x = || {
            let row = host.window.get_view_rows().row_data(0).expect("a view");
            row.fields.row_data(1).unwrap_or_default().to_string()
        };
        wait_calibration(&host);
        push_calibration(&host);

        assert!(calibration::save_calibrated(&host));
        assert_eq!(stored_x("Rig 1").as_deref(), Some("12.5"));
        assert!(!host.window.get_can_save_calibrated());
        assert_eq!(shown_x(), "12.5");
        assert_eq!(message(), "Saved the calibrated rig Rig 1.");
        assert!(!calibration::save_calibrated(&host));
        assert_eq!(error(&host), "Calibrate first.");

        field_edited(&host, 1, 1, "123");
        assert!(save_rig(&host));
        assert!(
            message().ends_with(" Its calibration is cleared because the poses changed."),
            "{}",
            message()
        );

        field_edited(&host, 0, 1, "abc");
        assert!(!save_rig(&host));
        assert!(error(&host).contains("View 1: Pos X"), "{}", error(&host));
        field_edited(&host, 0, 1, "12.5");
        drop(persister);
        assert!(!save_rig(&host));
        let (_folder, _persister) = settings();
        assert!(save_rig(&host));
        crate::gui::window_local::release_all();
    });
}

#[test]
fn the_rig_window_compares_with_the_size_fields() {
    on_ui_thread(|| {
        let host = create().expect("the rig window is built");
        let text = "2000 x 1000 px does not fit the rig's 4000 x 3000 px";
        let size = |width: &str, height: &str| {
            field_edited(&host, 0, 13, width);
            field_edited(&host, 0, 14, height);
        };
        assert_eq!(host.state.borrow().canvas_size(0), [1, 1]);
        assert_eq!(
            host.state
                .borrow_mut()
                .click_marks(CalibMode::Edge, [0.5, 0.5]),
            Ok(false),
            "no photo"
        );
        host.state.borrow_mut().photos[0] = Some(photo_of([2000, 1500]));
        assert_eq!(host.state.borrow().photo_problem(0), None);
        assert_eq!(host.state.borrow().canvas_size(0), [4000, 3000]);
        host.state.borrow_mut().photos[0] = Some(photo_of([2000, 1000]));
        assert_eq!(host.state.borrow().photo_problem(0).as_deref(), Some(text));
        assert_eq!(host.state.borrow().marked_misfit(), None, "no mark");
        assert_eq!(
            host.state
                .borrow_mut()
                .click_marks(CalibMode::Edge, [0.5, 0.5]),
            Err(text.to_owned())
        );

        size("2000", "1000");
        assert_eq!(
            host.state
                .borrow_mut()
                .click_marks(CalibMode::Mark, [0.5, 0.5]),
            Ok(true)
        );
        size("4000", "3000");
        let named = format!("View \"+X upper\": {text}");
        assert_eq!(host.state.borrow().marked_misfit(), Some(named.clone()));
        assert_eq!(calibration::prepare_calibration(&host).err(), Some(named));

        size("2000", "1000");
        assert_eq!(host.state.borrow().marked_misfit(), None);
        let problem = host.window.get_slots().row_data(0).map(|row| row.problem);
        assert_eq!(problem.as_deref(), Some(""));

        field_edited(&host, 0, 13, "abc");
        assert_eq!(host.state.borrow().photo_problem(0), None);
        assert_eq!(host.state.borrow().canvas_size(0), [2000, 1000]);

        size("4000", "3000");
        let decoded = Decoded {
            buffer: SharedPixelBuffer::<Rgba8Pixel>::new(4, 4),
            full_size: [2000, 1000],
        };
        let asked = host.state.borrow().photo_questions[0].ask();
        let photo = Photo::new(PathBuf::from("IMG_1.jpg"), decoded);
        photo_ready(&host, 0, &asked, Ok(photo));
        assert!(
            error(&host).ends_with("correct the image size of the view in the Rig tab"),
            "{}",
            error(&host)
        );
        crate::gui::window_local::release_all();
    });
}
