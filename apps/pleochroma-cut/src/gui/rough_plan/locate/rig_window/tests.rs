use super::super::photo::Decoded;
use super::*;
use crate::{
    KeyboardModel,
    gui::{
        rough_plan::{
            editor_link::tests::memory_db,
            host::{close_planner_window, host_for_test},
        },
        window_front::show_in_front,
    },
    settings::SettingsPersister,
};
use pleochroma_cut_core::rough_plan::locate::{Calibrated, CalibrationResult};
use pleochroma_cut_ui_units::{keys, on_ui_thread, pump};
use slint::{Rgba8Pixel, SharedPixelBuffer, platform::WindowEvent};
use std::sync::Arc;

mod clicks;
mod reading;
mod work;

#[test]
fn escape_and_the_title_bar_hide_each_photo_window() {
    on_ui_thread(|| {
        let window = RigWindow::new().expect("the rig window is built");
        wire_close(&window);
        window.set_name_text("Bench".into());
        let state = || {
            (
                window.window().is_visible(),
                window.global::<KeyboardModel>().get_shown(),
            )
        };
        assert!(show_in_front(&window).is_ok());
        keys(&window, "A");
        assert_eq!(state(), (true, true));
        keys(&window, "Escape");
        assert_eq!(state(), (false, false));
        assert!(show_in_front(&window).is_ok());
        window.window().dispatch_event(WindowEvent::CloseRequested);
        assert_eq!(state(), (false, false));
        assert_eq!(window.get_name_text().as_str(), "Bench");
    });
}

/// A typed view field is stored and written into its row, as it was typed; while the inputs
/// are frozen both keep what they had.
#[test]
fn the_three_row_handlers_echo_what_was_typed() {
    on_ui_thread(|| {
        let host = Rc::new(RigHost {
            window: RigWindow::new().expect("the window is built"),
            state: RefCell::new(State::new(blank_form(&[]))),
        });
        push_rows(&host);
        let field = || {
            let stored = host.state.borrow().form.views[0].fields[1].clone();
            let row = host.window.get_view_rows().row_data(0).expect("the first view");
            let shown = row.fields.row_data(1).unwrap_or_default().to_string();
            (stored, shown)
        };
        let typed = ("12,5 ".to_owned(), "12,5 ".to_owned());
        field_edited(&host, 0, 1, "12,5 ");
        assert_eq!(field(), typed);

        let kept = host.state.borrow().form.clone();
        for (row, column) in [(0, 99), (99, 0), (-1, 0)] {
            field_edited(&host, row, column, "x");
        }
        assert!(host.state.borrow().form == kept, "a call without a target changes nothing");

        host.state.borrow_mut().job = Some(3);
        field_edited(&host, 0, 1, "7");
        assert_eq!(field(), typed);
    });
}

/// A settings store in a folder of its own, installed for this thread. Both values have to
/// stay alive while the test uses it.
fn settings() -> (tempfile::TempDir, Arc<SettingsPersister>) {
    let folder = tempfile::tempdir().expect("a folder");
    let (persister, _) =
        SettingsPersister::load(folder.path().join("settings.toml")).expect("loads");
    let persister = Arc::new(persister);
    SettingsPersister::install_for_this_thread(&persister);
    (folder, persister)
}

/// A rig of the default eight views.
fn profile(name: &str) -> RigProfile {
    RigForm::blank(name, 1.54)
        .to_profile(None)
        .expect("the blank form is a valid rig")
}

/// A window over the stored `rigs`, and the settings it writes to.
fn rig_host(rigs: Vec<RigProfile>) -> (tempfile::TempDir, Arc<SettingsPersister>, Rc<RigHost>) {
    let (folder, persister) = settings();
    persister.update(move |file| file.rig_profiles = rigs);
    let host = create().expect("the rig window is built");
    (folder, persister, host)
}

/// The x position of the first camera of the stored rig `name`, as the form shows it.
fn stored_field(name: &str) -> Option<String> {
    stored_rigs()
        .iter()
        .find(|rig| rig.name == name)
        .map(|rig| RigForm::from_profile(rig).views[0].fields[1].clone())
}

/// The x position of the first camera as the open form holds it.
fn form_field(host: &RigHost) -> String {
    host.state.borrow().form.views[0].fields[1].clone()
}

#[test]
fn the_replace_question_names_the_rig_and_its_calibration() {
    let question = RigQuestion::Replace {
        rig: Box::new(profile("Bench")),
        said: "Saved the rig",
        calibrated: false,
    };
    for (calibrated, message) in [
        (
            false,
            "A rig named \"Bench\" is stored already. Replace it with this one?",
        ),
        (
            true,
            "A rig named \"Bench\" is stored already, with a calibration. Replace it with this \
             one?",
        ),
    ] {
        let text = question.text("Cube", calibrated);
        assert_eq!(text.heading, "Replace the Rig");
        assert_eq!(text.message, message);
        assert_eq!((text.primary, text.secondary), ("", "Replace Rig"));
    }
}

#[test]
fn saving_under_the_name_of_another_rig_asks_first() {
    on_ui_thread(|| {
        let (_folder, _persister, host) = rig_host(vec![profile("A"), profile("B")]);
        let window = &host.window;
        let open = || window.get_question_open();
        let original = stored_field("B");

        window.invoke_new_rig();
        window.set_name_text("B".into());
        window.invoke_field_edited(0, 1, "123".into());
        window.invoke_save_rig();
        assert!(open());
        assert_eq!(stored_field("B"), original);

        window.invoke_question_cancel();
        assert!(!open());
        assert_eq!(stored_field("B"), original);
        assert_eq!(form_field(&host), "123");

        window.invoke_save_rig();
        window.invoke_question_no();
        assert_eq!(stored_field("B").as_deref(), Some("123"));
        assert_eq!(stored_rigs().len(), 2);
        assert_eq!(window.get_message().as_str(), "Saved the rig B.");

        window.invoke_rig_selected(0);
        window.invoke_save_rig();
        assert!(!open(), "its own name");
        assert_eq!(window.get_message().as_str(), "Saved the rig A.");

        window.set_name_text("B".into());
        window.invoke_save_rig();
        assert!(open(), "a stored rig renamed to another one");
        window.invoke_question_cancel();

        window.set_name_text("C".into());
        window.invoke_save_rig();
        assert!(!open(), "a free name");
        assert_eq!(rig_store::names(&stored_rigs()), ["A", "B", "C"]);
        crate::gui::window_local::release_all();
    });
}

/// A new rig named "B" with a calibration that moved the first camera and waits to be saved.
fn wait_calibration_of_b(host: &RigHost) {
    host.window.invoke_new_rig();
    host.window.set_name_text("B".into());
    read_header(host);
    {
        let mut state = host.state.borrow_mut();
        let mut calibrated = calibrated_for(&state.form);
        calibrated.rig.views[0].position[0] = 12.5;
        calibrated.rig.calibration = Some(calibrated.result.clone());
        state.calibrated_from = Some(CalibStamp {
            form: state.form.clone(),
            fields: ["25.4", "0.1", "1.5168", "10", "2", "false"].map(str::to_owned),
        });
        state.calibrated = Some(calibrated);
    }
    push_calibration(host);
}

#[test]
fn a_calibrated_rig_asks_too_and_keeps_its_figures() {
    on_ui_thread(|| {
        let calibrated_b = || {
            stored_rigs()
                .iter()
                .any(|rig| rig.name == "B" && rig.calibration.is_some())
        };
        {
            let (_folder, _persister, host) = rig_host(vec![profile("A"), profile("B")]);
            let window = &host.window;
            wait_calibration_of_b(&host);
            window.invoke_save_calibrated();
            assert!(window.get_question_open());
            assert!(!calibrated_b(), "nothing is stored yet");
            assert!(window.get_can_save_calibrated());

            window.invoke_question_no();
            assert!(calibrated_b());
            assert!(!window.get_can_save_calibrated());
            let row = window.get_view_rows().row_data(0).expect("a view");
            assert_eq!(row.fields.row_data(1).as_deref(), Some("12.5"));
            assert_eq!(window.get_message().as_str(), "Saved the calibrated rig B.");
            assert_eq!(
                window.get_calib_text().as_str(),
                "The calibrated rig is saved."
            );
            crate::gui::window_local::release_all();
        }

        let (_folder, persister, host) = rig_host(vec![profile("A"), profile("B")]);
        wait_calibration_of_b(&host);
        host.window.invoke_save_calibrated();
        drop(persister);
        host.window.invoke_question_no();
        assert_eq!(
            host.window.get_error_text().as_str(),
            "The settings are not available, so the rig cannot be saved."
        );
        assert!(host.window.get_can_save_calibrated());
        crate::gui::window_local::release_all();
    });
}

#[test]
fn saving_from_the_leave_question_can_ask_again() {
    on_ui_thread(|| {
        let (_folder, _persister, host) = rig_host(vec![profile("A"), profile("B")]);
        let window = &host.window;
        window.invoke_new_rig();
        window.set_name_text("B".into());
        window.invoke_field_edited(0, 1, "123".into());
        window.invoke_rig_selected(0);
        assert_eq!(window.get_question_heading().as_str(), "Unsaved Rig");

        window.invoke_question_yes();
        assert!(window.get_question_open());
        assert_eq!(window.get_question_heading().as_str(), "Replace the Rig");

        window.invoke_question_cancel();
        assert!(!window.get_question_open());
        assert_eq!(window.get_name_text().as_str(), "B");
        assert_eq!(form_field(&host), "123");
        assert_eq!(window.get_rig_index(), -1);
        crate::gui::window_local::release_all();
    });
}

#[test]
fn picking_the_open_rig_again_keeps_the_typed_numbers() {
    on_ui_thread(|| {
        let (_folder, _persister, host) = rig_host(vec![profile("A"), profile("B")]);
        host.window.invoke_field_edited(0, 1, "123".into());
        host.window.invoke_rig_selected(0);
        assert!(!host.window.get_question_open());
        assert_eq!(form_field(&host), "123");
        crate::gui::window_local::release_all();
    });
}

#[test]
fn edit_rigs_pressed_again_keeps_a_new_rig() {
    on_ui_thread(|| {
        let (_folder, _persister, host) = rig_host(vec![profile("A")]);
        let window = &host.window;
        window.invoke_new_rig();
        window.set_name_text("Bench 2".into());
        window.invoke_field_edited(0, 1, "123".into());
        assert!(update_rigs(|rigs| rigs.push(profile("B"))));
        super::open();
        assert_eq!(window.get_name_text().as_str(), "Bench 2");
        assert_eq!(form_field(&host), "123");
        assert_eq!(window.get_rig_index(), -1);
        let names: Vec<String> = window
            .get_rig_names()
            .iter()
            .map(|name| name.to_string())
            .collect();
        assert_eq!(names, ["A", "B"]);
        crate::gui::window_local::release_all();
    });
}

/// The picker keeps the index Rust pushed after it fills the list of rig names.
#[test]
fn a_new_window_starts_with_the_first_stored_rig() {
    on_ui_thread(|| {
        {
            let (_folder, _persister, host) = rig_host(vec![profile("A"), profile("B")]);
            assert_eq!(host.window.get_name_text().as_str(), "A");
            assert_eq!(host.window.get_rig_index(), 0);
            assert_eq!(host.state.borrow().unsaved(), None);
            crate::gui::window_local::release_all();
        }

        let (_folder, _persister, host) = rig_host(Vec::new());
        assert_eq!(host.state.borrow().form, blank_form(&[]));
        assert_eq!(
            host.window.get_name_text().as_str(),
            rig_store::fresh_name(&[])
        );
        assert_eq!(host.window.get_rig_index(), -1);
        crate::gui::window_local::release_all();
    });
}

#[test]
fn a_renamed_or_removed_rig_keeps_the_form() {
    on_ui_thread(|| {
        let mut second = profile("B");
        second.views[0].position[0] = 7.0;
        let (_folder, _persister, host) = rig_host(vec![profile("A"), second]);
        let window = &host.window;
        window.invoke_rig_selected(1);
        window.set_name_text("Renamed".into());
        super::open();
        assert_eq!(window.get_name_text().as_str(), "Renamed");
        assert_eq!(window.get_rig_index(), 1);

        assert!(update_rigs(|rigs| {
            rig_store::remove(rigs, "B");
        }));
        super::open();
        assert_eq!(window.get_rig_index(), -1);
        assert_eq!(window.get_name_text().as_str(), "Renamed");
        assert_eq!(form_field(&host), "7");
        assert!(!window.get_question_open());
        crate::gui::window_local::release_all();
    });
}

#[test]
fn the_first_screen_shows_the_programs_own_defaults() {
    on_ui_thread(|| {
        let host = super::create().expect("a rig window");
        let w = &host.window;
        let shown = [
            w.get_gen_distance(),
            w.get_gen_elevation(),
            w.get_gen_scale(),
            w.get_gen_width(),
            w.get_gen_height(),
        ];
        for (shown, expected) in shown.iter().zip(crate::locate_io::rig_form::DEFAULT_LAYOUT) {
            assert_eq!(shown.as_str(), expected);
        }
    });
}

#[test]
fn a_new_rig_leaves_the_picker_empty() {
    on_ui_thread(|| {
        let (_folder, _persister) = settings();
        let host = create().expect("the rig window is built");
        let shown = || {
            (
                host.window.get_rig_index(),
                host.window.get_name_text().to_string(),
            )
        };
        new_rig(&host);
        save_rig(&host);
        pump(50);
        assert_eq!(shown(), (0, "Rig 1".to_owned()));

        new_rig(&host);
        pump(50);
        assert_eq!(shown(), (-1, "Rig 2".to_owned()));

        select_rig(&host, 0);
        pump(50);
        assert_eq!(shown(), (0, "Rig 1".to_owned()));
        crate::gui::window_local::release_all();
    });
}

/// A list of names is replaced only when a name changed, in this window and in the locate
/// window.
#[test]
fn saving_a_rig_again_keeps_the_lists_of_both_windows() {
    on_ui_thread(|| {
        let (_folder, _persister) = settings();
        let (_main, planner) = host_for_test(&memory_db());
        window::open();
        let locate = window::harness_window().expect("the locate window is built");
        let host = create().expect("the rig window is built");
        reload_rigs(&host);
        save_rig(&host);
        pump(50);
        let kept = (host.window.get_rig_names(), locate.get_rig_names());
        assert_eq!(locate.get_rig_index(), 0);

        save_rig(&host);
        pump(50);
        assert_eq!(kept.0, host.window.get_rig_names());
        assert_eq!(kept.1, locate.get_rig_names());
        assert_eq!(locate.get_rig_index(), 0);

        host.window.set_name_text("Bench".into());
        save_rig(&host);
        pump(50);
        for (old, new) in [
            (&kept.0, host.window.get_rig_names()),
            (&kept.1, locate.get_rig_names()),
        ] {
            assert!(*old != new, "another list");
            let rows: Vec<String> = new.iter().map(|name| name.to_string()).collect();
            assert_eq!(rows, ["Rig 1", "Bench"]);
        }
        assert_eq!(locate.get_rig_index(), 0);

        drop(planner);
        close_planner_window();
        crate::gui::window_local::release_all();
    });
}

/// Picking the rig that is open keeps the typed form, and so does a pick without a rig or
/// while a calibration runs.
#[test]
fn picking_the_open_rig_again_changes_nothing() {
    on_ui_thread(|| {
        let (_folder, _persister) = settings();
        let host = create().expect("the rig window is built");
        for _ in 0..2 {
            new_rig(&host);
            save_rig(&host);
        }
        select_rig(&host, 0);
        field_edited(&host, 0, 1, "99");
        let kept = host.state.borrow().form.clone();
        let assert_kept = |index: i32| {
            assert!(host.state.borrow().form == kept, "pick {index}");
            assert_eq!(host.window.get_rig_index(), 0, "pick {index}");
        };
        for index in [0, 7, -1] {
            select_rig(&host, index);
            assert_kept(index);
        }
        assert_eq!(kept.views[0].fields[1], "99");

        host.state.borrow_mut().job = Some(3);
        select_rig(&host, 1);
        assert_kept(1);
        crate::gui::window_local::release_all();
    });
}

/// A calibration of the rig the form describes, as the job would hand it back.
fn calibrated_for(form: &RigForm) -> Calibrated {
    let rig = form
        .to_profile(None)
        .expect("the blank form is a valid rig");
    Calibrated {
        rig,
        result: CalibrationResult {
            datasheet_edge_mm: 25.0,
            tolerance_mm: 0.1,
            cube_n_d: 1.5,
            fitted_edge_mm: 25.0,
            scale_ratio: 1.0,
            scale_within_tolerance: true,
            edge_rms_px: 0.5,
            lines_used: 12,
            diagonal_rms_mm: None,
            diagonal_plane_rms_mm: None,
        },
        view_rms_px: Vec::new(),
        mark_error_px: Vec::new(),
        diagonal: None,
        fit_cost: 0.0,
        iterations: 1,
        warnings: Vec::new(),
    }
}

/// Save Calibrated stores the calibration only while the form still equals the one it was
/// computed from, and never while a calibration runs; editing a field in between must make the
/// user calibrate again instead of replacing the edit with the old fit.
#[test]
fn save_calibrated_refuses_a_form_edited_after_the_calibration() {
    let mut state = State::new(blank_form(&[]));
    let mut fields: CalibFields = ["25", "0.1", "1.5", "5", "0", "false"].map(str::to_owned);
    assert!(
        state.calibrated_to_save(&fields).is_err(),
        "nothing calibrated yet"
    );

    state.calibrated = Some(calibrated_for(&state.form));
    state.calibrated_from = Some(CalibStamp {
        form: state.form.clone(),
        fields: fields.clone(),
    });
    assert!(
        state.calibrated_to_save(&fields).is_ok(),
        "the unchanged form saves"
    );

    state.job = Some(3);
    assert!(
        state.calibrated_to_save(&fields).is_err(),
        "not while a job runs"
    );
    state.job = None;

    // Each cube field (edge, tolerance, index) and the other calibration fields count too.
    for index in 0..fields.len() {
        let saved = fields[index].clone();
        fields[index] = "9".to_owned();
        assert!(
            state.calibrated_to_save(&fields).is_err(),
            "calibration field {index} edited after the calibration blocks the save"
        );
        fields[index] = saved;
    }
    assert!(state.calibrated_to_save(&fields).is_ok());

    state.form.views[0].fields[1] = "123.4".to_owned();
    assert!(
        state.calibrated_to_save(&fields).is_err(),
        "a field edited after the calibration blocks the save"
    );
    state.forget_calibration();
    assert!(state.calibrated_from.is_none() && state.calibrated.is_none());
}

/// A photo of `full_size` pixels with a small picture.
fn photo_of(full_size: [u32; 2]) -> Photo {
    let decoded = Decoded {
        buffer: SharedPixelBuffer::<Rgba8Pixel>::new(4, 3),
        full_size,
    };
    Photo::new(PathBuf::from("view.png"), decoded)
}

/// A state with one loaded photo in the first view, of the size the blank rig's cameras have.
fn state_with_photo() -> State {
    let mut state = State::new(blank_form(&[]));
    state.photos[0] = Some(photo_of([4000, 3000]));
    state
}

/// The tool pill has no callback to answer: a click on the photo and Undo Click read the
/// chosen tool when they arrive.
#[test]
fn the_chosen_tool_decides_what_a_click_marks() {
    on_ui_thread(|| {
        let (_folder, _persister, host) = rig_host(vec![profile("A")]);
        host.state.borrow_mut().photos[0] = Some(photo_of([4000, 3000]));
        let window = &host.window;
        let marked = |view: usize| host.state.borrow().marks.summary(view);

        window.set_mode_index(1);
        window.invoke_canvas_clicked(0.5, 0.5);
        assert_eq!(marked(0), "edges 0, dot");

        window.set_mode_index(0);
        window.invoke_canvas_clicked(0.25, 0.25);
        assert_eq!(marked(0), "edges 0, one end waiting, dot");

        window.invoke_undo_click();
        assert_eq!(marked(0), "edges 0, dot");
        window.set_mode_index(1);
        window.invoke_undo_click();
        assert_eq!(marked(0), "edges 0");

        window.invoke_select_view(1);
        window.invoke_canvas_clicked(0.5, 0.5);
        assert_eq!(marked(1), "edges 0", "a view without a photo takes no mark");
        crate::gui::window_local::release_all();
    });
}

/// Choosing a view shows its name; a number without a view changes nothing.
#[test]
fn choosing_a_view_shows_its_name() {
    on_ui_thread(|| {
        let (_folder, _persister, host) = rig_host(vec![profile("A")]);
        let window = &host.window;
        window.invoke_select_view(2);
        let third = host.state.borrow().view_name(2);
        assert_eq!(window.get_view_title().as_str(), third);
        for view in [99, -1] {
            window.invoke_select_view(view);
            assert_eq!(window.get_view_title().as_str(), third, "{view}");
        }
        crate::gui::window_local::release_all();
    });
}

/// While a calibration runs, a click, Undo Click and Clear leave the marks as they were,
/// so the calibrated rig is never paired with different marks; after the job the same calls
/// edit them again.
#[test]
fn calibration_marks_are_frozen_while_a_job_runs_and_editable_after() {
    let mut state = state_with_photo();
    let mode = CalibMode::from_index(0);
    assert_eq!(state.click_marks(mode, [0.5, 0.5]), Ok(true));
    let marked = state.marks.summary(0);

    state.job = Some(7);
    assert_eq!(
        state.click_marks(mode, [0.25, 0.25]),
        Ok(false),
        "no click while busy"
    );
    assert!(!state.edit_marks_of(mode, Edit::Undo), "no undo while busy");
    assert!(
        !state.edit_marks_of(mode, Edit::Clear),
        "no clear while busy"
    );
    assert_eq!(state.marks.summary(0), marked, "the marks are untouched");

    state.job = None;
    assert!(state.edit_marks_of(mode, Edit::Clear));
    assert_ne!(
        state.marks.summary(0),
        marked,
        "editable again after the job"
    );
}
