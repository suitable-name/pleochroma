//! Films one design video: the app's own "Build this design" lesson for one design file, in the
//! usual window, with the log the vertical pass needs; then the vertical pass.
//!
//! What is filmed and what is not:
//!
//! - Not filmed (a plain driver gives the app the same input, as in a debug run): the switch to
//!   the Advanced interface, the click on the design's row in the library and the palette command
//!   that starts its lesson. The recording starts on the lesson's first step, with the original
//!   design still on screen.
//! - Filmed: every step of the lesson, by the routes the tutorial videos use (the New Design
//!   dialog and the tier form are typed into; nothing is committed silently). A step is not read
//!   out, so it has no reading hold: its caption goes into the bar of the vertical video. After a
//!   step that changed the stone the director asks for a shot of it.
//!
//! The lesson is the one the app runs (`harness_support::running_guide`), so the recipes that are
//! filmed are the ones the app would carry out itself.

use super::{Film, check_debug_info, snap};
use crate::{
    config::{Config, LOGICAL_SIZE, SCALE, WINDOW_CENTER},
    debug_log,
    debug_rec::DebugRec,
    pacing,
    series::Episode,
    series_captions::{Cue, changes_the_stone, cue, first_crown},
    series_plan::Track,
    series_render, series_track,
    stage::StageState,
    support::{Ctx, FixtureDesign, app::pump},
    targets::{self, Spot},
};
use pleochroma_cut::{EditorModel, GuideModel, LibraryModel, harness_support};
use pleochroma_editor::guide::{Guide, is_build_guide_id};
use slint::{ComponentHandle, Model};
use std::{collections::HashSet, path::Path, time::Duration};
use uiprobe::{
    recording::{Recorder, RecorderOptions},
    screenshot,
};

/// The palette command that starts the lesson of the selected library design.
const BUILD_COMMAND: &str = "help.build_library_design";
/// Time the first picture stays: the whole window, with the title above it.
const INTRO_HOLD: Duration = Duration::from_millis(1800);
/// Time a step's caption stands before the cursor sets off: the camera comes back from the
/// stone meanwhile.
const CAPTION_HOLD: Duration = Duration::from_millis(600);
/// Time the stone is shown after a step that changed it.
const STONE_HOLD: Duration = Duration::from_millis(1700);
/// Time the last picture stays: the whole window again.
const OUTRO_HOLD: Duration = Duration::from_millis(2600);
/// How long a lesson may take to be prepared and opened (the app solves the design first).
const LESSON_TIMEOUT: Duration = Duration::from_secs(60);

/// What a design video knows about its lesson's steps beside the lesson itself.
pub struct Cues {
    /// The caption of every step.
    list: Vec<Cue>,
    /// The step a second part of the video starts with, when the design is filmed in parts.
    cut: Option<usize>,
}

/// Films the design video `episode` into the series folder of the run.
///
/// The landscape master is `<slug>.landscape.mp4`, the vertical video `<slug>.mp4`
/// (`crate::series_render` lists the other files). A debug run films nothing and writes the
/// step log of the lesson instead.
///
/// # Errors
///
/// Why the video was abandoned or could not be finished.
pub fn film_episode(ctx: &mut Ctx<'_>, cfg: &Config, episode: &Episode) -> Result<(), String> {
    if cfg.allow_inject {
        return Err("PLEOCHROMA_VIDEOS_ALLOW_INJECT is forbidden for recordings".into());
    }
    let design = [FixtureDesign {
        title: "",
        file_name: episode.file_name,
        asc: episode.asc.clone(),
    }];
    if !ctx.relaunch_with_library_seeded(&design, false) {
        return Err("the app did not start on a library that holds the design".to_owned());
    }
    check_debug_info(ctx)?;
    ctx.report.note(format!(
        "design video {}: the library holds the one design {}",
        episode.slug, episode.file_name
    ));
    let ui = ctx.app.ui().clone_strong();
    screenshot::set_window_size(ui.window(), LOGICAL_SIZE, SCALE);
    pump(400);
    crate::startup::dismiss_batch_offers(&ui)?;
    pump(500);
    debug_log::start(cfg, &episode.id, Some(&ui))?;
    let dir = cfg.series_dir();
    let options = RecorderOptions {
        fps: cfg.fps,
        output: dir.join(format!("{}.landscape.mp4", episode.slug)),
        // The master keeps the capture's own size: the vertical pass crops it.
        encode_size: None,
        ..RecorderOptions::default()
    };
    let ffmpeg = options.ffmpeg.clone();
    let mut film = Film {
        rec: DebugRec::plain(ui.window(), &options),
        ui: &ui,
        cfg,
        id: episode.id.clone(),
        report: &mut *ctx.report,
        cursor: WINDOW_CENTER,
        noted: HashSet::new(),
        stage_state: StageState::default(),
        perform_n: 0,
        attached_window: None,
        cues: None,
    };
    let (guide, library_title) = film.start_lesson()?;
    let list: Vec<Cue> = guide.steps.iter().map(cue).collect();
    let cut = first_crown(&list);
    film.cues = Some(Cues { list, cut });
    film.cursor = WINDOW_CENTER;
    if !cfg.debug {
        std::fs::create_dir_all(&dir).map_err(|e| format!("create the series folder: {e}"))?;
        film.rec = DebugRec::new(Recorder::start(ui.window(), options)?);
        series_track::begin(WINDOW_CENTER);
    }
    let title = if episode.title.is_empty() {
        library_title
    } else {
        episode.title.clone()
    };
    film.play_episode(&guide, episode, &title, &ffmpeg)
}

impl Film<'_> {
    /// Starts the lesson of the library's design and hands over the lesson as the app runs it,
    /// with the title the library gives the design.
    fn start_lesson(&mut self) -> Result<(Guide, String), String> {
        self.advanced_prelude("design-video")?;
        let library = self.ui.global::<LibraryModel>();
        if !pacing::wait_real(pacing::LIBRARY_LOAD, || {
            library.get_diagram_list().row_count() > 0
        }) {
            return Err("the library lists no design".to_owned());
        }
        let row = library
            .get_diagram_list()
            .row_data(0)
            .ok_or("the library's first row disappeared")?;
        let title = row.title.to_string();
        self.click_library_row(0, &title, row.id)?;
        // The design opens by itself once the selection has rested: its picture is the first
        // thing the video shows. A library that only views it costs the wait.
        let editor = self.ui.global::<EditorModel>();
        let _ = pacing::wait_real(pacing::PREPARE_TIMEOUT, || editor.get_has_design());
        self.settle_solve_and_render();
        self.settle_camera();
        // The guide must not run ahead of the recording.
        self.ui.global::<GuideModel>().set_presentation_hold(true);
        self.film_command(BUILD_COMMAND)?;
        let ui = self.ui;
        let opened = pacing::wait_real(LESSON_TIMEOUT, || {
            let now = snap(ui);
            now.open && is_build_guide_id(&now.id)
        });
        if !opened {
            return Err(format!(
                "the lesson did not open within {} s (toast: {})",
                LESSON_TIMEOUT.as_secs(),
                ui.get_toast_message()
            ));
        }
        let id = snap(ui).id;
        let guide = harness_support::running_guide(&id)
            .ok_or_else(|| format!("the app holds no lesson with the id {id:?}"))?;
        pump(150);
        Ok((guide, title))
    }

    /// The caption of step `n`: the bar of the vertical video, and a chapter and a cue of the
    /// master. Nothing is read out, so the hold is short.
    pub(super) fn series_caption(&mut self, n: usize) -> Result<(), String> {
        let (cue, new_part) = self.cues.as_ref().map_or_else(
            || (Cue::default(), false),
            |cues| {
                (
                    cues.list.get(n).cloned().unwrap_or_default(),
                    cues.cut == Some(n),
                )
            },
        );
        self.rec.chapter(&cue.title);
        if cue.detail.is_empty() {
            self.rec.caption(&cue.title);
        } else {
            self.rec.caption(&format!("{}\n{}", cue.title, cue.detail));
        }
        series_track::step(self.rec.video_time(), &cue.title, &cue.detail, new_part);
        // A step that types a tier is framed on the tier list and the tier form, where it works.
        if cue.tiers
            && let Some(area) = self.tier_column()
        {
            series_track::region(self.rec.video_time(), (area.x, area.y, area.w, area.h));
        }
        self.hold(CAPTION_HOLD)
    }

    /// The part of the window a tier step works in: the tier list with the tier form under it.
    fn tier_column(&self) -> Option<Spot> {
        let view = self.view();
        let spot_of = |component: &str| {
            view.root
                .query_descendants()
                .match_inherits(component)
                .find_first()
                .map(|element| Spot::of(&element))
        };
        match (spot_of("EditorTierTable"), spot_of("EditorInspector")) {
            (Some(list), Some(form)) => Some(list.union(&form)),
            (list, form) => list.or(form),
        }
    }

    /// Asks for a shot of the stone and holds it. Without a Solid view there is nothing to aim
    /// at, and the hold alone remains.
    fn stone_shot(&mut self) -> Result<(), String> {
        let area = targets::run(
            &self.view(),
            &targets::Query::Id("SolidViewportView::drag_area"),
        );
        if let Some(spot) = area {
            series_track::region(self.rec.video_time(), (spot.x, spot.y, spot.w, spot.h));
        }
        self.hold(STONE_HOLD)
    }

    /// The whole video: the title, every step of the lesson, the last picture, then the files.
    fn play_episode(
        mut self,
        guide: &Guide,
        episode: &Episode,
        title: &str,
        ffmpeg: &Path,
    ) -> Result<(), String> {
        self.rec.chapter("Intro");
        series_track::whole(self.rec.video_time());
        self.hold(INTRO_HOLD)?;
        let shown = snap(self.ui).total;
        let total = usize::try_from(shown)
            .map_err(|_| format!("the panel reports {shown} steps, which is not a count"))?;
        if total != guide.steps.len() {
            return Err(format!(
                "the panel has {total} step(s), the lesson {}",
                guide.steps.len()
            ));
        }
        for n in 0..total {
            let step = guide.steps.get(n);
            self.step(guide, n, total, step.map(|step| &step.goal))?;
            if n + 1 < total && step.is_some_and(changes_the_stone) {
                self.stone_shot()?;
            }
        }
        self.rec.caption("");
        series_track::whole(self.rec.video_time());
        self.hold(OUTRO_HOLD)?;
        self.health("the end")?;
        if snap(self.ui).open {
            return Err("the guide panel is still open after its last step".to_owned());
        }
        let events = series_track::take();
        let Some(summary) = self.rec.finish()? else {
            println!("tutorial-videos: {}: debug run: no video", self.id);
            return Ok(());
        };
        let track = Track {
            fps: self.cfg.fps,
            window: (f64::from(LOGICAL_SIZE.0), f64::from(LOGICAL_SIZE.1)),
            scale: f64::from(SCALE),
            frames: summary.frames,
            title: title.to_owned(),
            footer: episode.footer.clone(),
            font: episode.font.clone(),
            events,
        };
        let dir = self.cfg.series_dir();
        let pass = series_render::render(
            ffmpeg,
            &dir,
            &episode.slug,
            &summary.output,
            &track,
            episode.split,
        )?;
        let fps = u64::from(self.cfg.fps.max(1));
        for video in &pass.videos {
            let seconds = video.frames / fps;
            println!(
                "tutorial-videos: wrote videos/series/{} ({:02}:{:02}, {} frames)",
                video
                    .output
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy(),
                seconds / 60,
                seconds % 60,
                video.frames
            );
        }
        if !pass.captions {
            let note = format!(
                "{}: this ffmpeg has no `ass` filter, so the captions are not in the picture; \
                 they are in the .ass file beside the video",
                self.id
            );
            println!("tutorial-videos: {note}");
            self.report.note(note);
        }
        Ok(())
    }
}
