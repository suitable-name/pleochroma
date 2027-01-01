//! What the dialog's model is told.

use super::{ASPECT_NOTE, Seed, publish_notes, publish_static};
use crate::{
    JobEditModel, MainWindow,
    gui::render_jobs::edit::fixtures::{Sweep, seed_of, still, video},
    settings::model::RemoteAvailability,
};
use pleochroma_render_jobs::{JobKind, RenderJobFile, state::JobState};
use slint::ComponentHandle as _;

/// The seed of `job` as job 7.
fn seventh(job: RenderJobFile) -> Seed {
    let mut seed = seed_of(job, JobState::Queued);
    seed.id = 7;
    seed
}

/// A still of 1920 by 1080 pixels with the preset label `label`.
fn framed(label: &str) -> RenderJobFile {
    let mut job = still();
    job.scene.width = 1920;
    job.scene.height = 1080;
    if let JobKind::Still(still) = &mut job.kind {
        still.preset_label = label.to_owned();
    }
    job
}

#[test]
fn the_texts_of_the_job_editor_read_as_its_model_says() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let model = ui.global::<JobEditModel>();
        let notes = |seed: &Seed, width: i32, height: i32, frames: u32| {
            let mut now = seed.controls.clone();
            now.size_preset = 2;
            now.custom_width = width;
            now.custom_height = height;
            publish_notes(&ui, seed, &now, RemoteAvailability::NONE, frames);
        };

        let swept = seventh(video(Sweep {
            axes: vec![0],
            start: -90.0,
            end: 90.0,
            step: 1.0,
        }));
        publish_static(&ui, &swept);
        publish_notes(
            &ui,
            &swept,
            &swept.controls.clone(),
            RemoteAvailability::NONE,
            181,
        );
        assert_eq!(model.get_title(), "Job 7");
        assert_eq!(model.get_frames_text(), "181 frames in all");

        let studio = seventh(framed("Studio"));
        notes(&studio, 100, 100, 1);
        assert_eq!(model.get_aspect_note(), ASPECT_NOTE);
        assert_eq!(model.get_frames_text(), "");
        notes(&studio, 1920, 1080, 1);
        assert_eq!(model.get_aspect_note(), "");
        notes(&seventh(framed("")), 100, 100, 1);
        assert_eq!(model.get_aspect_note(), "");
    });
}
