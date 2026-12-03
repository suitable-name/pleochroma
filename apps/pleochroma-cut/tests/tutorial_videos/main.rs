//! Tutorial video harness for `pleochroma-cut` (custom `main`, `harness = false`): plays every
//! built-in tutorial in the real application and records it as a video.
//!
//! It drives the real `MainWindow` with all its Rust wiring on Slint's testing backend with the
//! software renderer, inside a throw-away profile (the same isolation as the `ui_harness` and
//! `ui_screens` targets), starts each tutorial from the tutorial browser and finishes it step by
//! step the way a learner would. A drawn mouse cursor glides to what each step is about, a ripple
//! shows the click, long background work (solves, renders) is sped up or cut. One scenario is one
//! tutorial (`video:<tutorial-id>`); the app is relaunched fresh for each.
//!
//! Run (ffmpeg must be on `PATH`, or named by `UIPROBE_FFMPEG`; debug mode needs no ffmpeg):
//!
//! ```text
//! cargo tutorial-videos
//! cargo tutorial-videos -- welcome worked   (only tutorials whose id contains one of these)
//! PLEOCHROMA_HARNESS_LIBRARY=C:\path\to\facet_diagrams.sqlite cargo tutorial-videos
//! cargo tutorial-videos --features gpu      (faster live renders)
//! ```
//!
//! Arguments that do not start with `-` select tutorials by id substring (the harness filters
//! scenarios by name). The run needs Slint debug info (the alias's environment sets it).
//!
//! Environment variables:
//!
//! - `PLEOCHROMA_VIDEOS_OUT`: the output folder (default `<manifest>/../../videos`, resolved
//!   before the profile moves the working directory).
//! - `PLEOCHROMA_VIDEOS_4K`: keep the 3840 x 2160 capture instead of encoding 1920 x 1080.
//! - `PLEOCHROMA_VIDEOS_FPS`: the frame rate, 24 to 60 (default 30).
//! - `PLEOCHROMA_VIDEOS_ALLOW_INJECT`: rejected; recordings require visible user input.
//! - `PLEOCHROMA_VIDEOS_DEBUG`: debug mode. No video is recorded (no recorder, no ffmpeg); each
//!   step writes before/after screenshots and a step log to `<out>/debug/<id>/` (see
//!   `DEBUG_MODE.md`).
//! - `PLEOCHROMA_HARNESS_LIBRARY`: a `facet_diagrams.sqlite` to copy into the profile (it is
//!   never opened itself). Without it a small fixture library is used.
//! - `PLEOCHROMA_VIDEOS_REMOTE`: a `settings.toml` (the owner's own) whose `[settings.remote]`
//!   the live renders use next to this computer (Live Compute on Local + Remote), under the
//!   neutral label "Render Server"; the owner's label and the remote's host join the private
//!   words. A remote that does not accept a connection within three seconds is not used and the
//!   run stays local. The Render Jobs lessons (`output-render-jobs`, `output-render-jobs-queue`)
//!   show where a job renders and always stay local.
//! - `PLEOCHROMA_VIDEOS_SERIES`: makes the design videos instead of the tutorial videos (see
//!   "Design videos" below). Its value is the table of episodes, or `1` for the workspace's
//!   `designs/series.toml`.
//! - `UIPROBE_JOBS=serial`: one tutorial at a time; `UIPROBE_FFMPEG`: the ffmpeg executable.
//!
//! Per tutorial, in its browser section's folder `<ss>-<section>/` (for example
//! `05-solving-and-checking/`): `<nn>-<id>.mp4` (1920 x 1080 and 30 fps by default, H.264),
//! `<nn>-<id>.srt` (one cue group per step) and `<nn>-<id>.chapters.txt` (a `YouTube` chapter
//! list), where `<ss>` is the section's place and `<nn>` the tutorial's place in the browser
//! order, so the folders and files sorted by name are the upload order; `playlist.md` (at the top
//! of the output folder)
//! lists number, section, title and file. Each is announced as
//! `tutorial-videos: wrote videos/<ss>-<section>/<nn>-<id>.mp4 (<mm:ss>, <n> frames)`. A tutorial
//! whose run hits a step the recorder cannot show, a skipped step, a timeout, a panic, an error
//! toast or private text leaves the previous video untouched and reports a finding `video` in
//! `target/tutorial-videos/report.md`. Privacy-checked failure screenshots are saved under the
//! output folder's `failures` directory when the app is open. The video is written as
//! `<nn>-<id>.mp4.part` and renamed when it is complete.
//!
//! Privacy: no frame may show a path with the user's name; every step's visible labels, values
//! and placeholders are scanned for the user's name and for profile path fragments, and a hit
//! abandons the video.
//!
//! Look: the software renderer draws with the system fonts and draws no window frame, so a video
//! shows the window content only. The window is 1920 x 1080 logical pixels at scale 2.0.
//!
//! # Design videos
//!
//! With `PLEOCHROMA_VIDEOS_SERIES` set, the run films the vertical design videos: one scenario
//! per episode of the table (`series:<slug>`, `series_table`), each the app's own "Build this
//! design" lesson for one design file, carried out by the same filmed routes as a tutorial.
//!
//! ```text
//! cargo tutorial-series                                          (every episode)
//! cargo tutorial-series "Pentalume Sapphire"                     (by title or design file)
//! cargo tutorial-series pentalume                                (slugs that contain this)
//! PLEOCHROMA_VIDEOS_SERIES=1 cargo tutorial-videos -- pentalume  (the same without the alias)
//! PLEOCHROMA_VIDEOS_SERIES=my/table.toml cargo tutorial-videos   (another table)
//! ```
//!
//! `cargo tutorial-series` is `cargo tutorial-videos -- --series`: the argument `--series`
//! stands for `PLEOCHROMA_VIDEOS_SERIES=1`. An argument that names an episode by its title or its
//! design file's name, without case and punctuation (`"Pentalume Sapphire"`,
//! `pentalume_sapphire`), joins the episode's scenario name, so it selects the episode like a
//! part of its slug does. The alias ends after `--`, so everything written after it goes to the
//! harness: a cargo option such as `--features gpu` needs the long form.
//!
//! The application is not laid out for a vertical window: it is filmed in the same 1920 x 1080
//! window, and the vertical video (1080 x 1920) is that picture seen through a canvas whose
//! camera shows the whole window, follows the cursor, comes closer while text is typed and shows
//! the stone after every tier (`series_plan`). The lesson's text is not read out; each step's
//! caption stands in a bar on the canvas. Per episode, in `<out>/series/`: `<slug>.mp4` (the
//! vertical video), `<slug>.landscape.mp4` (the recording it is rendered from, at the capture's
//! size) and the files of the second ffmpeg pass (`series_render`). The captions need an ffmpeg
//! with the `ass` filter (libass); without it the video has none and the run says so. Debug
//! mode works as for a tutorial and films nothing.

mod compare_capture;
mod config;
mod crystal_axis_targets;
mod debug_driver;
mod debug_images;
mod debug_log;
mod debug_model;
mod debug_overlays;
mod debug_rec;
mod director;
mod event_extras;
mod failure_capture;
mod jobs_targets;
mod numbering;
mod pacing;
mod perform_actions;
mod perform_inputs;
mod perform_routes;
mod popup_geometry;
mod routes;
mod script_lookup;
mod scripts;
mod section_folders;
mod series;
mod series_captions;
mod series_plan;
mod series_render;
mod series_table;
mod series_track;
mod stage;
mod startup;
#[path = "../ui_harness/support/mod.rs"]
mod support;
mod targets;

use config::Config;
use pleochroma_editor::guide::GuideCatalog;
use std::{cell::RefCell, process::ExitCode, rc::Rc};
use support::{Ctx, HarnessApp, profile::print_shutdown_summary};
use uiprobe::{
    Harness, Jobs,
    backend::Renderer,
    profile::Profile as HarnessProfile,
    report::{Finding, Format},
    take_panics,
};

/// The app, shared by the scenario closures and the teardown (one UI thread).
type SharedApp = Rc<RefCell<HarnessApp>>;

fn main() -> ExitCode {
    // The app's stone estimator, so the harness renders what the app renders (every process,
    // the parent and each worker, runs this `main`).
    pleochroma::optics::raytracer::set_default_estimator(
        pleochroma::optics::raytracer::Estimator::APP_DEFAULT,
    );
    // Read before the profile moves the working directory and redirects the user variables.
    let config = Rc::new(Config::from_env());
    if let Some(note) = &config.remote_note {
        println!("tutorial-videos: {note}");
    }
    let jobs: Vec<Job> = match &config.series {
        // The design videos take the place of the tutorials for this run.
        Some(Ok(episodes)) => episodes.iter().cloned().map(Job::Design).collect(),
        Some(Err(reason)) => {
            eprintln!("tutorial-videos: the design videos: {reason}");
            return ExitCode::FAILURE;
        }
        None => GuideCatalog::new()
            .all()
            .iter()
            .map(|guide| Job::Tutorial(guide.id.clone()))
            .collect(),
    };
    if !config.debug
        && config.series.is_none()
        && let Err(error) = numbering::write_playlist(&config.out_dir)
    {
        eprintln!("tutorial-videos: playlist.md not written: {error}");
    }
    let harness = Harness::new()
        .profile(
            HarnessProfile::isolated()
                .name_prefix("pleochroma-tutorial-videos")
                .guard_paths(|| {
                    vec![
                        pleochroma_cut::harness_support::settings_path(),
                        pleochroma_cut::harness_support::database_path(),
                    ]
                }),
        )
        .renderer(Renderer::Software)
        // Worker processes while cores are idle (each its own profile); the tutorials are
        // independent. `UIPROBE_JOBS=serial` runs them one after another.
        .jobs(Jobs::Auto)
        .report_dir(uiprobe::target_dir!().join("tutorial-videos"))
        .formats([Format::Markdown]);

    // The arguments the harness selects scenarios by (a part of the name, letter for letter).
    // Every worker process gets the same ones, so it names the scenarios the same way.
    let wanted: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|argument| argument.to_string_lossy().into_owned())
        .filter(|argument| !argument.starts_with('-'))
        .collect();
    let app: SharedApp = Rc::new(RefCell::new(HarnessApp::empty()));
    let mut harness = harness;
    for job in jobs {
        let name = job.name(&wanted);
        harness = register(harness, &app, &config, name, job);
    }
    let teardown_app = Rc::clone(&app);
    harness
        .teardown(move || {
            teardown_app.borrow_mut().shutdown();
            print_shutdown_summary();
        })
        .run()
}

/// What one scenario films.
enum Job {
    /// A built-in tutorial, by its id.
    Tutorial(String),
    /// A design video.
    Design(series::Episode),
}

impl Job {
    /// The scenario's name: what the arguments after `--` select by. A design video's name also
    /// holds the argument that names it by its title or design file (`"Pentalume Sapphire"`),
    /// see `series_table::scenario_name_for`.
    fn name(&self, wanted: &[String]) -> String {
        match self {
            Self::Tutorial(id) => format!("video:{id}"),
            Self::Design(episode) => series_table::scenario_name_for(
                &episode.slug,
                &[episode.title.as_str(), episode.design_name.as_str()],
                wanted,
            ),
        }
    }

    /// What the report, the debug log and the failure pictures file the scenario under.
    fn id(&self) -> &str {
        match self {
            Self::Tutorial(id) => id,
            Self::Design(episode) => &episode.id,
        }
    }

    /// Films it.
    fn film(&self, ctx: &mut Ctx<'_>, config: &Config) -> Result<(), String> {
        match self {
            Self::Tutorial(id) => director::film(ctx, config, id),
            Self::Design(episode) => director::episode::film_episode(ctx, config, episode),
        }
    }
}

/// Registers one tutorial or one design video as the scenario `name`.
fn register(
    harness: Harness,
    app: &SharedApp,
    config: &Rc<Config>,
    name: String,
    job: Job,
) -> Harness {
    let app = Rc::clone(app);
    let config = Rc::clone(config);
    harness.scenario(name, move |cx| {
        let id = job.id();
        let mut guard = app.borrow_mut();
        let _ = take_panics();
        // The toast readers serve the crate's own end-of-scenario `check_health`.
        let reader = Rc::clone(&app);
        cx.on_error_notice("MainWindow", move || {
            reader.try_borrow().ok().and_then(|a| a.error_notice())
        });
        let clearer = Rc::clone(&app);
        cx.clear_notice_with(move || {
            if let Ok(a) = clearer.try_borrow() {
                a.clear_notice();
            }
        });
        let (report, profile) = cx.parts();
        let mut ctx = Ctx {
            app: &mut guard,
            profile,
            report,
            seed: config.seed_for(id),
        };
        let outcome = job.film(&mut ctx, &config);
        // A refused configuration or failed launch can return before a window exists.
        // Keep that original finding instead of panicking while collecting diagnostics.
        if ctx.app.is_open() {
            if outcome.is_err()
                && let Err(reason) = failure_capture::save_failure(ctx.app.ui(), &config, id)
            {
                eprintln!("tutorial-videos: {id}: {reason}");
            }
            ctx.check_health(id);
        }
        if config.debug {
            debug_log::finish(
                ctx.app.is_open().then(|| ctx.app.ui()),
                &config,
                id,
                &outcome,
            );
        }
        guard.clear_notice();
        outcome.map_err(|reason| {
            reason.strip_prefix("video-stage: ").map_or_else(
                || Finding::simple("video", format!("{id}: {reason}")),
                |detail| Finding::simple("video-stage", format!("{id}: {detail}")),
            )
        })
    })
}
