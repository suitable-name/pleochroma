//! The picture workers: what they trace, what the window asks for and shows, and a refused start.

use super::{CompareJob, PictureJobs, compare_done, outlines_done, trace_outlines};
use crate::{
    RoughColourWindow,
    gui::rough_colour::wizard::{
        state::{ComparePictures, OutlineJob, State, ViewOutlines, compare_pictures},
        steps::Step,
        test_fixtures::{
            Planner, compared_state, cube, cylinder_state, ready_state, two_view_rig, wizard,
        },
        view_model::{push_canvas, push_compare},
        work::SceneData,
    },
    harness_support::refuse_next_thread,
};
use pleochroma_cut_core::rough_plan::{
    colour_fit::zones::{OverlayOptions, project_overlay},
    locate::Rigid,
};
use pleochroma_cut_ui_units::on_ui_thread;
use std::sync::Arc;

const NOT_COMPARED: &str =
    "The comparison of this view could not be made: the worker thread could not be created";
const NOT_DRAWN: &str =
    "The outlines of the zones could not be drawn: the worker thread could not be created";

fn outline_job(alignment: Rigid) -> OutlineJob {
    OutlineJob {
        epoch: 1,
        geometry: cylinder_state().geometry.expect("a zone"),
        scene: Arc::new(SceneData::new(cube(), two_view_rig(), alignment)),
    }
}

/// The Compare step with a fit of two views, after its pictures were dropped once.
fn compare_state() -> State {
    let mut state = compared_state();
    state.forget_compare();
    state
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
fn the_traced_outlines_are_the_projected_boundaries() {
    let job = outline_job(Rigid::IDENTITY);
    let traced = trace_outlines(&job);
    let scene = job.scene.scene().expect("a usable scene");
    let overlay = project_overlay(&job.geometry, &scene, &OverlayOptions::default());
    assert_eq!(traced.len(), 2);
    for (view, lines) in traced.iter().enumerate() {
        let expected: ViewOutlines = overlay
            .iter()
            .filter(|o| o.view == view)
            .flat_map(|o| o.polylines.iter().map(|l| (l.zone, l.pixels.clone())))
            .collect();
        assert_eq!(*lines, expected, "view {view}");
        assert!(!lines.is_empty(), "view {view}");
    }

    let bad = outline_job(Rigid {
        translation: [f64::NAN; 3],
        ..Rigid::IDENTITY
    });
    let none = trace_outlines(&bad);
    assert_eq!(none, vec![ViewOutlines::new(), ViewOutlines::new()]);
}

#[test]
fn the_window_asks_shows_and_reports_the_comparison() {
    on_ui_thread(|| {
        let host = wizard(&Planner::default(), compare_state());
        let epoch = host.state.borrow().compare_epoch;
        push_compare(&host);
        push_compare(&host);
        assert_eq!(host.pictures.borrow().asked_compare(), [(epoch, 0)]);
        let w = &host.window;
        assert_eq!(w.get_compare_stats().as_str(), "Comparing this view...");

        let pictures = pictures_of(&host.state.borrow(), 0);
        let stats = pictures.stats.clone();
        compare_done(&host, epoch, 0, Some(pictures));
        assert_eq!(w.get_compare_stats().as_str(), stats);
        assert_eq!(w.get_compare_photo().size().width, 4);
        compare_done(&host, epoch - 1, 0, None);
        assert_eq!(w.get_compare_stats().as_str(), stats);

        let host = wizard(&Planner::default(), compare_state());
        *host.pictures.borrow_mut() = PictureJobs::refused();
        push_compare(&host);
        let error = host.window.get_error_text();
        assert!(error.starts_with(NOT_COMPARED), "{error}");
        *host.pictures.borrow_mut() = PictureJobs::recorded();
        push_compare(&host);
        assert_eq!(host.pictures.borrow().asked_compare().len(), 1);

        let host = wizard(&Planner::default(), compare_state());
        *host.pictures.borrow_mut() = PictureJobs::busy();
        let epoch = host.state.borrow().compare_epoch;
        for view in [0, 1, 0, 1] {
            host.state.borrow_mut().active_view = view;
            push_compare(&host);
        }
        assert_eq!(
            host.pictures.borrow().asked_compare(),
            [(epoch, 0), (epoch, 1), (epoch, 0), (epoch, 1)]
        );
    });
}

#[test]
fn the_compare_worker_starts_again_after_a_refusal() {
    on_ui_thread(|| {
        let job: CompareJob = compare_state().compare_request().expect("a job");
        let jobs = PictureJobs::new(&RoughColourWindow::new().expect("a window"));
        let fault = refuse_next_thread("rough-color-compare");
        assert!(jobs.compare(job.clone()).is_err());
        assert!(fault.reached());
        assert!(matches!(jobs.compare(job), Ok(None)));
    });
}

#[test]
fn the_window_asks_shows_and_reports_the_outlines() {
    on_ui_thread(|| {
        let zoned = || {
            let mut state = ready_state();
            state.geometry = cylinder_state().geometry;
            state.selected_zone = 1;
            state.step = Step::Fit;
            state.forget_overlay();
            state
        };
        let lines = |to_y: f64| -> Vec<ViewOutlines> {
            vec![vec![(1, vec![[0.5, 0.5], [3.5, to_y]])], Vec::new()]
        };
        let host = wizard(&Planner::default(), zoned());
        push_canvas(&host);
        push_canvas(&host);
        let asked = host.pictures.borrow().asked_outlines();
        assert_eq!(asked.len(), 1);
        let epoch = asked[0];
        let photo = || {
            let image = host.window.get_photo();
            let pixels = image.to_rgba8().expect("a picture");
            pixels.as_bytes().to_vec()
        };
        let plain = photo();
        outlines_done(&host, epoch, Some(lines(0.5)));
        let drawn = photo();
        assert_ne!(drawn, plain);
        outlines_done(&host, epoch - 1, Some(lines(2.5)));
        assert_eq!(photo(), drawn);
        outlines_done(&host, epoch - 1, None);
        assert_eq!(host.window.get_error_text().as_str(), "");
        outlines_done(&host, epoch, None);
        assert_eq!(
            host.window.get_error_text().as_str(),
            "The outlines of the zones could not be drawn."
        );

        let host = wizard(&Planner::default(), zoned());
        *host.pictures.borrow_mut() = PictureJobs::refused();
        push_canvas(&host);
        let error = host.window.get_error_text();
        assert!(error.starts_with(NOT_DRAWN), "{error}");
        *host.pictures.borrow_mut() = PictureJobs::recorded();
        push_canvas(&host);
        assert_eq!(host.pictures.borrow().asked_outlines().len(), 1);
    });
}

#[test]
fn a_refused_outline_worker_is_told_and_tries_again() {
    on_ui_thread(|| {
        let jobs = PictureJobs::new(&RoughColourWindow::new().expect("a window"));
        let fault = refuse_next_thread("rough-color-outlines");
        assert!(jobs.outlines(outline_job(Rigid::IDENTITY)).is_err());
        assert!(fault.reached());
        assert!(jobs.outlines(outline_job(Rigid::IDENTITY)).is_ok());
    });
}
