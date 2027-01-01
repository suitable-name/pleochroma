//! "Add to Queue" in the tilt video section: the same request the direct "Start Video
//! Export" builds, frozen as a render job instead of started.
//!
//! `gui::tilt::video_export::prepare_queued_video` resolves the export folder and the
//! finished stone and builds the request without creating or starting anything. A worker then
//! claims the output folder for the frozen job, publishes the queue row, and gives the folder
//! back when the row cannot be stored.

use super::{
    controller::{JobController, unix_now, with_controller},
    job_summary::job_summary,
    wiring::Deps,
};
use crate::{
    MainWindow, TiltVideoExportModel,
    gui::{
        background::{Lost, run_in_background, settled},
        messages::MessageKind,
        render::render_export::wiring::design_naming,
        tilt::video_export::{self, ownership::VideoFolder, run::VideoExportRequest},
        tutorial_events::raise,
        vault_desk::{self, Vault},
    },
};
use pleochroma::color::metrics::PROFILE_AZIMUTHS_DEG;
use pleochroma_editor::guide::viewing_events::RENDER_JOB_ADDED;
use pleochroma_render_jobs::{RenderJobFile, codec, job::DesignInfo, paths::path_text};
use pleochroma_vault::{
    db::sqlite::Database,
    model::render_job::{NewRenderJob, RenderJobKind},
};
use slint::ComponentHandle;
use std::{
    cell::Cell,
    path::{Path, PathBuf},
    rc::Rc,
};

/// What a tilt video job's detail line says about the sweep and the picture.
#[derive(Debug, Clone, PartialEq)]
pub struct VideoFacts {
    pub start_deg: f64,
    pub end_deg: f64,
    pub step_deg: f64,
    pub frames: usize,
    pub fps: u32,
    pub width: u32,
    pub height: u32,
    pub samples: u32,
    /// The material's name.
    pub material: String,
}

/// The name a tilt video job has in the list: `Design · tilt video · axis 45°`.
pub fn video_label(design: &str, axes_deg: &[f32]) -> String {
    let angles: Vec<String> = axes_deg
        .iter()
        .map(|deg| format!("{deg:.0}\u{b0}"))
        .collect();
    let word = if angles.len() > 1 { "axes" } else { "axis" };
    format!(
        "{design} \u{b7} tilt video \u{b7} {word} {}",
        angles.join(" + ")
    )
}

/// An angle in the shortest form: `-90`, `0.5`.
fn degrees(value: f64) -> String {
    let text = format!("{value:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// The detail line of a tilt video job:
/// `Sapphire · -90° to 90° in 1° steps · 181 frames · 30 fps · 1280 × 720 · 256 samples`.
pub fn video_summary(facts: &VideoFacts) -> String {
    format!(
        "{} \u{b7} {}\u{b0} to {}\u{b0} in {}\u{b0} steps \u{b7} {} frames \u{b7} {} fps \u{b7} {} \u{d7} {} \u{b7} {} samples",
        facts.material,
        degrees(facts.start_deg),
        degrees(facts.end_deg),
        degrees(facts.step_deg),
        facts.frames,
        facts.fps,
        facts.width,
        facts.height,
        facts.samples,
    )
}

fn refuse(ui: &MainWindow, message: &str) {
    let model = ui.global::<TiltVideoExportModel>();
    model.set_has_error(true);
    model.set_status_message(message.into());
}

/// Writes a line that is no error into the section's status line.
fn say(ui: &MainWindow, message: &str) {
    let model = ui.global::<TiltVideoExportModel>();
    model.set_has_error(false);
    model.set_status_message(message.into());
}

/// What the window knows about the names of a video job.
struct VideoNames {
    label: String,
    design: DesignInfo,
    video_name: String,
}

/// While this lives, a video job is being added; dropping it lets the next click through.
struct Adding(Rc<Cell<bool>>);

impl Adding {
    /// `None`: an add is under way.
    fn begin(flag: &Rc<Cell<bool>>) -> Option<Self> {
        (!flag.replace(true)).then(|| Self(Rc::clone(flag)))
    }
}

impl Drop for Adding {
    fn drop(&mut self) {
        self.0.set(false);
    }
}

/// "Add to Queue" for the tilt video of `axis_index`.
pub(super) fn add_tilt_video_job(ui: &MainWindow, deps: &Deps, axis_index: i32) {
    let Some(adding) = Adding::begin(&deps.adding_video) else {
        say(ui, "The job is still being added.");
        return;
    };
    let render_ctx = deps.render_ctx.clone();
    let settings_store = deps.settings_store.clone();
    let deps = deps.clone();
    video_export::prepare_queued_video(
        ui,
        &render_ctx,
        &settings_store,
        axis_index,
        move |ui, prepared| match prepared {
            // The person closed the folder picker.
            Ok(None) => say(ui, "Nothing was added."),
            Ok(Some(request)) => queue_request(ui, &deps, request, adding),
            Err(message) => refuse(ui, &message),
        },
    );
}

/// Takes from the window what only it knows, then stores `request` as a job on a worker.
fn queue_request(ui: &MainWindow, deps: &Deps, request: VideoExportRequest, adding: Adding) {
    let design = design_naming(ui, &deps.render_ctx);
    let axes_deg: Vec<f32> = request
        .axes
        .iter()
        .map(|&index| PROFILE_AZIMUTHS_DEG.get(index).copied().unwrap_or(0.0))
        .collect();
    let names = VideoNames {
        label: video_label(&design.title, &axes_deg),
        design: DesignInfo {
            title: design.title,
            designer: design.designer,
            shape: design.shape,
            ri: design.ri,
            material: request.scene.material.name.clone(),
        },
        video_name: request.out_name.clone(),
    };
    let now = unix_now();
    let vault = vault_desk::vault();
    run_in_background(
        "render-job-add-video",
        ui,
        move || {
            vault.map_or_else(
                || Err("The library is not open.".to_owned()),
                |vault| store_video_job(&vault, &request, names, now),
            )
        },
        move |ui, answer| {
            land_video(ui, answer);
            drop(adding);
        },
    );
}

/// Freezes `request`, claims its frame folder and adds the job to the queue; the folder goes
/// again when the job cannot be stored. On a worker only.
fn store_video_job(
    vault: &Vault,
    request: &VideoExportRequest,
    names: VideoNames,
    now: i64,
) -> Result<i64, String> {
    let taken: Vec<PathBuf> = vault
        .read(Database::render_job_output_paths)
        .map_err(|error| format!("The render job list could not be read: {error}"))?
        .into_iter()
        .map(PathBuf::from)
        .collect();
    let VideoNames {
        label,
        design,
        video_name,
    } = names;
    let job = super::convert::build_video_job(request, label, design, video_name, now)?;
    let folder = VideoFolder::acquire_unique(&request.out_dir, &job.token, &taken)
        .map_err(|error| format!("The video folder could not be claimed: {error}"))?;
    let root = folder.root().to_path_buf();
    // The folder's lock is held until the row exists.
    let stored = insert_video(vault, job, &root, now);
    if stored.is_err()
        && let Err(error) = folder.release_unused()
    {
        tracing::warn!(
            "Could not remove the video folder {}: {error}",
            root.display()
        );
    }
    stored
}

/// Adds `job`, which renders into `root`, to the end of the queue.
fn insert_video(
    vault: &Vault,
    mut job: RenderJobFile,
    root: &Path,
    now: i64,
) -> Result<i64, String> {
    job.output = path_text(root)?;
    let text = codec::to_text(&job).map_err(|error| error.to_string())?;
    let summary = job_summary(&job);
    // A zoned stone's zones are part of the job text, so the one write queues it whole.
    vault
        .write(|db| {
            db.add_render_job(
                &NewRenderJob {
                    kind: RenderJobKind::TiltVideo,
                    label: &job.label,
                    summary: &summary,
                    frames_total: job.frames_total(),
                    output_path: &job.output,
                    snapshot_version: job.format,
                    snapshot: &text,
                },
                now,
            )
        })
        .map_err(|error| format!("The job could not be saved: {error}"))
}

/// Shows how adding a video job ended.
fn land_video(ui: &MainWindow, answer: Result<Result<i64, String>, Lost>) {
    match settled(answer, "The job could not be saved") {
        Ok(_) => {
            with_controller(JobController::refresh);
            announce_added(ui);
        }
        Err(message) => refuse(ui, &message),
    }
}

/// Tells the person a render job was queued, through the dialog's status line and a toast.
fn announce_added(ui: &MainWindow) {
    let message = "Added 1 render job to the queue. Start it from File > Render Jobs...";
    say(ui, message);
    crate::gui::show_toast(ui, message, MessageKind::Info);
    raise(ui, RENDER_JOB_ADDED);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        bridge::{export_thread::SceneSnapshot, render_thread::RenderContext},
        gui::{render_jobs::tests_freeze::video_request, window_local},
        harness_support::refuse_next_thread,
        settings::{SettingsFile, SettingsPersister},
    };
    use pleochroma_cut_ui_units::on_ui_thread;
    use pleochroma_render_jobs::paths::FRAME_MARKER_FILE;
    use std::{
        fs,
        sync::{Arc, Mutex},
    };

    fn request(out_dir: &Path) -> VideoExportRequest {
        let scene =
            SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("the scene");
        video_request(scene, vec![0], out_dir.to_path_buf())
    }

    fn names() -> VideoNames {
        VideoNames {
            label: "Gem \u{b7} tilt video".to_owned(),
            design: DesignInfo::default(),
            video_name: "clip".to_owned(),
        }
    }

    fn deps(dir: &Path) -> Deps {
        Deps {
            render_ctx: Arc::new(Mutex::new(RenderContext::default())),
            settings_store: Arc::new(SettingsPersister::spawn(
                dir.join("settings.json"),
                SettingsFile::default(),
            )),
            mesh_bounding_radius: Arc::new(Mutex::new(1.0)),
            adding_video: Rc::default(),
        }
    }

    fn entries(dir: &Path) -> usize {
        fs::read_dir(dir).expect("the folder").count()
    }

    #[test]
    fn a_video_that_cannot_be_stored_leaves_no_folder() {
        let library_dir = tempfile::tempdir().expect("temp dir");
        let file = library_dir.path().join("queue.sqlite");
        let library = Database::new(file.to_str()).expect("vault");
        let library = Arc::new(Mutex::new(library));
        let vault = Vault::for_test(library, file.to_str().map(str::to_owned));
        let other = rusqlite::Connection::open(&file).expect("connection");
        other
            .execute_batch(
                "CREATE TRIGGER refuse BEFORE INSERT ON render_jobs \
                 BEGIN SELECT RAISE(ABORT, 'refused'); END;",
            )
            .expect("trigger");
        let dir = tempfile::tempdir().expect("temp dir");
        let clip = dir.path().join("clip");
        let wanted = request(&clip);

        for _ in 0..2 {
            let refused = store_video_job(&vault, &wanted, names(), 7).expect_err("refused");
            assert!(
                refused.starts_with("The job could not be saved: "),
                "{refused}"
            );
            assert_eq!(entries(dir.path()), 0);
        }

        other.execute_batch("DROP TRIGGER refuse").expect("drop");
        let id = store_video_job(&vault, &wanted, names(), 7).expect("added");
        assert!(clip.join(FRAME_MARKER_FILE).is_file());
        let row = vault
            .read(|db| db.get_render_job(id))
            .expect("read")
            .expect("row");
        assert_eq!(Path::new(&row.meta.output_path), clip);
        assert_eq!(row.meta.label, names().label);
        assert_eq!(
            row.meta.summary,
            video_summary(&VideoFacts {
                start_deg: wanted.start_deg,
                end_deg: wanted.end_deg,
                step_deg: wanted.step_deg,
                frames: wanted.total_frames,
                fps: wanted.fps,
                width: wanted.width,
                height: wanted.height,
                samples: wanted.samples_per_pixel,
                material: wanted.scene.material.name.clone(),
            })
        );
        let stored = codec::from_text(&row.snapshot).expect("decode");
        assert_eq!(row.meta.summary, job_summary(&stored));

        let second = store_video_job(&vault, &wanted, names(), 7).expect("added");
        let row = vault
            .read(|db| db.get_render_job(second))
            .expect("read")
            .expect("row");
        assert_eq!(
            Path::new(&row.meta.output_path),
            dir.path().join("clip (2)")
        );
        let stored = codec::from_text(&row.snapshot).expect("decode");
        assert_eq!(row.meta.summary, job_summary(&stored));

        let file_in_the_way = dir.path().join("file");
        fs::write(&file_in_the_way, b"x").expect("file");
        let below = request(&file_in_the_way.join("clip"));
        let refused = store_video_job(&vault, &below, names(), 7).expect_err("no folder");
        assert!(
            refused.starts_with("The video folder could not be claimed: "),
            "{refused}"
        );
        let listed = vault.read(Database::list_render_jobs).expect("list");
        assert_eq!(listed.len(), 2);
    }

    #[test]
    fn the_video_dialog_says_whether_the_job_was_added() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let said = || {
                let model = ui.global::<TiltVideoExportModel>();
                (
                    model.get_status_message().to_string(),
                    model.get_has_error(),
                )
            };
            land_video(&ui, Ok(Ok(4)));
            let added = "Added 1 render job to the queue. Start it from File > Render Jobs...";
            assert_eq!(said(), (added.to_owned(), false));
            land_video(&ui, Ok(Err("The job could not be saved: x".to_owned())));
            assert_eq!(said(), ("The job could not be saved: x".to_owned(), true));
            land_video(&ui, Err(Lost::Panicked));
            let lost = "The job could not be saved: the work stopped because of an internal error.";
            assert_eq!(said(), (lost.to_owned(), true));

            let dir = tempfile::tempdir().expect("temp dir");
            let deps = deps(dir.path());
            let held = Adding::begin(&deps.adding_video).expect("free");
            add_tilt_video_job(&ui, &deps, 0);
            assert_eq!(said(), ("The job is still being added.".to_owned(), false));
            drop(held);
            window_local::release_all();
        });
    }

    #[test]
    fn a_refused_video_add_leaves_no_folder() {
        on_ui_thread(|| {
            let dir = tempfile::tempdir().expect("temp dir");
            let out = tempfile::tempdir().expect("temp dir");
            let db = Arc::new(Mutex::new(
                Database::new(Some(":memory:")).expect("in-memory vault"),
            ));
            vault_desk::install(&db);
            let ui = MainWindow::new().expect("the window is built");
            let deps = deps(dir.path());
            let adding = Adding::begin(&deps.adding_video).expect("free");
            let fault = refuse_next_thread("render-job-add-video");
            queue_request(&ui, &deps, request(&out.path().join("clip")), adding);
            assert!(fault.reached());
            assert_eq!(entries(out.path()), 0);
            let queued = db.lock().expect("library").list_render_jobs().expect("list");
            assert_eq!(queued.len(), 0);
            window_local::release_all();
        });
    }

    #[test]
    fn one_video_add_at_a_time_and_every_ending_lets_go() {
        let flag: Rc<Cell<bool>> = Rc::default();
        let first = Adding::begin(&flag);
        assert!(first.is_some() && flag.get());
        let second = Adding::begin(&flag);
        assert!(second.is_none() && flag.get());
        drop(first);
        assert!(!flag.get());
        let third = Adding::begin(&flag);
        assert!(third.is_some() && flag.get());
        drop(third);
        assert!(!flag.get());
    }
}
