//! Delete and Clear Finished give back the empty frame folders of the videos that go.

use super::super::{
    commands::{UnusedFolder, apply_command, delete_finished, release_folders},
    ownership_tests::{queue, row, vaults},
};
use super::{JobController, said};
use crate::{
    MainWindow,
    bridge::{export_thread::SceneSnapshot, render_thread::RenderContext},
    gui::{
        messages::MessageKind,
        render_jobs::{convert, tests_freeze::video_request},
        tilt::video_export::ownership::VideoFolder,
        window_local::release_all,
    },
    harness_support::refuse_next_thread,
    settings::{SettingsFile, SettingsPersister},
};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_render_jobs::{codec, job::DesignInfo, paths::FRAME_MARKER_FILE, state::JobCommand};
use pleochroma_vault::{
    db::sqlite::{Database, RenderJobState},
    model::render_job::{NewRenderJob, RenderJobKind},
};
use slint::ComponentHandle as _;
use std::{
    path::Path,
    sync::{Arc, Mutex},
};

/// Adds a video row with `snapshot` that renders into `output`.
fn video_row(db: &Database, output: &str, version: u32, snapshot: &str) -> i64 {
    db.add_render_job(
        &NewRenderJob {
            kind: RenderJobKind::TiltVideo,
            label: "video",
            summary: "test",
            frames_total: 3,
            output_path: output,
            snapshot_version: version,
            snapshot,
        },
        1,
    )
    .expect("add job")
}

/// A queued tilt video with its claimed folder `name`, and what a Delete of it names.
fn queued_video(db: &Database, dir: &Path, name: &str) -> (i64, UnusedFolder) {
    let scene = SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("scene");
    let root = dir.join(name);
    let job = convert::build_video_job(
        &video_request(scene, vec![0], root.clone()),
        name.to_owned(),
        DesignInfo::default(),
        name.to_owned(),
        1,
    )
    .expect("job");
    drop(VideoFolder::acquire(&root, &job.token).expect("folder"));
    let text = codec::to_text(&job).expect("encode job");
    let id = video_row(db, &job.output, job.format, &text);
    let folder = UnusedFolder {
        root,
        token: job.token,
    };
    (id, folder)
}

fn command(db: &Database, id: i64, command: JobCommand) -> Vec<UnusedFolder> {
    let meta = row(db, id).meta;
    apply_command(db, &meta, command, 9)
        .expect("command")
        .folders
}

fn cancel(db: &Database, id: i64) {
    db.set_render_job_state(id, RenderJobState::Cancelled, None, 2)
        .expect("state");
}

#[test]
fn deleting_a_video_job_takes_its_empty_folder_along() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (a, b) = vaults(dir.path());
    let (first_id, first) = queued_video(&b, dir.path(), "first");
    let (second_id, second) = queued_video(&b, dir.path(), "second");
    std::fs::write(second.root.join("frame_0000.png"), b"frame").expect("frame");
    let mut folders = Vec::new();
    for (id, expected) in [(first_id, &first), (second_id, &second)] {
        let named = command(&b, id, JobCommand::Delete);
        assert_eq!(named, std::slice::from_ref(expected));
        folders.extend(named);
    }
    release_folders(&folders);
    assert!(!first.root.exists());
    assert!(second.root.join("frame_0000.png").is_file());
    assert!(second.root.join(FRAME_MARKER_FILE).is_file());

    let (third_id, third) = queued_video(&b, dir.path(), "third");
    let (fourth_id, fourth) = queued_video(&b, dir.path(), "fourth");
    let still = queue(&b, "still");
    let (held_id, held) = queued_video(&b, dir.path(), "held");
    for id in [third_id, fourth_id, still, held_id] {
        cancel(&b, id);
    }
    let claim = b.claim_render_job(held_id).expect("claim").expect("owner");
    let metas = b.list_render_jobs().expect("list");
    let named = {
        let library = a.db.lock().expect("library");
        delete_finished(&library, &metas).expect("cleared")
    };
    assert_eq!(named, [third.clone(), fourth.clone()]);
    release_folders(&named);
    assert!(!third.root.exists() && !fourth.root.exists());
    assert!(held.root.is_dir());
    drop(claim);

    let broken = video_row(&b, "nowhere", 1, "not a job");
    let none = [] as [UnusedFolder; 0];
    assert_eq!(command(&b, broken, JobCommand::Delete), none);
    assert!(b.get_render_job(broken).expect("read").is_none());
    let (paused, _) = queued_video(&b, dir.path(), "paused");
    assert_eq!(command(&b, paused, JobCommand::Pause), none);
}

#[test]
fn a_refused_clean_up_still_deletes_the_job() {
    on_ui_thread(|| {
        let dir = tempfile::tempdir().expect("temp dir");
        let db = Arc::new(Mutex::new(
            Database::new(Some(":memory:")).expect("in-memory vault"),
        ));
        let ui = MainWindow::new().expect("the window is built");
        let controller = JobController::new(
            ui.as_weak(),
            Arc::clone(&db),
            Arc::new(Mutex::new(RenderContext::default())),
            Arc::new(SettingsPersister::spawn(
                dir.path().join("settings.json"),
                SettingsFile::default(),
            )),
        );
        let library = db.lock().expect("library");
        let (id, folder) = queued_video(&library, dir.path(), "clip");
        let folders = command(&library, id, JobCommand::Delete);
        drop(library);
        assert_eq!(folders.len(), 1);

        let fault = refuse_next_thread("render-job-folders");
        controller.clean_up(folders);
        assert!(fault.reached());
        assert!(folder.root.is_dir());
        assert_eq!(said(&controller), [] as [(String, MessageKind); 0]);
        let gone = db.lock().expect("library").get_render_job(id).expect("read");
        assert!(gone.is_none());

        let second = refuse_next_thread("render-job-folders");
        controller.clean_up(Vec::new());
        assert!(second.withdraw(), "nothing is started for no folder");
        release_all();
    });
}
