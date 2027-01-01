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
//! ```
//!
//! The live renders use the graphics card when the target is built with the feature `gpu`.
//!
//! Arguments that do not start with `-` select tutorials by id substring (the harness filters
//! scenarios by name). The run needs Slint debug info, which `build.rs` adds for the feature
//! `ui-harness`.
//!
//! Environment variables:
//!
//! - `PLEOCHROMA_VIDEOS_OUT`: the output folder (default `<manifest>/../../videos`, resolved
//!   before the profile moves the working directory).
//! - `PLEOCHROMA_VIDEOS_4K`: keep the 3840 x 2160 capture instead of encoding 1920 x 1080.
//! - `PLEOCHROMA_VIDEOS_FPS`: the frame rate, 24 to 60 (default 30).
//! - `PLEOCHROMA_VIDEOS_ALLOW_INJECT`: rejected; recordings require visible user input.
//! - `PLEOCHROMA_VIDEOS_DEBUG`: debug mode. No video is recorded (no recorder, no ffmpeg); each
//!   step writes before/after screenshots and a step log to `<out>/debug/<id>-<run-id>/` (see
//!   `DEBUG_MODE.md`).
//! - `PLEOCHROMA_HARNESS_LIBRARY`: a `facet_diagrams.sqlite`; a snapshot is taken into the
//!   throw-away profile; the file itself is opened read-only for it and never written. Without
//!   it a small fixture library is used.
//! - `PLEOCHROMA_VIDEOS_REMOTE`: a `settings.toml` (the owner's own) whose `[settings.remote]`
//!   the live renders use next to this computer (Live Compute on Local + Remote), under the
//!   neutral label "Render Server"; the owner's label and the hosts of all saved addresses join
//!   the private words. A remote that does not accept a connection on any of them within three
//!   seconds is not used and the run stays local. The Render Jobs lessons (`output-render-jobs`, `output-render-jobs-queue`)
//!   show where a job renders and always stay local.
//! - `PLEOCHROMA_VIDEOS_SERIES`: makes the design videos instead of the tutorial videos (see
//!   "Design videos" below). Its value is the table of episodes, or `1` for the workspace's
//!   `designs/series.toml`.
//! - `UIPROBE_JOBS`: `serial` (the default) runs one tutorial at a time; `auto` or a number runs
//!   that many worker processes side by side where the machine has headroom. Each tutorial is a
//!   whole app whose path-traced steps use every core, so parallel workers starve each other's
//!   render waits. `UIPROBE_FFMPEG`: the ffmpeg executable.
//!
//! Per tutorial, in its browser section's folder `<ss>-<section>/` (for example
//! `05-solving-and-checking/`): `<nn>-<id>.mp4` (1920 x 1080 and 30 fps by default, H.264),
//! `<nn>-<id>.srt` (one cue group per step) and `<nn>-<id>.chapters.txt` (a `YouTube` chapter
//! list), where `<ss>` is the section's place and `<nn>` the tutorial's place in the browser
//! order, so the folders and files sorted by name are the upload order. At the start of a run
//! existing videos take today's numbers; an older copy of a video goes to `superseded/`, and
//! `playlist.md` (at the top of the output folder) says which videos are recorded, with their
//! number, section, title and file. Each is announced as
//! `tutorial-videos: wrote videos/<ss>-<section>/<nn>-<id>.mp4 (<mm:ss>, <n> frames)`. A tutorial
//! whose run hits a step the recorder cannot show, a skipped step, a timeout, a panic, an error
//! toast or private text leaves the previous video untouched and reports a finding `video` in
//! `target/tutorial-videos/report.md`. Privacy-checked failure screenshots are saved under the
//! output folder's `failures/<id>-<run-id>/` directory when the app is open. The video is written
//! under a hidden name in the same folder; video, captions and chapters take their names together
//! when all are complete. A finished video that cannot replace the old one, because a player holds
//! it open, stays as `<nn>-<id>.new.mp4`.
//!
//! Privacy: no frame may show a path with the user's name; while frames are written the visible
//! labels, values and placeholders are scanned for the user's name and for profile path
//! fragments, and a hit abandons the video.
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
//! PLEOCHROMA_VIDEOS_SERIES=1 cargo tutorial-videos -- pentalume  (the same films; the build has the features of its own alias)
//! PLEOCHROMA_VIDEOS_SERIES=my/table.toml cargo tutorial-videos   (another table)
//! cargo tutorial-videos -- --series-render pentalume   (the vertical video again, no filming)
//! ```
//!
//! `cargo tutorial-series` runs this target with the argument `--series`, which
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

mod attached;
mod compare_capture;
mod config;
mod debug_driver;
mod debug_images;
mod debug_log;
mod debug_overlays;
mod debug_rec;
mod director;
mod event_extras;
mod failure_capture;
mod notice_slot;
mod operator;
mod pacing;
mod perform_actions;
mod perform_inputs;
mod perform_routes;
mod popup_geometry;
mod recording_options;
mod routes;
mod script_lookup;
mod scripts;
mod series;
mod series_track;
mod settle_rules;
mod stage;
mod startup;
mod targets;
mod verification;

// The pure helpers every video target shares, under the paths the harness files use.
use pleochroma_cut::harness_kit as support;
use pleochroma_cut_test_support::{
    capture_files, debug_model, held_pointer, pixel_signature, series_captions,
    series_plan, series_render, series_table, video_frame, video_numbering,
};

use config::Config;
use pleochroma_cut_test_support::{
    capture_verification::Verification,
    video_files::renumber,
    video_numbering::{upload_order, write_playlist},
    video_run::unmatched,
};
use pleochroma_editor::guide::GuideCatalog;
use std::{
    cell::{Cell, RefCell},
    process::ExitCode,
    rc::Rc,
};
use support::{
    Ctx, HarnessApp, ScenarioEnd,
    privacy::{owner_homes, scrub_report},
    profile::print_shutdown_summary,
    run::{ScenarioSetup, run_scenario},
};
use uiprobe::{
    Harness, Jobs,
    backend::Renderer,
    profile::Profile as HarnessProfile,
    report::{Finding, Format},
};

/// The app, shared by the scenario closures and the teardown (one UI thread).
type SharedApp = Rc<RefCell<HarnessApp>>;

/// Points the GPU driver's pipeline cache at a folder shared by the workers of this run and by
/// later runs, as the app's `main` does for the installed app. Without it every worker process
/// compiles the Path-Traced megakernels from source before its first path-traced frame.
#[cfg(feature = "gpu")]
fn enable_gpu_pipeline_cache() {
    use pleochroma::renderer::gpu_driver::{pipeline_cache_folder, workaround_active};
    let dir = uiprobe::target_dir!()
        .join("gpu-pipeline-cache")
        .join(pipeline_cache_folder(workaround_active()));
    let _ = pleochroma::renderer::gpu::pipeline_cache::set_pipeline_cache_dir(dir);
}

fn main() -> ExitCode {
    if let Some(status) = verification::run_if_requested() {
        return status;
    }
    let homes = owner_homes();
    let report_dir = uiprobe::target_dir!().join("tutorial-videos");
    #[cfg(feature = "gpu")]
    enable_gpu_pipeline_cache();
    use_app_estimator();
    // Read before the profile moves the working directory and redirects the user variables.
    let config = match Config::from_env() {
        Ok(config) => Rc::new(config),
        Err(reason) => {
            eprintln!("tutorial-videos: {reason}");
            return ExitCode::FAILURE;
        }
    };
    if let Some(note) = &config.remote_note {
        println!("tutorial-videos: {note}");
    }
    let wanted = wanted_words();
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
    // A word nobody has is refused before anything is written, rendered or filmed.
    let names: Vec<String> = jobs.iter().map(|job| job.name(&wanted)).collect();
    let unknown = unmatched(&wanted, &names);
    if !unknown.is_empty() {
        report_unknown(&unknown, config.series.is_some());
        return ExitCode::FAILURE;
    }
    // Rendering again needs no window: the run ends before the harness is made.
    if config.series_render
        && let Some(Ok(episodes)) = &config.series
    {
        return series::render_again(&config, episodes, &wanted);
    }
    // Existing videos take today's numbers before the playlist names them. A worker process
    // does this too and finds nothing to move.
    let keeps_videos = !config.debug && config.series.is_none();
    if keeps_videos {
        match renumber(&config.out_dir, &upload_order()) {
            Ok(moved) => {
                for sentence in moved {
                    println!("tutorial-videos: {sentence}");
                }
            }
            Err(error) => {
                eprintln!("tutorial-videos: the videos cannot be read: {error}");
                return ExitCode::FAILURE;
            }
        }
        if let Err(error) = write_playlist(&config.out_dir) {
            eprintln!("tutorial-videos: playlist.md not written: {error}");
        }
    }
    let harness = Harness::new()
        .profile(video_profile())
        .renderer(Renderer::Software)
        // One tutorial at a time: each is a whole app, and a path-traced lesson uses every core
        // for its trace, so concurrent workers starve each other and stretch a step's render
        // past its wait. `UIPROBE_JOBS=<n>` or `auto` opts into parallel workers.
        .jobs(Jobs::Serial)
        .report_dir(report_dir.clone())
        .formats([Format::Markdown]);

    let app: SharedApp = Rc::new(RefCell::new(HarnessApp::empty()));
    let mut harness = harness;
    for job in jobs {
        let name = job.name(&wanted);
        harness = register(harness, &app, &config, name, job, None);
    }
    let status = harness
        .teardown(move || {
            let _clean = teardown_app(&app);
        })
        .run();
    if keeps_videos && let Err(error) = write_playlist(&config.out_dir) {
        eprintln!("tutorial-videos: playlist.md not written: {error}");
    }
    if let Err(why) = scrub_report(&report_dir, &homes) {
        eprintln!("tutorial-videos: could not clean the report: {why}");
        return ExitCode::FAILURE;
    }
    status
}

/// The app's stone estimator, shared by rehearsal and recording.
fn use_app_estimator() {
    pleochroma::optics::raytracer::set_default_estimator(
        pleochroma::optics::raytracer::Estimator::APP_DEFAULT,
    );
}

fn video_profile() -> HarnessProfile {
    HarnessProfile::isolated()
        .name_prefix("pleochroma-tutorial-videos")
        .guard_paths(|| {
            vec![
                pleochroma_cut::harness_support::settings_path(),
                pleochroma_cut::harness_support::database_path(),
            ]
        })
}

fn teardown_app(app: &SharedApp) -> bool {
    let problems = {
        let mut app = app.borrow_mut();
        app.shutdown();
        app.take_shutdown_problems()
    };
    for problem in &problems {
        eprintln!("tutorial-videos: shutdown problem: {problem}");
    }
    print_shutdown_summary();
    problems.is_empty()
}

/// The arguments the harness selects scenarios by (a part of the name, letter for letter).
/// Every worker process gets the same ones, so it names the scenarios the same way.
fn wanted_words() -> Vec<String> {
    std::env::args_os()
        .skip(1)
        .map(|argument| argument.to_string_lossy().into_owned())
        .filter(|argument| !argument.starts_with('-'))
        .collect()
}

/// Says which words of the selection name no video.
fn report_unknown(words: &[&str], design_videos: bool) {
    for word in words {
        if design_videos {
            eprintln!(
                "tutorial-videos: no design video matches \"{word}\"; the table is \
                 designs/series.toml"
            );
        } else {
            eprintln!(
                "tutorial-videos: no tutorial matches \"{word}\"; a word is a part of an id, \
                 playlist.md lists them"
            );
        }
    }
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
    fn film(
        &self,
        ctx: &mut Ctx<'_>,
        config: &Config,
        notices: &notice_slot::NoticeSlot,
    ) -> Result<(), String> {
        match self {
            Self::Tutorial(id) => director::film(ctx, config, id, notices),
            Self::Design(episode) => director::episode::film_episode(ctx, config, episode, notices),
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
    verification: Option<(Rc<Verification>, usize)>,
) -> Harness {
    let app = Rc::clone(app);
    let config = Rc::clone(config);
    harness.scenario(name.clone(), move |cx| {
        debug_log::reset();
        let id = job.id();
        let mut guard = app.borrow_mut();
        // The toast readers serve the crate's own end-of-scenario `check_health`. They read the
        // window through a slot the film publishes, not through the app this scenario holds
        // mutably: a hook invoked inside the scenario sees the toast too.
        // The registration ends with the scenario, also on unwind.
        let registration = notice_slot::register(cx, &config.private_words);
        let notices = registration.slot().clone();
        let (report, profile) = cx.parts();
        let setup = ScenarioSetup {
            name: &name,
            seed: config.seed_for(id),
            part: None,
            private_words: &config.private_words,
        };
        let logged = Cell::new(false);
        let completed = Cell::new(false);
        let expected = verification.as_ref().map(|(_, steps)| *steps);
        let end = run_scenario(
            report,
            profile,
            &mut guard,
            &setup,
            &mut |ctx| {
                let mut outcome = job.film(ctx, &config, &notices);
                if config.debug {
                    let written = debug_log::finish(
                        ctx.app.is_open().then(|| ctx.app.ui()), &config, id, &outcome, expected,
                    );
                    logged.set(true);
                    if expected.is_some() {
                        outcome = outcome.and(written);
                    }
                }
                completed.set(outcome.is_ok());
                outcome.map_err(|reason| {
                    reason.strip_prefix("video-stage: ").map_or_else(
                        || Finding::simple("video", format!("{id}: {reason}")),
                        |detail| Finding::simple("video-stage", format!("{id}: {detail}")),
                    )
                })
            },
            &mut |ctx, reason| {
                if let Err(problem) = failure_capture::save_failure(ctx.app.ui(), &config, id) {
                    eprintln!("tutorial-videos: {id}: {problem}");
                }
                if config.debug && !logged.get() {
                    let _written = debug_log::finish(
                        Some(ctx.app.ui()), &config, id, &Err(reason.to_owned()), expected,
                    );
                    logged.set(true);
                }
            },
        );
        if let Some((verification, _)) = &verification {
            if !matches!(end, ScenarioEnd::Passed) || !completed.get() {
                return Err(Finding::simple("video-verification", format!("{name} did not verify")));
            }
            verification
                .passed(&name)
                .map_err(|why| Finding::simple("video-verification", why))?;
        }
        Ok(())
    })
}
