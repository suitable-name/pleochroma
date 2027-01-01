//! Restart of a tilt video: the library is not held while the folder is prepared, and every end
//! is told.

use super::said;
use super::super::{
    JobController,
    commands::{restart_video, restart_with},
    desk::read_listing,
    ownership_tests::{external_edit, row, vaults},
};
use crate::{
    MainWindow, RenderJobsModel,
    bridge::render_thread::RenderContext,
    gui::{
        background::Lost,
        messages::MessageKind,
        render_jobs::{execute::restart_video_output, tests::video_job},
        tilt::video_export::ownership::VideoFolder,
        vault_desk::Vault,
        window_local,
    },
    harness_support::refuse_next_thread,
    settings::{SettingsFile, SettingsPersister},
};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_render_jobs::{codec, state::JobCommand::Restart};
use pleochroma_vault::{
    db::sqlite::{Database, RenderJobKind, RenderJobState},
    model::render_job::NewRenderJob,
};
use slint::{ComponentHandle, Model};
use std::{
    path::Path,
    sync::{Arc, Mutex},
};

/// A paused video job with one frame done and its folder on disk.
fn paused_video(db: &Database, dir: &Path) -> i64 {
    let job = video_job(dir, false);
    let id = db
        .add_render_job(
            &NewRenderJob {
                kind: RenderJobKind::TiltVideo,
                label: "clip",
                summary: "test",
                frames_total: 3,
                output_path: &job.output,
                snapshot_version: job.format,
                snapshot: &codec::to_text(&job).expect("encode"),
            },
            1,
        )
        .expect("add job");
    db.set_render_job_state(id, RenderJobState::Paused, None, 2)
        .expect("state");
    db.set_render_job_progress(id, RenderJobState::Paused, 1, 3)
        .expect("frame");
    drop(VideoFolder::acquire(Path::new(&job.output), &job.token).expect("folder"));
    id
}

/// A library with one paused video, and the second window's handle on it.
fn video_library(dir: &Path) -> (JobController, Database, i64, Vault) {
    let (a, b) = vaults(dir);
    let id = paused_video(&b, &dir.join("out"));
    let path = dir.join("queue.sqlite");
    let vault = Vault::for_test(Arc::clone(&a.db), path.to_str().map(str::to_owned));
    (a, b, id, vault)
}

#[test]
fn a_restart_does_not_hold_the_library_while_it_works_on_the_folder() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (a, b, id, vault) = video_library(dir.path());
    let meta = row(&b, id).meta;
    let (mut free, mut held) = (false, false);
    let answer = restart_with(&vault, &meta, 7, |token, path| {
        free = a.db.try_lock().is_ok();
        held = b.claim_render_job(id).expect("claim").is_none();
        restart_video_output(token, path)
    });
    assert_eq!(answer, Ok(()));
    assert!(free && held);
    let stored = row(&b, id).meta;
    assert_eq!(
        (stored.state, stored.frames_done),
        (RenderJobState::Queued, 0)
    );
    assert!(Path::new(&stored.output_path).join("frames-generation-1").is_dir());

    let dir = tempfile::tempdir().expect("temp dir");
    let (_a, b, id, vault) = video_library(dir.path());
    let meta = row(&b, id).meta;
    let claim = b.claim_render_job(id).expect("claim").expect("owner");
    assert_eq!(
        restart_video(&vault, &meta, 7),
        Err("Another window holds the render job".to_owned())
    );
    drop(claim);
    external_edit(&b, id, None, false);
    assert_eq!(
        restart_video(&vault, &meta, 7),
        Err("The render job changed before it could be restarted".to_owned())
    );
    b.delete_render_job(id).expect("delete");
    assert_eq!(restart_video(&vault, &meta, 7), Ok(()));

    let dir = tempfile::tempdir().expect("temp dir");
    let (_a, b, id, vault) = video_library(dir.path());
    let meta = row(&b, id).meta;
    std::fs::remove_dir_all(&meta.output_path).expect("remove");
    std::fs::write(&meta.output_path, b"file").expect("file");
    assert!(restart_video(&vault, &meta, 7).is_err());
    let stored = row(&b, id).meta;
    assert_eq!(
        (stored.state, stored.frames_done),
        (RenderJobState::Paused, 1)
    );

    let dir = tempfile::tempdir().expect("temp dir");
    let (_a, b, id, vault) = video_library(dir.path());
    let meta = row(&b, id).meta;
    let answer = restart_with(&vault, &meta, 7, |token, path| {
        external_edit(&b, id, None, false);
        restart_video_output(token, path)
    });
    assert_eq!(
        answer,
        Err("The render job changed before its queue state could be reset".to_owned())
    );
    assert_eq!(row(&b, id).meta.label, "second window");
}

#[test]
fn a_restart_says_how_it_ended_and_frees_its_row() {
    on_ui_thread(|| {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("queue.sqlite");
        let library = Database::new(path.to_str()).expect("vault");
        let id = paused_video(&library, &dir.path().join("out"));
        let ui = MainWindow::new().expect("the window is built");
        let controller = JobController::new(
            ui.as_weak(),
            Arc::new(Mutex::new(library)),
            Arc::new(Mutex::new(RenderContext::default())),
            Arc::new(SettingsPersister::spawn(
                dir.path().join("settings.json"),
                SettingsFile::default(),
            )),
        );
        let listing = {
            let db = controller.db.lock().expect("library");
            read_listing(&db, &controller.facts.borrow().known()).expect("listing")
        };
        controller.take_listing(listing);
        let progress = || {
            let rows = ui.global::<RenderJobsModel>().get_rows();
            rows.row_data(0).map(|row| row.progress_text.to_string())
        };
        let stored_state = || {
            let db = controller.db.lock().expect("library");
            row(&db, id).meta.state
        };

        let fault = refuse_next_thread("render-job-restart");
        controller.command(id, Restart);
        assert!(fault.reached());
        assert_eq!(progress().as_deref(), Some("Preparing the video folder"));
        controller.command(id, Restart);
        assert_eq!(said(&controller), [] as [(String, MessageKind); 0]);

        controller.land_restart(id, Err(Lost::NotStarted("no threads".into())));
        let told = said(&controller);
        assert_eq!(told.len(), 1);
        assert!(told[0].0.starts_with("The render job could not be restarted: "));
        assert_eq!(told[0].1, MessageKind::Error);
        assert_eq!(controller.under_way.borrow().words(id), "");
        assert_eq!(stored_state(), RenderJobState::Paused);

        controller.said.borrow_mut().clear();
        controller.under_way.borrow_mut().ask(id, Restart, "", false);
        controller.land_restart(id, Ok(Err("Another window holds the render job".into())));
        assert_eq!(
            said(&controller),
            [(
                "The render job could not be restarted: Another window holds the render job"
                    .to_owned(),
                MessageKind::Error
            )]
        );
        assert_eq!(stored_state(), RenderJobState::Paused);

        controller.said.borrow_mut().clear();
        controller.under_way.borrow_mut().ask(id, Restart, "", false);
        controller.land_restart(id, Ok(Ok(())));
        assert_eq!(said(&controller), [] as [(String, MessageKind); 0]);
        window_local::release_all();
    });
}
