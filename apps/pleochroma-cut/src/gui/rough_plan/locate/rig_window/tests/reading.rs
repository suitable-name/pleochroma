//! Which read of a cube photo a view takes, and how a read ends.

use super::*;

const READING: &str = "Reading the photo...";

/// A photo of `full_size` pixels called `name`, with a small picture.
fn named(name: &str, full_size: [u32; 2]) -> Photo {
    let decoded = Decoded {
        buffer: SharedPixelBuffer::<Rgba8Pixel>::new(4, 3),
        full_size,
    };
    Photo::new(PathBuf::from(name), decoded)
}

/// The file named in the row of `view`.
fn file_of(host: &RigHost, view: usize) -> String {
    host.window
        .get_slots()
        .row_data(view)
        .map_or_default(|row| row.file.to_string())
}

#[test]
fn a_photo_picked_earlier_and_read_later_is_dropped() {
    on_ui_thread(|| {
        let host = create().expect("the rig window is built");
        let ask = |view: usize| host.state.borrow().photo_questions[view].ask();
        let (a, b, c) = (ask(0), ask(0), ask(1));
        let message = || host.window.get_message().to_string();
        set_message(&host, READING);

        photo_ready(&host, 0, &b, Ok(named("small.png", [40, 30])));
        assert_eq!(file_of(&host, 0), "small.png");
        assert_eq!(message(), "Loaded small.png (40 x 30 px).");

        host.state
            .borrow_mut()
            .marks
            .click(0, CalibMode::Edge, [0.5, 0.5]);
        photo_ready(&host, 0, &a, Ok(named("large.png", [4000, 3000])));
        assert_eq!(file_of(&host, 0), "small.png");
        assert!(!host.state.borrow().marks.is_empty());
        assert_eq!(message(), "Loaded small.png (40 x 30 px).");

        photo_ready(&host, 0, &a, Err("x".to_owned()));
        assert_eq!(host.window.get_error_text().as_str(), "");

        photo_ready(&host, 1, &c, Ok(named("large.png", [4000, 3000])));
        assert_eq!(file_of(&host, 1), "large.png");
        crate::gui::window_local::release_all();
    });
}

#[test]
fn the_question_of_a_view_outlives_a_smaller_rig() {
    let mut state = State::new(blank_form(&[]));
    let asked = state.photo_questions[0].ask();
    state.open_form(blank_form(&[]), None);
    assert!(!asked.still_wanted(), "a photo of the old rig");

    let mut four = blank_form(&[]);
    four.views.truncate(4);
    state.open_form(four, None);
    assert_eq!(state.photo_questions.len(), 8);
    state.form.views = blank_form(&[]).views;
    state.sync_views();
    assert_eq!(state.photo_questions.len(), 8);
}

#[test]
fn reading_ends_with_a_photo_or_a_sentence() {
    const LOST: &str =
        "The photo could not be read: the worker thread could not be created (refused).";
    on_ui_thread(|| {
        let host = create().expect("the rig window is built");
        let message = || host.window.get_message().to_string();
        let error = || host.window.get_error_text().to_string();
        let held = || {
            let state = host.state.borrow();
            state.photos[0].as_ref().map(Photo::file_name)
        };
        let read = |photo: Result<Photo, String>| {
            let asked = host.state.borrow().photo_questions[0].ask();
            set_message(&host, READING);
            photo_ready(&host, 0, &asked, photo);
        };
        read(Ok(named("small.png", [40, 30])));

        read(Err(LOST.to_owned()));
        assert_eq!((message().as_str(), error().as_str()), ("", LOST));

        host.state.borrow_mut().job = Some(1);
        read(Ok(named("large.png", [4000, 3000])));
        assert_eq!(message(), "");
        assert_eq!(
            error(),
            "Wait for the calibration to finish, then load the photo again."
        );
        assert_eq!(held().as_deref(), Some("small.png"));

        {
            let mut state = host.state.borrow_mut();
            state.job = None;
            state.form.views.truncate(4);
            state.sync_views();
        }
        set_message(&host, READING);
        photo_ready(
            &host,
            99,
            &Asked::always(),
            Ok(named("large.png", [4000, 3000])),
        );
        assert_eq!((message().as_str(), error().as_str()), ("", ""));
        assert_eq!(held().as_deref(), Some("small.png"));
        assert_eq!(host.state.borrow().photos.len(), 4);

        decode_photo(&host, 99, PathBuf::from("gone.png"));
        assert_eq!(message(), "");
        crate::gui::window_local::release_all();
    });
}
