//! What Edit Render Job takes from the stored job and not from the settings of today.

use super::{
    footer::{EditKind, FooterFacts, Motion, VideoChanges, first_picture_field, footer_text},
    material::{JobMaterials, material_edit, resolve_job_material},
    output::taken_note,
    save::{SaveOutcome, create_from_edit, prepared_job, write_edit},
    seed::{Seed, edit_from_controls, publish_notes, read_controls, remote_note, write_controls},
    tests_save::{
        db, facts, label_edit, measured, put, reload, save, still_job, store, video_job,
        video_seed,
    },
};
use crate::{
    bridge::render_thread::RenderContext,
    gui::{
        tilt::video_export::params::{TiltStep, TiltSweep},
        vault_desk::Vault,
    },
    settings::model::{RemoteAvailability, SET_UP_COORDINATOR},
};
use pleochroma_render_jobs::{
    JobKind, RenderJobFile,
    edit::{JobEdit, Requeue},
    job::{
        OverlayMetric, OverlaySelection, TILT_CURVES_FIGURE_MODEL, format_for,
    },
    state::JobState,
};
use pleochroma_vault::db::sqlite::{ExpectedRow, RenderJobState};
use slint::ComponentHandle as _;
use std::{
    path::Path,
    sync::{Arc, Mutex},
};

mod progress;
mod writing;

/// A queued video over `axis` with Brilliance on and curves of its own, whose dialog has
/// Sapphire chosen. Nothing is measured yet.
pub(super) fn sapphire_video_seed(axis: u32) -> Seed {
    let mut job = video_job("frames/clip");
    if let JobKind::TiltVideo(video) = &mut job.kind {
        video.axis_index = axis;
        video.overlay = OverlaySelection::default().with(OverlayMetric::Brilliance, true);
        video.set_curves(measured(0.9), TILT_CURVES_FIGURE_MODEL);
    }
    job.format = format_for(&job);
    let name = job.scene.material.name.clone();
    let expected = ExpectedRow {
        state: RenderJobState::Queued,
        frames_done: 0,
        revision: 0,
    };
    let mut seed = Seed::new(1, expected, JobState::Queued, job, vec![name]);
    let materials = JobMaterials::of(&RenderContext::default());
    let change = resolve_job_material(&materials, &seed.job, "Sapphire").expect("resolves");
    seed.material_edit = Some(material_edit(change));
    seed
}

/// A stored video job with Brilliance on and curves of the legacy figure model.
fn stale_video_job() -> RenderJobFile {
    let mut job = video_job("frames/clip");
    if let JobKind::TiltVideo(video) = &mut job.kind {
        video.overlay = OverlaySelection::default().with(OverlayMetric::Brilliance, true);
        video.set_curves(measured(0.5), 1);
    }
    job.format = format_for(&job);
    job
}

#[test]
fn an_overlay_or_an_axis_change_keeps_the_measured_curves() {
    let mut seed = sapphire_video_seed(2);
    let mut now = seed.controls.clone();
    seed.curves.follow(now.material_index);
    let ticket = seed.curves.begin(seed.generation).0;
    let sets = [0.0_f32, 0.1, 0.2, 0.3].map(|value| measured(value).remove(0));
    assert!(seed.curves.accept(ticket, Ok(sets.to_vec())));

    let firsts = |seed: &Seed, now: &super::seed::Controls| {
        let edit = edit_from_controls(seed, now).expect("an edit");
        assert_eq!(edit.curves_model, pleochroma::color::metrics::FIGURE_MODEL_VERSION);
        edit.curves
            .expect("the curves are attached")
            .iter()
            .map(|set| set.brilliance[0].to_bits())
            .collect::<Vec<_>>()
    };
    let bits = |values: &[f32]| values.iter().map(|value| value.to_bits()).collect::<Vec<_>>();
    assert_eq!(firsts(&seed, &now), bits(&[0.2]));
    now.overlay[4] = true;
    seed.curves.follow(now.material_index);
    assert_eq!(firsts(&seed, &now), bits(&[0.2]));
    now.axes[0] = true;
    seed.curves.follow(now.material_index);
    assert_eq!(firsts(&seed, &now), bits(&[0.2, 0.0]));
    assert!(!seed.curves.is_running());
}

#[test]
fn a_new_label_keeps_a_finished_video_with_stale_curves_done() {
    let db = db();
    let id = store(&db, &stale_video_job());
    put(&db, id, "done", 3);
    let (meta, job) = reload(&db, id);
    let mut seed = video_seed(&meta, job);
    let mut now = seed.controls.clone();
    now.label = "New label".to_string();
    let plain = edit_from_controls(&seed, &now).expect("an edit");
    seed.curves.follow(now.material_index);
    let ticket = seed.curves.begin(seed.generation).0;
    assert!(seed.curves.accept(ticket, Ok(measured(0.5))));
    let after_measuring = edit_from_controls(&seed, &now).expect("an edit");

    for edit in [plain, after_measuring] {
        assert_eq!(edit.curves, None);
        assert!(edit.only_label_or_name());
        assert_eq!(save(&db, id, &edit, Requeue::NotAsked), SaveOutcome::Saved);
        let (meta, job) = reload(&db, id);
        assert_eq!((meta.state.as_str(), meta.frames_done), ("done", 3));
        assert_eq!(job.label, "New label");
        assert_eq!(job.video().map(|video| video.curves_model), Some(1));
    }
}

#[test]
fn a_stale_video_can_be_saved_as_a_new_job() {
    let db = db();
    let job = stale_video_job();
    let id = store(&db, &job);
    let library = Arc::new(Mutex::new(db));
    let vault = Vault::for_test(Arc::clone(&library), None);
    let new_id = create_from_edit(&vault, id, &job, &label_edit())
        .expect("the run measures")
        .id;
    let db = library.lock().expect("the vault");
    let (meta, copy) = reload(&db, new_id);
    assert_eq!(meta.state, RenderJobState::Queued);
    assert_eq!(copy.video().map(|video| video.curves_model), Some(1));

    let bring = |model: u32| {
        let (meta, stored) = reload(&db, id);
        let edit = JobEdit {
            curves: Some(measured(0.2)),
            curves_model: model,
            ..JobEdit::default()
        };
        let seeded = ExpectedRow::from_meta(&meta);
        write_edit(&db, &meta, &stored, &seeded, &edit, Requeue::NotAsked, false)
    };
    let before = reload(&db, id).1;
    let refused = bring(1);
    assert!(
        matches!(&refused, SaveOutcome::Refused(text) if text.contains("must be measured again")),
        "{refused:?}"
    );
    assert_eq!(reload(&db, id).1, before);
    let brought = bring(TILT_CURVES_FIGURE_MODEL);
    drop(db);
    assert_eq!(brought, SaveOutcome::Saved);
}

#[test]
fn the_footer_names_the_control_that_changed() {
    let db = db();
    let id = store(&db, &video_job("frames/clip"));
    let (meta, job) = reload(&db, id);
    let seeded = video_seed(&meta, job).controls;
    let mut folder = seeded.clone();
    folder.output_folder = "elsewhere".to_string();
    let mut name = seeded.clone();
    name.video_name = "another".to_string();
    let mut sized = folder.clone();
    sized.size_preset = 1;
    for (now, is_video, expected) in [
        (&folder, true, Some("folder")),
        (&name, true, Some("folder")),
        (&folder, false, None),
        (&sized, true, Some("size")),
        (&seeded, true, None),
    ] {
        assert_eq!(
            first_picture_field(&seeded, now, false, is_video),
            expected,
            "{now:?} {is_video}"
        );
    }

    for (field, word) in [(Some("folder"), "folder"), (None, "picture")] {
        let failed = FooterFacts {
            edit: EditKind {
                edited: true,
                resets: true,
                ..EditKind::default()
            },
            field,
            ..facts(JobState::Failed)
        };
        assert_eq!(
            footer_text(&failed),
            format!(
                "Failed job: Save puts it back in the queue. The {word} changed, so it renders from the start."
            )
        );
    }
}

#[test]
fn the_axes_and_the_sweep_are_named_for_what_changed() {
    let waiting = FooterFacts {
        is_video: true,
        frames_done: 36,
        total_frames: 72,
        edit: EditKind {
            edited: true,
            resets: true,
            only_label: false,
        },
        ..facts(JobState::Queued)
    };
    let changed = |video| FooterFacts { video, ..waiting };
    let motion = |motion| VideoChanges {
        motion,
        ..VideoChanges::default()
    };
    assert_eq!(Motion::of(false, false), Motion::Kept);
    let sweep = motion(Motion::of(true, false));
    let sweep_text = "The sweep changed, so the video renders from the start (72 frames).";
    let samples = VideoChanges {
        samples_moved: true,
        ..VideoChanges::default()
    };
    for (shown, expected) in [
        (changed(sweep), sweep_text),
        (
            changed(motion(Motion::of(false, true))),
            "The axes changed, so the video renders from the start (72 frames).",
        ),
        (
            changed(motion(Motion::of(true, true))),
            "The sweep and the axes changed, so the video renders from the start (72 frames).",
        ),
        (
            changed(VideoChanges {
                folder_changed: true,
                ..sweep
            }),
            "The folder changed, so the video renders from the start. Its finished frames stay in the old folder.",
        ),
        (
            changed(samples),
            "Changing the samples renders the 36 finished frames again.",
        ),
        (
            FooterFacts {
                frames_done: 0,
                ..changed(samples)
            },
            "Waiting job: Save changes it in place.",
        ),
        (
            FooterFacts {
                state: JobState::Paused,
                ..changed(sweep)
            },
            sweep_text,
        ),
    ] {
        assert_eq!(footer_text(&shown), expected, "{shown:?}");
    }
    let failed = FooterFacts {
        state: JobState::Failed,
        ..changed(sweep)
    };
    let said = footer_text(&failed);
    assert!(
        said.starts_with("Failed job: Save puts it back in the queue."),
        "{said}"
    );
}

#[test]
fn a_saved_material_change_names_the_material_once() {
    let mut job = still_job("out/a.png");
    job.design.material = "Diamond".into();
    let materials = JobMaterials::of(&RenderContext::default());
    let change = resolve_job_material(&materials, &job, "Sapphire").expect("resolves");
    for (edit, expected) in [(material_edit(change), "Sapphire"), (label_edit(), "Diamond")] {
        let new = prepared_job(&job, &edit).expect("it applies");
        assert_eq!(new.design.material, expected);
        assert_eq!(new.scene.material.name, expected);
    }
}

#[test]
fn a_new_job_that_got_a_number_can_be_named() {
    let db = db();
    let job = still_job("out/a.png");
    let id = store(&db, &job);
    let library = Arc::new(Mutex::new(db));
    let vault = Vault::for_test(Arc::clone(&library), None);
    let new_id = create_from_edit(&vault, id, &job, &label_edit())
        .expect("saves")
        .id;
    let (_, copy) = reload(&library.lock().expect("the vault"), new_id);
    assert_eq!(
        taken_note(Path::new("out/a.png"), Path::new(&copy.output)).as_deref(),
        Some("The name was taken, so it writes to a (2).png.")
    );
}

#[test]
fn a_queued_video_and_the_same_video_edited_have_one_frame_count() {
    let db = db();
    let mut job = video_job("frames/clip");
    if let JobKind::TiltVideo(video) = &mut job.kind {
        video.start_deg = -90.0;
        video.end_deg = 90.0;
        video.step_deg = 1.0;
        video.total_frames = 181;
    }
    let id = store(&db, &job);
    let seeded = || {
        let (meta, stored) = reload(&db, id);
        video_seed(&meta, stored)
    };

    for (typed, step, frames) in [("0.125", 0.125_f64, 1441), ("0.1", 0.1, 1801)] {
        let seed = seeded();
        let mut controls = seed.controls.clone();
        controls.step_text = typed.to_owned();
        let edit = edit_from_controls(&seed, &controls).expect("the edit is built");
        assert_eq!(edit.sweep, Some((-90.0, 90.0, step)), "{typed}");
        assert_eq!(save(&db, id, &edit, Requeue::NotAsked), SaveOutcome::Saved);
        let (_, saved) = reload(&db, id);
        let video = saved.video().expect("still a tilt video");
        assert_eq!(video.step_deg.to_bits(), step.to_bits(), "{typed}");
        assert_eq!(video.total_frames, frames, "{typed}");
    }
    let tenth = TiltStep::nearest(0.1);
    assert_eq!(TiltSweep::of(-90.0, 90.0, tenth).frame_count(1), 1801);

    let seed = seeded();
    let untouched = edit_from_controls(&seed, &seed.controls.clone()).expect("the edit is built");
    assert_eq!(untouched.sweep, None);
    for typed in ["0", "-1", "NaN"] {
        let mut controls = seed.controls.clone();
        controls.step_text = typed.to_owned();
        assert_eq!(
            edit_from_controls(&seed, &controls).map(|edit| edit.sweep),
            Err("The tilt step must be between 0.01 and 5 degrees.".to_owned()),
            "{typed}"
        );
    }
}

#[test]
fn the_note_says_what_the_compute_choice_means_without_a_coordinator() {
    for (index, configured, expected) in [
        (0, false, SET_UP_COORDINATOR),
        (
            1,
            false,
            "No coordinator is set up, so this job fails when it runs. Set one up in File > Remote Rendering..., or choose Local Only.",
        ),
        (
            2,
            false,
            "No coordinator is set up, so this computer renders the job alone.",
        ),
        (0, true, ""),
        (1, true, ""),
        (2, true, ""),
    ] {
        assert_eq!(
            remote_note(index, configured),
            expected,
            "{index} {configured}"
        );
    }
}

#[test]
fn the_note_follows_the_choice_and_asks_no_reachability() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = crate::MainWindow::new().expect("the window is built");
        let db = db();
        let id = store(&db, &still_job("note.png"));
        let (meta, stored) = reload(&db, id);
        let seed = video_seed(&meta, stored);
        let model = ui.global::<crate::JobEditModel>();
        let mut now = seed.controls.clone();

        now.compute_index = 1;
        publish_notes(&ui, &seed, &now, RemoteAvailability::NONE, 3);
        assert_eq!(model.get_remote_note(), remote_note(1, false));
        assert!(!model.get_remote_configured());

        publish_notes(&ui, &seed, &now, RemoteAvailability::configured_only(), 3);
        assert_eq!(model.get_remote_note(), "");
        assert!(model.get_remote_configured());

        now.compute_index = 0;
        publish_notes(&ui, &seed, &now, RemoteAvailability::NONE, 3);
        assert_eq!(model.get_remote_note(), SET_UP_COORDINATOR);
    });
}

#[test]
fn the_dialog_hands_the_step_text_to_rust_and_back() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = crate::MainWindow::new().expect("the window is built");
        let db = db();
        let id = store(&db, &video_job("clip.mp4"));
        let (meta, job) = reload(&db, id);
        let seed = video_seed(&meta, job);

        let model = ui.global::<crate::JobEditModel>();
        model.set_step_text("0.3".into());
        write_controls(&ui, &seed.controls);
        let back = read_controls(&ui);
        assert_eq!(seed.controls.step_text, "2");
        assert_eq!(model.get_step_text(), "2");
        assert_eq!(back.step_text, "2");

        model.set_step_text(" 0,5 ".into());
        assert_eq!(read_controls(&ui).step_text, " 0,5 ");
    });
}

#[test]
fn edit_render_job_uses_the_switch_of_the_job() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = crate::MainWindow::new().expect("the window is built");
        let db = db();
        ui.global::<crate::SettingsModel>()
            .set_contribute_to_final_picture(true);

        for (output, stored_switch) in [("off.png", false), ("on.png", true)] {
            let mut job = still_job(output);
            job.compute.contribute_local = stored_switch;
            let id = store(&db, &job);
            let (meta, stored) = reload(&db, id);
            // The helper makes the seed of any job.
            let seed = video_seed(&meta, stored);

            let model = ui.global::<crate::JobEditModel>();
            model.set_contribute_local(!stored_switch);
            super::seed::publish_static(&ui, &seed);

            assert_eq!(model.get_contribute_local(), stored_switch, "{output}");
        }
    });
}
