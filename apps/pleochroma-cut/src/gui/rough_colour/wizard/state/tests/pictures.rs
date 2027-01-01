//! The canvas of the active view and what the Compare step keeps of every view.

use super::*;
use crate::gui::rough_colour::wizard::{
    brush::BrushMode,
    compare::fixtures::sample_fit,
    raster::{Rgba, crop_zoom},
    test_fixtures::{compared_state, ready_state},
};

#[test]
fn the_canvas_is_drawn_only_in_the_steps_that_show_it() {
    let mut state = ready_state();
    for step in Step::ALL {
        state.step = step;
        let shows = matches!(
            step,
            Step::Calibration | Step::Masks | Step::Surfaces | Step::Fit
        );
        assert_eq!(step.shows_photo(), shows, "{step:?}");
        assert_eq!(state.canvas_image().is_some(), shows, "{step:?}");
    }

    state.active_view = 2;
    state.step = Step::Masks;
    assert!(state.canvas_image().is_none(), "an empty slot");
    state.active_view = 0;

    state.paint_mask(0, [0.5, 0.5], 0.75, BrushMode::Exclude);
    if let Some(view) = state.prepared[0].as_mut().map(Arc::make_mut) {
        view.triangles = vec![3; view.grid.width * view.grid.height];
    }
    state.windows.insert(3);
    let plain = Rgba::clone(state.prepared[0].as_ref().expect("view 0").picture());
    assert_ne!(state.canvas_image(), Some(plain.clone()), "the mask");
    state.step = Step::Surfaces;
    assert_ne!(state.canvas_image(), Some(plain.clone()), "the window");
    state.step = Step::Calibration;
    assert_eq!(state.canvas_image(), Some(plain));
}

fn pictures_of(state: &State, view: usize) -> ComparePictures {
    compare_pictures(
        state.prepared[view].as_ref().expect("a view"),
        state.fit_output().expect("a fit"),
        state.calibrated_space().as_ref(),
    )
    .expect("a view with a render")
}

#[test]
fn each_view_is_compared_once_until_the_fit_changes() {
    let mut state = compared_state();
    state.forget_compare();
    let epoch = state.compare_epoch;

    let job = state.compare_request().expect("a job");
    assert_eq!((job.epoch, job.view), (epoch, 0));
    assert!(state.compare_request().is_none());
    assert_eq!(state.compare_line(), "Comparing this view...");

    assert!(state.take_compare(epoch, 0, Some(pictures_of(&state, 0))));
    let expected = pictures_of(&state, 0);
    state.compare_centre = [0.3, 0.6];
    for zoom in [1, 2, 4] {
        let (photo, render, heat) = state.compare_images(zoom).expect("kept");
        assert_eq!(photo, crop_zoom(&expected.photo, [0.3, 0.6], zoom));
        assert_eq!(render, crop_zoom(&expected.render, [0.3, 0.6], zoom));
        assert_eq!(heat, crop_zoom(&expected.heat, [0.3, 0.6], zoom));
    }
    assert_eq!(state.compare_line(), expected.stats);
    assert!(state.compare_request().is_none());

    state.active_view = 1;
    assert!(state.compare_request().is_some());
    state.withdraw_compare(epoch - 1, 1);
    assert!(state.compare_request().is_none());
    state.withdraw_compare(epoch, 1);
    assert!(state.compare_request().is_some());
    assert!(state.take_compare(epoch, 1, None));
    assert_eq!(
        state.compare_line(),
        "The comparison of this view could not be made."
    );
    assert!(state.compare_images(1).is_none());

    state.active_view = 0;
    assert!(state.compare_request().is_none(), "kept");
    state.active_view = 2;
    assert!(state.compare_request().is_none(), "no render");

    state.forget_compare();
    state.active_view = 0;
    let late = pictures_of(&state, 0);
    assert!(!state.take_compare(epoch, 0, Some(late)));
    assert!(state.compare_request().is_some_and(|job| job.epoch > epoch));

    state.step = Step::Fit;
    state.active_view = 1;
    assert!(state.compare_request().is_none());
    assert!(state.compare_images(1).is_none());

    state.step = Step::Compare;
    state.show_fit(ShownFit {
        output: Arc::new(FitOutput::from_stored(one_zone(), sample_fit())),
        accepted: false,
    });
    assert!(state.compare_request().is_none());
    assert_eq!(
        state.compare_line(),
        "The render is not stored with the plan. Load the photos, prepare them and run the fit again to see the render next to the photos."
    );
    assert_eq!(State::new().compare_line(), "");
}
