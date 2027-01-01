//! Sample progress and a conservative time estimate for the live image.

use super::local_preview::RenderPhase;
use crate::{MainWindow, ViewportModel};
use slint::{ComponentHandle, SharedString};
use std::{
    time::{Duration, Instant},
};

crate::gui::window_local::window_local! {
    static PROGRESS: ProgressRate, holds: |_| false;

    /// An orbit or light drag holds the mouse button: every move is a new scene, so the
    /// bar would be cleared and shown again per move. It stays hidden until the release;
    /// the reports go on being stored.
    static DRAG_HELD: bool, holds: |_| false;
}

/// The stage while the first samples of a scene are being prepared.
pub const PREPARING_TRACE: &str = "Preparing trace";

/// What the live picture is doing, as the progress line says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stage {
    /// The quick first picture of a scene.
    ScenePreview,
    /// The picture while the camera moves.
    CameraPreview,
    /// The first samples of the final picture are being prepared.
    PreparingTrace,
    /// The final picture gains samples.
    Rendering,
    /// A remote render is being set up.
    PreparingRemote,
    /// A remote computer traces the picture.
    RemoteRendering,
    /// A remote computer prepares its graphics card; the text names it.
    RemoteCard(String),
}

impl Stage {
    /// The words of the progress line.
    #[must_use]
    pub const fn text(&self) -> &str {
        match self {
            Self::ScenePreview => "Scene preview",
            Self::CameraPreview => "Camera preview",
            Self::PreparingTrace => PREPARING_TRACE,
            Self::Rendering => "Rendering",
            Self::PreparingRemote => "Preparing remote trace",
            Self::RemoteRendering => "Remote rendering",
            Self::RemoteCard(text) => text.as_str(),
        }
    }

    /// Whether the picture is a preview, whose samples do not count.
    #[must_use]
    pub const fn is_preview(&self) -> bool {
        matches!(self, Self::ScenePreview | Self::CameraPreview)
    }

    /// The stage of a local picture in `phase` holding `samples` final samples.
    pub(super) const fn of(phase: RenderPhase, samples: u32) -> Self {
        match phase {
            RenderPhase::Bootstrap => Self::ScenePreview,
            RenderPhase::Moving => Self::CameraPreview,
            RenderPhase::Final if samples == 0 => Self::PreparingTrace,
            RenderPhase::Final => Self::Rendering,
        }
    }
}

/// `stage` as shown: [`Stage::PreparingTrace`] names the startup shader cache build's step
/// while that build runs ([`crate::bridge::shader_cache::waiting_stage`]).
fn shown_stage(stage: &Stage) -> SharedString {
    stage_or_wait(stage, crate::bridge::shader_cache::waiting_stage())
}

/// `waiting` in place of the start of a trace, else the words of `stage`.
fn stage_or_wait(stage: &Stage, waiting: Option<String>) -> SharedString {
    match waiting {
        Some(text) if *stage == Stage::PreparingTrace => text.into(),
        _ => stage.text().into(),
    }
}

/// The stage of a picture that renders again after a pause, from the counts of the model.
fn resumed_stage(done: i32, target: i32) -> SharedString {
    if target > 0 && done >= target {
        "Complete".into()
    } else if done == 0 {
        shown_stage(&Stage::PreparingTrace)
    } else {
        shown_stage(&Stage::Rendering)
    }
}

/// Records the start (`held`) or the end of an orbit or light drag.
///
/// From the next report or poll tick of a drag on the bar is hidden, so a plain click that
/// starts no render leaves it alone. On release it shows the latest report. When the scene
/// changed after that report, the poll tick has cleared the counts, and the bar waits for the
/// next one.
pub fn set_camera_drag(ui: &MainWindow, held: bool) {
    let was_held = DRAG_HELD.with_mut(|previous| std::mem::replace(previous, held));
    if was_held && !held {
        let model = ui.global::<ViewportModel>();
        model.set_render_progress_visible(bar_visible(model.get_render_samples_target(), held));
    }
}

/// The bar shows a known target, except while a drag is held.
const fn bar_visible(target: i32, drag_held: bool) -> bool {
    target > 0 && !drag_held
}

/// Takes the progress back when nothing renders: no stage, no counts and no remaining time.
/// Called only on the UI thread.
pub(super) fn stop(ui: &MainWindow) {
    PROGRESS.with_mut(|rate| {
        *rate = ProgressRate {
            suspended: rate.suspended,
            ..ProgressRate::default()
        };
    });
    let model = ui.global::<ViewportModel>();
    model.set_render_progress_visible(false);
    model.set_render_samples_done(0);
    model.set_render_samples_target(0);
    model.set_render_progress_stage("".into());
    model.set_render_eta_text("".into());
}

#[derive(Default)]
struct ProgressRate {
    generation: Option<u64>,
    last: Option<(Instant, u32)>,
    seconds_per_sample: Option<f64>,
    observed: Duration,
    observations: u32,
    suspended: bool,
}

impl ProgressRate {
    const fn suspend(&mut self, suspended: bool) {
        if self.suspended != suspended {
            self.last = None;
        }
        self.suspended = suspended;
    }

    fn observe(&mut self, generation: u64, completed: u32, now: Instant) {
        if self.suspended {
            return;
        }
        if self.generation != Some(generation)
            || self.last.is_some_and(|(_, count)| completed < count)
        {
            *self = Self {
                generation: Some(generation),
                ..Self::default()
            };
        }
        // Preparation and the first completed sample do not predict steady rendering.
        if completed == 0 {
            self.last = None;
            self.seconds_per_sample = None;
            self.observed = Duration::ZERO;
            self.observations = 0;
            return;
        }
        if let Some((previous, count)) = self.last {
            if completed == count {
                return;
            }
            let elapsed = now.saturating_duration_since(previous);
            if !elapsed.is_zero() {
                let rate = elapsed.as_secs_f64() / f64::from(completed - count);
                self.seconds_per_sample = Some(
                    self.seconds_per_sample
                        .map_or(rate, |old| old.mul_add(0.7, rate * 0.3)),
                );
                self.observed += elapsed;
                self.observations += 1;
            }
        }
        self.last = Some((now, completed));
    }

    fn remaining(&self, completed: u32, target: u32) -> Option<Duration> {
        if completed >= target || self.observations < 2 || self.observed < Duration::from_secs(1) {
            return None;
        }
        Duration::try_from_secs_f64(self.seconds_per_sample? * f64::from(target - completed)).ok()
    }
}

fn eta_text(remaining: Option<Duration>) -> String {
    let Some(remaining) = remaining else {
        return String::new();
    };
    let seconds = remaining
        .as_secs()
        .saturating_add(u64::from(remaining.subsec_nanos() > 0));
    if seconds < 60 {
        return format!("About {} s left", seconds.max(1));
    }
    let minutes = seconds.div_ceil(60);
    if minutes < 60 {
        format!("About {minutes} min left")
    } else {
        format!("About {} h {} min left", minutes / 60, minutes % 60)
    }
}

/// What one report puts on the pill and the bar.
#[derive(Debug, PartialEq, Eq)]
struct ProgressView {
    stage: SharedString,
    done: i32,
    target: i32,
    indeterminate: bool,
    eta: SharedString,
}

/// The view of one report; `None` while the render is suspended.
fn view_of(
    rate: &mut ProgressRate,
    stage: &Stage,
    generation: u64,
    (completed, target): (u32, u32),
    now: Instant,
) -> Option<ProgressView> {
    if rate.suspended {
        return None;
    }
    let completed = if stage.is_preview() { 0 } else { completed };
    rate.observe(generation, completed, now);
    let eta = eta_text(rate.remaining(completed, target));
    let finished = target > 0 && completed >= target;
    Some(ProgressView {
        stage: if finished {
            "Complete".into()
        } else {
            shown_stage(stage)
        },
        done: i32::try_from(completed).unwrap_or(i32::MAX),
        target: i32::try_from(target).unwrap_or(i32::MAX),
        indeterminate: completed == 0 && !finished,
        eta: eta.into(),
    })
}

/// Called only on the UI thread, independently of texture publication.
pub fn update_progress(
    ui: &MainWindow,
    stage: &Stage,
    generation: u64,
    completed: u32,
    target: u32,
) {
    let view = PROGRESS.with_mut(|rate| {
        view_of(
            rate,
            stage,
            generation,
            (completed, target),
            Instant::now(),
        )
    });
    let Some(view) = view else {
        return;
    };
    let model = ui.global::<ViewportModel>();
    model.set_render_progress_indeterminate(view.indeterminate);
    model.set_render_samples_done(view.done);
    model.set_render_samples_target(view.target);
    model.set_render_progress_stage(view.stage);
    model.set_render_eta_text(view.eta);
    model.set_render_progress_visible(bar_visible(view.target, DRAG_HELD.with(|held| *held)));
}

/// Keep queued callbacks and estimates consistent with pause, visibility and scene
/// changes. Called on the UI thread even when no tracing/display callback arrives.
pub fn sync_availability(
    ui: &MainWindow,
    generation: u64,
    suspension: Option<&str>,
    visible: bool,
    has_geometry: bool,
) {
    let (obsolete, resumed) = PROGRESS.with_mut(|rate| {
        let obsolete = !has_geometry || rate.generation.is_some_and(|old| old != generation);
        if obsolete {
            *rate = ProgressRate {
                generation: Some(generation),
                ..ProgressRate::default()
            };
        }
        let resumed = rate.suspended && suspension.is_none();
        rate.suspend(suspension.is_some() || !has_geometry);
        (obsolete, resumed)
    });
    let model = ui.global::<ViewportModel>();
    if obsolete {
        model.set_render_samples_done(0);
        model.set_render_samples_target(0);
        model.set_render_progress_stage("".into());
        model.set_render_eta_text("".into());
    }
    model.set_render_progress_visible(
        visible
            && has_geometry
            && bar_visible(model.get_render_samples_target(), DRAG_HELD.with(|held| *held)),
    );
    if let Some(stage) = suspension {
        model.set_render_progress_stage(stage.into());
        model.set_render_eta_text("".into());
    } else if resumed {
        model.set_render_progress_stage(resumed_stage(
            model.get_render_samples_done(),
            model.get_render_samples_target(),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_phase_has_one_stage_name_and_only_previews_count_no_samples() {
        use RenderPhase::{Bootstrap, Final, Moving};
        let phases = [
            (Bootstrap, 0, Stage::ScenePreview, "Scene preview", true),
            (Bootstrap, 5, Stage::ScenePreview, "Scene preview", true),
            (Moving, 0, Stage::CameraPreview, "Camera preview", true),
            (Moving, 5, Stage::CameraPreview, "Camera preview", true),
            (Final, 0, Stage::PreparingTrace, "Preparing trace", false),
            (Final, 1, Stage::Rendering, "Rendering", false),
            (Final, 5, Stage::Rendering, "Rendering", false),
        ];
        for (phase, samples, stage, text, preview) in phases {
            let found = Stage::of(phase, samples);
            assert_eq!(found, stage, "{phase:?} {samples}");
            assert_eq!(found.text(), text, "{phase:?} {samples}");
            assert_eq!(found.is_preview(), preview, "{phase:?} {samples}");
        }
        let card = "Preparing preview-pc's graphics card...";
        let remote = [
            (Stage::PreparingRemote, "Preparing remote trace"),
            (Stage::RemoteRendering, "Remote rendering"),
            (Stage::RemoteCard(card.to_owned()), card),
        ];
        for (stage, text) in remote {
            assert_eq!(stage.text(), text);
            assert!(!stage.is_preview(), "{text}");
        }
    }

    #[test]
    fn only_the_start_of_a_trace_shows_the_step_of_the_shader_cache() {
        let step = || Some("Building the Shader Cache 3 of 9".to_owned());
        assert_eq!(
            stage_or_wait(&Stage::PreparingTrace, step()),
            "Building the Shader Cache 3 of 9"
        );
        assert_eq!(
            stage_or_wait(&Stage::PreparingTrace, None),
            "Preparing trace"
        );
        assert_eq!(stage_or_wait(&Stage::Rendering, step()), "Rendering");
        assert_eq!(
            stage_or_wait(&Stage::CameraPreview, None),
            "Camera preview"
        );
    }

    #[test]
    fn a_resumed_render_names_the_state_of_its_picture() {
        let cases = [
            (128, 128, "Complete"),
            (200, 128, "Complete"),
            (127, 128, "Rendering"),
            (0, 128, "Preparing trace"),
            (0, 0, "Preparing trace"),
            (5, 0, "Rendering"),
        ];
        for (done, target, stage) in cases {
            assert_eq!(resumed_stage(done, target), stage, "{done} of {target}");
        }
    }

    #[test]
    fn a_report_writes_its_stage_and_counts_into_the_window() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let ui = MainWindow::new().expect("a window");
            let shown = |stage: &Stage, generation, completed| {
                update_progress(&ui, stage, generation, completed, 128);
                let model = ui.global::<ViewportModel>();
                (
                    model.get_render_progress_stage().to_string(),
                    model.get_render_samples_done(),
                    model.get_render_samples_target(),
                    model.get_render_progress_indeterminate(),
                )
            };
            let card = "Preparing preview-pc's graphics card...";
            assert_eq!(
                shown(&Stage::CameraPreview, 1, 7),
                ("Camera preview".to_owned(), 0, 128, true)
            );
            assert_eq!(
                shown(&Stage::Rendering, 1, 7),
                ("Rendering".to_owned(), 7, 128, false)
            );
            assert_eq!(
                shown(&Stage::Rendering, 1, 128),
                ("Complete".to_owned(), 128, 128, false)
            );
            assert_eq!(
                shown(&Stage::RemoteCard(card.to_owned()), 2, 3),
                (card.to_owned(), 3, 128, false)
            );
        });
    }

    #[test]
    fn a_preview_report_counts_no_samples() {
        let card = "Preparing preview box's graphics card...";
        let rows = [
            (Stage::CameraPreview, "Camera preview", 0, true),
            (Stage::ScenePreview, "Scene preview", 0, true),
            (Stage::Rendering, "Rendering", 7, false),
            (Stage::RemoteCard(card.to_owned()), card, 7, false),
        ];
        for (stage, text, done, indeterminate) in rows {
            let mut rate = ProgressRate::default();
            let found = view_of(&mut rate, &stage, 1, (7, 128), Instant::now())
                .expect("the render is not suspended");
            assert_eq!(found.stage, text);
            assert_eq!(
                (found.done, found.target, found.indeterminate),
                (done, 128, indeterminate),
                "{text}"
            );
        }
    }

    #[test]
    fn pause_and_resume_exclude_the_suspended_interval() {
        let start = Instant::now();
        let mut rate = ProgressRate::default();
        rate.observe(1, 1, start);
        rate.observe(1, 2, start + Duration::from_secs(1));
        rate.suspend(true);
        rate.observe(1, 2, start + Duration::from_secs(600));
        rate.suspend(false);
        rate.observe(1, 3, start + Duration::from_secs(601));
        rate.observe(1, 4, start + Duration::from_secs(602));
        assert_eq!(rate.remaining(4, 10), Some(Duration::from_secs(6)));
    }

    #[test]
    fn the_remaining_time_never_reads_sixty_minutes() {
        let rows = [
            (0, "About 1 s left"),
            (59, "About 59 s left"),
            (60, "About 1 min left"),
            (61, "About 2 min left"),
            (3540, "About 59 min left"),
            (3541, "About 1 h 0 min left"),
            (3599, "About 1 h 0 min left"),
            (3600, "About 1 h 0 min left"),
            (3601, "About 1 h 1 min left"),
            (7199, "About 2 h 0 min left"),
        ];
        for (seconds, text) in rows {
            assert_eq!(
                eta_text(Some(Duration::from_secs(seconds))),
                text,
                "{seconds}"
            );
        }
        assert_eq!(
            eta_text(Some(Duration::from_millis(59_001))),
            "About 1 min left"
        );
        assert_eq!(eta_text(None), "");
    }

    #[test]
    fn a_released_drag_shows_the_latest_report() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let ui = MainWindow::new().expect("a window");
            let model = ui.global::<ViewportModel>();
            let shown = || {
                (
                    model.get_render_progress_stage().to_string(),
                    model.get_render_samples_done(),
                    model.get_render_samples_target(),
                    model.get_render_progress_indeterminate(),
                    model.get_render_progress_visible(),
                )
            };
            update_progress(&ui, &Stage::Rendering, 1, 128, 128);
            assert_eq!(shown(), ("Complete".to_owned(), 128, 128, false, true));
            set_camera_drag(&ui, true);
            update_progress(&ui, &Stage::CameraPreview, 2, 0, 128);
            assert!(!model.get_render_progress_visible());
            set_camera_drag(&ui, false);
            assert_eq!(shown(), ("Camera preview".to_owned(), 0, 128, true, true));

            model.set_render_progress_visible(false);
            set_camera_drag(&ui, false);
            assert!(!model.get_render_progress_visible(), "no drag, no release");
        });
    }

    #[test]
    fn a_report_becomes_stage_counts_and_time() {
        let now = Instant::now();
        let view = |stage: &str, done, target, indeterminate, eta: &str| ProgressView {
            stage: stage.into(),
            done,
            target,
            indeterminate,
            eta: eta.into(),
        };
        let rows = [
            ((128, 128), view("Complete", 128, 128, false, "")),
            ((129, 128), view("Complete", 129, 128, false, "")),
            ((127, 128), view("Rendering", 127, 128, false, "")),
            ((0, 128), view("Rendering", 0, 128, true, "")),
            ((0, 0), view("Rendering", 0, 0, true, "")),
            ((1, u32::MAX), view("Rendering", 1, i32::MAX, false, "")),
        ];
        for (counts, expected) in rows {
            let mut rate = ProgressRate::default();
            let found = view_of(&mut rate, &Stage::Rendering, 1, counts, now);
            assert_eq!(found, Some(expected), "{counts:?}");
        }
        let mut suspended = ProgressRate::default();
        suspended.suspend(true);
        assert_eq!(
            view_of(&mut suspended, &Stage::Rendering, 1, (5, 128), now),
            None
        );

        let mut rate = ProgressRate::default();
        let mut report = |samples: u32| {
            let at = now + Duration::from_secs(u64::from(samples - 1));
            view_of(&mut rate, &Stage::Rendering, 1, (samples, 13), at)
        };
        assert_eq!(report(1), Some(view("Rendering", 1, 13, false, "")));
        assert_eq!(report(2), Some(view("Rendering", 2, 13, false, "")));
        assert_eq!(
            report(3),
            Some(view("Rendering", 3, 13, false, "About 10 s left"))
        );
    }

    #[test]
    fn the_bar_shows_a_known_target_outside_a_drag() {
        assert!(bar_visible(128, false));
        assert!(!bar_visible(128, true));
        assert!(!bar_visible(0, false));
        assert!(!bar_visible(0, true));
    }

    #[test]
    fn a_scene_change_during_a_drag_leaves_the_bar_hidden_on_release() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let ui = MainWindow::new().expect("a window");
            let model = ui.global::<ViewportModel>();
            let shown = || {
                (
                    model.get_render_progress_visible(),
                    model.get_render_progress_stage().to_string(),
                    model.get_render_samples_done(),
                    model.get_render_samples_target(),
                )
            };
            update_progress(&ui, &Stage::Rendering, 1, 128, 128);
            set_camera_drag(&ui, true);
            sync_availability(&ui, 2, None, true, true);
            set_camera_drag(&ui, false);
            assert_eq!(shown(), (false, String::new(), 0, 0));
            update_progress(&ui, &Stage::CameraPreview, 2, 0, 128);
            assert_eq!(shown(), (true, "Camera preview".to_owned(), 0, 128));
        });
    }

    #[test]
    fn compilation_and_preview_time_do_not_enter_the_estimate() {
        let start = Instant::now();
        let mut rate = ProgressRate::default();
        rate.observe(1, 0, start);
        rate.observe(1, 1, start + Duration::from_secs(30));
        assert!(rate.remaining(1, 128).is_none());
        rate.observe(1, 2, start + Duration::from_secs(31));
        rate.observe(1, 3, start + Duration::from_secs(32));
        assert_eq!(rate.remaining(3, 128), Some(Duration::from_secs(125)));
        assert_eq!(rate.remaining(3, 256), Some(Duration::from_secs(253)));
    }

    #[test]
    fn a_new_image_or_preview_clears_the_old_estimate() {
        let start = Instant::now();
        let mut rate = ProgressRate::default();
        for count in 1..=3 {
            rate.observe(1, count, start + Duration::from_secs(u64::from(count)));
        }
        rate.observe(2, 1, start + Duration::from_secs(4));
        assert!(rate.remaining(1, 128).is_none());
        rate.observe(2, 0, start + Duration::from_secs(5));
        assert!(rate.remaining(0, 128).is_none());
    }
}
