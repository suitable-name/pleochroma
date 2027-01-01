//! What the window gets for its step strip and for the names of the chosen files.

use super::{file_name, file_texts, push_calibration, push_steps};
use crate::gui::rough_colour::wizard::{
    host::deliver,
    state::{Job, State},
    steps::{Step, closed_reason},
    test_fixtures::{Planner, ready_state, wizard},
    work::{BacklightChoice, CameraChoice},
};
use pleochroma::color::led::LedKind;
use pleochroma_cut_ui_units::on_ui_thread;
use slint::Model as _;
use std::{path::Path, sync::Arc};

const RUNNING: &str = "A step is running. Wait for it or press Cancel.";

#[test]
fn the_window_gets_a_reason_for_every_step() {
    on_ui_thread(|| {
        let host = wizard(&Planner::default(), State::new());
        let reasons = || -> Vec<String> {
            host.window
                .get_step_reasons()
                .iter()
                .map(|reason| reason.to_string())
                .collect()
        };
        let expected = || -> Vec<String> {
            let facts = host.state.borrow().facts();
            Step::ALL
                .iter()
                .map(|&step| closed_reason(step, &facts).to_owned())
                .collect()
        };
        push_steps(&host);
        assert_eq!(reasons(), expected());
        assert_eq!(reasons().len(), 8);
        assert_eq!(
            host.window.get_next_hint().as_str(),
            "Pick a camera rig first."
        );

        *host.state.borrow_mut() = ready_state();
        {
            let mut state = host.state.borrow_mut();
            let epoch = state.input_epoch;
            state.job = Some(Job {
                ticket: 1,
                cancel: Arc::default(),
                epoch,
            });
        }
        host.window.set_busy(true);
        push_steps(&host);
        assert_eq!(reasons(), [RUNNING; 8]);

        deliver(
            &host,
            1,
            false,
            Ok::<(), String>(()),
            |_, ()| {},
            |_, _| {},
        );
        assert_eq!(reasons(), expected());
        assert!(reasons().iter().all(|reason| reason != RUNNING));
    });
}

#[test]
fn a_chosen_file_shows_its_name_and_keeps_its_path() {
    let named = |name: &str, path: &str| (name.to_owned(), path.to_owned());
    let none = named("", "");
    for (choice, expected) in [
        (
            CameraChoice::Curves(Some("lab/2026/curves.csv".into())),
            named("curves.csv", "lab/2026/curves.csv"),
        ),
        (
            CameraChoice::Filters(Some("set.csv".into())),
            named("set.csv", "set.csv"),
        ),
        (CameraChoice::Curves(None), none.clone()),
        (CameraChoice::Fallback, none.clone()),
    ] {
        assert_eq!(file_texts(choice.file()), expected);
    }
    for (choice, expected) in [
        (
            BacklightChoice::Csv(Some("lab/led.csv".into())),
            named("led.csv", "lab/led.csv"),
        ),
        (BacklightChoice::Csv(None), none.clone()),
        (BacklightChoice::Led(LedKind::B3), none.clone()),
        (BacklightChoice::Auto, none),
    ] {
        assert_eq!(file_texts(choice.file()), expected);
    }
    assert_eq!(file_name(Path::new("/")), "/");
}

#[test]
fn the_window_gets_name_and_path() {
    on_ui_thread(|| {
        let mut state = State::new();
        state.camera = CameraChoice::Curves(Some("lab/2026/curves.csv".into()));
        state.backlight = BacklightChoice::Csv(Some("lab/led.csv".into()));
        let host = wizard(&Planner::default(), state);
        push_calibration(&host);
        let w = &host.window;
        assert_eq!(w.get_camera_file_text().as_str(), "curves.csv");
        assert_eq!(w.get_camera_file_path().as_str(), "lab/2026/curves.csv");
        assert_eq!(w.get_backlight_file_text().as_str(), "led.csv");
        assert_eq!(w.get_backlight_file_path().as_str(), "lab/led.csv");
    });
}
