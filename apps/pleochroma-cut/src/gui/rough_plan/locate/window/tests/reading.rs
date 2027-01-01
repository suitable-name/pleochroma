//! Which read of a photo a view takes, and how a read ends.

use super::*;

const READING: &str = "Reading the photo...";

/// The file named in the row of `view`.
fn file_of(host: &LocateHost, view: usize) -> String {
    host.window
        .get_slots()
        .row_data(view)
        .map_or_default(|row| row.file.to_string())
}

#[test]
fn a_photo_picked_earlier_and_read_later_is_dropped() {
    on_ui_thread(|| {
        let host = create().expect("the locate window is built");
        let ask = |view: usize| host.state.borrow().photo_questions[view].ask();
        let (a, b, c) = (ask(0), ask(0), ask(1));
        let status = || host.window.get_status_text().to_string();
        set_status(&host, READING);

        photo_ready(&host, 0, &b, Ok(photo_of("small.png", [40, 30])));
        assert_eq!(file_of(&host, 0), "small.png");
        assert_eq!(status(), "Loaded small.png (40 x 30 px).");

        host.state
            .borrow_mut()
            .marks
            .click(0, MarkLayer::Inclusion, [0.5, 0.5]);
        photo_ready(&host, 0, &a, Ok(photo_of("large.png", [4000, 3000])));
        assert_eq!(file_of(&host, 0), "small.png");
        assert!(host.state.borrow().marks.views[0].point.is_some());
        assert_eq!(status(), "Loaded small.png (40 x 30 px).");

        photo_ready(&host, 0, &a, Err("x".to_owned()));
        assert_eq!(host.window.get_error_text().as_str(), "");

        photo_ready(&host, 1, &c, Ok(photo_of("large.png", [4000, 3000])));
        assert_eq!(file_of(&host, 1), "large.png");
        crate::gui::window_local::release_all();
    });
}

#[test]
fn the_question_of_a_view_outlives_a_smaller_rig() {
    let mut four = bench_rig();
    four.views.truncate(4);
    let mut state = State::new();
    let old = state.photo_questions[7].ask();

    state.adopt_rigs(vec![four.clone()]);
    assert_eq!(state.view_count(), 4);
    assert_eq!(state.photo_questions.len(), 8);
    state.adopt_rigs(vec![bench_rig()]);
    assert_eq!(state.photo_questions.len(), 8);
    let new = state.photo_questions[7].ask();
    assert!(!old.still_wanted());
    assert!(new.still_wanted());

    let mut twelve = bench_rig();
    twelve.views.extend(four.views);
    state.adopt_rigs(vec![twelve]);
    assert_eq!(state.photo_questions.len(), 12);
}

#[test]
fn reading_ends_with_a_photo_or_a_sentence() {
    const LOST: &str =
        "The photo could not be read: the worker thread could not be created (refused).";
    on_ui_thread(|| {
        let host = create().expect("the locate window is built");
        let status = || host.window.get_status_text().to_string();
        let error = || host.window.get_error_text().to_string();
        let held = || {
            let state = host.state.borrow();
            state.photos[0].as_ref().map(Photo::file_name)
        };
        let read = |photo: Result<Photo, String>| {
            let asked = host.state.borrow().photo_questions[0].ask();
            set_status(&host, READING);
            photo_ready(&host, 0, &asked, photo);
        };
        read(Ok(photo_of("small.png", [40, 30])));

        read(Err(LOST.to_owned()));
        assert_eq!((status().as_str(), error().as_str()), ("", LOST));

        host.state.borrow_mut().job = Some(1);
        read(Ok(photo_of("large.png", [4000, 3000])));
        assert_eq!(status(), "");
        assert_eq!(
            error(),
            "Wait for the running task to finish, then load the photo again."
        );
        assert_eq!(held().as_deref(), Some("small.png"));

        host.state.borrow_mut().job = None;
        let mut four = bench_rig();
        four.views.truncate(4);
        host.state.borrow_mut().adopt_rigs(vec![four]);
        set_status(&host, READING);
        photo_ready(
            &host,
            99,
            &Asked::always(),
            Ok(photo_of("large.png", [4000, 3000])),
        );
        assert_eq!((status().as_str(), error().as_str()), ("", ""));
        assert_eq!(held().as_deref(), Some("small.png"));
        assert_eq!(host.state.borrow().photos.len(), 4);

        decode_photo(&host, 99, PathBuf::from("gone.png"));
        assert_eq!(status(), "");
        crate::gui::window_local::release_all();
    });
}
