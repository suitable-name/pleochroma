//! Tests of the ends of an update that land later: the measurement, the write and the look at
//! a rewritten row, and the presses that do nothing while one of them is under way.

use super::{
    session::{self, EndReason, HdrState},
    tests_update::{curves, video_job},
    tests_view::{job_from, lit_context},
    tests_window::{Shown, lock_view_tabs, shown_view},
    update::{
        CONTENT, EDITED_SINCE, REQUEST, Stage, Stored, UpdateOutcome, UpdateRequest, WORK, Work,
        finish_video, finish_write, follow_list, land_content, refresh_can_update,
        update_job_from_view,
    },
};
use crate::{
    MainWindow, MessageModel, RenderJobsModel,
    bridge::render_thread::{PlanesOwner, RenderContext},
    gui::{
        background::{Lost, Question},
        window_local::release_all,
    },
};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_render_jobs::RenderJobFile;
use slint::ComponentHandle as _;
use std::sync::PoisonError;

/// A view of a still job, with nothing under way.
fn fresh_still() -> Shown {
    let (job, _) = job_from(lit_context("Sapphire", 0.3));
    WORK.set(None);
    shown_view(&job)
}

/// The request of an update of the view that waits in `stage`.
fn asked(shown: &Shown, stage: Stage) -> UpdateRequest {
    let loaded = session::loaded().expect("a view");
    REQUEST.set(1);
    WORK.set(Some(Work {
        generation: loaded.generation,
        request: 1,
        stage,
    }));
    UpdateRequest {
        loaded,
        request: 1,
        scene_generation: RenderContext::lock(&shown.ctx).scene_generation(),
    }
}

fn work() -> Option<Work> {
    WORK.with(|work| *work)
}

fn can_update(ui: &MainWindow) -> bool {
    ui.global::<RenderJobsModel>().get_job_view_can_update()
}

/// The message on top and its kind.
fn said(ui: &MainWindow) -> (String, String) {
    let messages = ui.global::<MessageModel>();
    (
        messages.get_text().to_string(),
        messages.get_kind().to_string(),
    )
}

fn pair(text: &str, kind: &str) -> (String, String) {
    (text.to_string(), kind.to_string())
}

fn saved_answer(request: &UpdateRequest) -> Stored {
    Stored {
        outcome: UpdateOutcome::Saved { requeued: false },
        notice: None,
        revision: Some(request.loaded.revision + 1),
    }
}

fn unwritten(outcome: UpdateOutcome) -> Stored {
    Stored {
        outcome,
        notice: None,
        revision: None,
    }
}

fn relabelled(request: &UpdateRequest) -> RenderJobFile {
    let mut new = (*request.loaded.job).clone();
    new.label = "Updated".to_string();
    new
}

/// A view with a write under way, and the job it writes.
fn saving() -> (Shown, UpdateRequest, RenderJobFile) {
    let shown = fresh_still();
    let request = asked(&shown, Stage::Saving);
    let new = relabelled(&request);
    (shown, request, new)
}

const SAVED: &str = "Job 7 now shows this view.";

#[test]
fn every_end_of_the_write_clears_the_stage_and_is_told() {
    on_ui_thread(|| {
        let (shown, request, new) = saving();
        let answer = saved_answer(&request);
        finish_write(&shown.ui, &request, &new, Ok(answer));
        assert_eq!(work(), None);
        assert_eq!(said(&shown.ui), pair(SAVED, "info"));
        let view = session::loaded().expect("a view");
        assert_eq!(view.revision, request.loaded.revision + 1);
        assert_eq!(*view.job, new);
        assert!(can_update(&shown.ui));

        let (shown, request, new) = saving();
        let answer = unwritten(UpdateOutcome::RowChanged);
        finish_write(&shown.ui, &request, &new, Ok(answer));
        assert_eq!(work(), None);
        assert_eq!(said(&shown.ui), pair(EDITED_SINCE, "warning"));
        assert!(session::loaded().expect("a view").row_changed);
        assert!(!can_update(&shown.ui));

        let (shown, request, new) = saving();
        let answer = unwritten(UpdateOutcome::Refused("No room.".into()));
        finish_write(&shown.ui, &request, &new, Ok(answer));
        assert_eq!(work(), None);
        assert_eq!(said(&shown.ui), pair("No room.", "warning"));

        let (shown, request, new) = saving();
        let answer = unwritten(UpdateOutcome::Unchanged);
        finish_write(&shown.ui, &request, &new, Ok(answer));
        assert_eq!(work(), None);
        let unchanged = "This view already matches the job; nothing was changed.";
        assert_eq!(said(&shown.ui), pair(unchanged, "info"));

        let (shown, request, new) = saving();
        finish_write(&shown.ui, &request, &new, Err(Lost::Panicked));
        assert_eq!(work(), None);
        let lost = Lost::Panicked.sentence("The job could not be saved");
        assert_eq!(said(&shown.ui), pair(&lost, "error"));
        assert!(can_update(&shown.ui));

        let (shown, request, new) = saving();
        session::end(&shown.ui, EndReason::BackToMyView);
        let answer = saved_answer(&request);
        finish_write(&shown.ui, &request, &new, Ok(answer));
        assert_eq!(work(), None);
        assert_eq!(said(&shown.ui), pair(SAVED, "info"));
        assert!(session::loaded().is_none());

        let (shown, request, new) = saving();
        let newer = Work {
            generation: request.loaded.generation,
            request: 2,
            stage: Stage::Saving,
        };
        WORK.set(Some(newer));
        let answer = saved_answer(&request);
        finish_write(&shown.ui, &request, &new, Ok(answer));
        assert_eq!(work(), Some(newer));
        assert_eq!(said(&shown.ui), pair(SAVED, "info"));
        release_all();
    });
}

#[test]
fn a_press_during_a_measurement_or_a_save_does_nothing() {
    on_ui_thread(|| {
        let visible = |ui: &MainWindow| ui.global::<MessageModel>().get_visible();

        let shown = fresh_still();
        session::end(&shown.ui, EndReason::BackToMyView);
        update_job_from_view(&shown.ui);
        assert_eq!(
            said(&shown.ui),
            pair("No job view is showing.", "warning")
        );

        for stage in [Stage::Measuring, Stage::Saving] {
            let shown = fresh_still();
            let _request = asked(&shown, stage);
            let before = work();
            update_job_from_view(&shown.ui);
            assert!(!visible(&shown.ui), "{stage:?}");
            assert_eq!(work(), before, "{stage:?}");
        }

        let shown = fresh_still();
        lock_view_tabs(&shown.ui);
        update_job_from_view(&shown.ui);
        assert!(!visible(&shown.ui));
        assert_eq!(work(), None);

        let shown = fresh_still();
        RenderContext::lock(&shown.ctx).planes_owner = PlanesOwner::Editor { generation: 1 };
        update_job_from_view(&shown.ui);
        assert_eq!(
            said(&shown.ui),
            pair(
                "The view on screen is not the view of this job. Load the job view again first.",
                "warning"
            )
        );
        assert_eq!(work(), None);

        let shown = fresh_still();
        let generation = shown.loaded.generation;
        WORK.set(Some(Work {
            generation: generation - 1,
            request: 1,
            stage: Stage::Saving,
        }));
        update_job_from_view(&shown.ui);
        let now = work().expect("the press goes on to the desk");
        assert_eq!((now.generation, now.stage), (generation, Stage::Saving));

        let shown = fresh_still();
        session::set_hdr(&shown.loaded, HdrState::Pending);
        update_job_from_view(&shown.ui);
        assert_eq!(
            said(&shown.ui),
            pair("Checking the HDR map of this job...", "warning")
        );
        release_all();
    });
}

#[test]
fn a_failed_measurement_is_one_error_and_update_is_on_again() {
    on_ui_thread(|| {
        let measuring = || {
            WORK.set(None);
            let shown = shown_view(&video_job("out/clip"));
            let request = asked(&shown, Stage::Measuring);
            let mut new = (*request.loaded.job).clone();
            new.scene.girdle_frosted = true;
            (shown, request, new)
        };
        let two = || Ok(vec![curves(), curves()]);

        let (shown, request, new) = measuring();
        let sentence = "The curves could not be measured: the worker thread could not be created \
                        (no room).";
        finish_video(&shown.ui, request, new, Err(sentence.into()));
        assert_eq!(said(&shown.ui), pair(sentence, "error"));
        assert_eq!(work(), None);
        assert!(can_update(&shown.ui));

        let (shown, request, new) = measuring();
        finish_video(&shown.ui, request, new, Ok(vec![curves()]));
        let one_set = "The video overlay needs the metric curves of its axes: one set for each \
                       axis.";
        assert_eq!(said(&shown.ui), pair(one_set, "warning"));
        assert_eq!(work(), None);

        let (shown, request, new) = measuring();
        RenderContext::lock(&shown.ctx).yaw += 0.3;
        finish_video(&shown.ui, request, new, two());
        let changed = "The view changed while this update was being prepared. Try Update Job \
                       again.";
        assert_eq!(said(&shown.ui), pair(changed, "warning"));
        assert_eq!(work(), None);

        let (shown, request, new) = measuring();
        let newer = Work {
            generation: request.loaded.generation,
            request: 2,
            stage: Stage::Measuring,
        };
        WORK.set(Some(newer));
        finish_video(&shown.ui, request, new, two());
        assert!(!shown.ui.global::<MessageModel>().get_visible());
        assert_eq!(work(), Some(newer));

        let (shown, request, new) = measuring();
        let generation = request.loaded.generation;
        finish_video(&shown.ui, request, new, two());
        assert_eq!(
            work(),
            Some(Work {
                generation,
                request: 1,
                stage: Stage::Saving,
            })
        );
        release_all();
    });
}

#[test]
fn the_job_list_tells_the_view_what_changed() {
    on_ui_thread(|| {
        let shown = fresh_still();
        let ui = &shown.ui;
        let listed = shown
            .db
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .list_render_jobs()
            .expect("the list reads");
        let view = || session::loaded().expect("a view");
        refresh_can_update(ui);

        let before = CONTENT.with(Question::current);
        follow_list(ui, &listed);
        assert!(before.still_wanted());
        assert!(can_update(ui));

        let mut rewritten = listed.clone();
        for meta in &mut rewritten {
            if meta.job_id == 7 {
                meta.revision += 1;
            }
        }
        let before = CONTENT.with(Question::current);
        follow_list(ui, &rewritten);
        assert!(!before.still_wanted(), "the desk was asked");

        land_content(ui, &shown.loaded, Ok(Ok(Some((5, true)))));
        assert_eq!(view().revision, 5);
        assert!(can_update(ui));

        for answer in [Ok(Ok(None)), Ok(Err("x".to_string())), Err(Lost::Closed)] {
            land_content(ui, &shown.loaded, answer);
            assert_eq!((view().revision, view().row_changed), (5, false));
            assert!(can_update(ui));
        }

        land_content(ui, &shown.loaded, Ok(Ok(Some((6, false)))));
        assert!(view().row_changed);
        assert!(!can_update(ui));
        assert_eq!(
            ui.global::<RenderJobsModel>()
                .get_job_view_update_reason()
                .as_str(),
            EDITED_SINCE
        );

        let mut live = RenderContext::lock(&shown.ctx);
        let fresh = session::begin(
            ui,
            &mut live,
            shown.loaded.id,
            shown.loaded.revision,
            std::sync::Arc::clone(&shown.loaded.job),
        );
        drop(live);
        land_content(ui, &shown.loaded, Ok(Ok(Some((6, false)))));
        assert!(!fresh.row_changed);
        assert!(!view().row_changed);

        let without: Vec<_> = listed.iter().filter(|meta| meta.job_id != 7).cloned().collect();
        follow_list(ui, &without);
        assert_eq!(ui.global::<RenderJobsModel>().get_job_view_id(), -1);
        follow_list(ui, &[]);
        assert_eq!(ui.global::<RenderJobsModel>().get_job_view_id(), -1);
        release_all();
    });
}
