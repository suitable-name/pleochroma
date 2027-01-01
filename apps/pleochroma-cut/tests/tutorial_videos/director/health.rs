//! The health check after every step: what makes a video dishonest.

use super::Film;
use crate::{
    pacing,
    perform_actions::AUTO_SOLVE_SETTLE,
    routes,
    settle_rules::{
        EditorPathLayout, GirdleSolveReadback, RenderFacts, SettleFacts, SettleMark, SettleNeed,
        SettleProbe,
        SolveBadge, SolveFacts, TierLessonReadback, TraceState, VerdictFacts, accepted_live_frame,
        before_deadline, settle_step,
    },
    support::app::pump,
};
use pleochroma_cut::{
    BaselineModel, EditorModel, LibraryModel, MainWindow, SettingsModel, SolidPreviewModel,
    SolverState, VerdictModel, ViewportModel, gui, harness_kit::said, harness_support,
};
use pleochroma_editor::{guide::MeetKind, solve_policy::SOLVE_CANCELLED_TEXT};
use slint::{ComponentHandle, Model};
use std::time::{Duration, Instant};

/// How long the camera pose must stay unchanged before it counts as settled.
const CAMERA_STILL: Duration = Duration::from_millis(400);

fn has_design_picture(ui: &MainWindow) -> bool {
    if ui.get_active_tab() != 0 {
        return false;
    }
    match ui.global::<ViewportModel>().get_view_owner() {
        1 => ui.global::<EditorModel>().get_has_design(),
        2 => ui.global::<LibraryModel>().get_selected_entry_id() >= 0,
        _ => false,
    }
}

/// The live-compute pill index for the effective Local view, including when no remote is configured.
const LOCAL_ONLY: i32 = 0;

fn girdle_readback(editor: &EditorModel<'_>) -> GirdleSolveReadback {
    let rows = editor.get_tiers();
    let mut girdles = rows.iter().filter(|row| row.name == "Girdle");
    let meet = girdles.next().and_then(|row| {
        if girdles.next().is_some() {
            return None;
        }
        match row.constraint_kind {
            0 => Some(MeetKind::Unspecified),
            2 => Some(MeetKind::ExactScale),
            _ => None,
        }
    });
    GirdleSolveReadback::from_window(
        meet,
        editor.get_status_is_problem(),
        editor.get_status_text().as_str(),
        editor.get_facet_count(),
    )
}

fn editor_path_layout(ui: &MainWindow, generation: Option<u64>) -> EditorPathLayout {
    let solid = ui.global::<SolidPreviewModel>();
    let editor = ui.global::<EditorModel>();
    let baseline = ui.global::<BaselineModel>();
    let verdict = ui.global::<VerdictModel>();
    let rated = generation
        .and_then(gui::harness_baseline_design_score)
        .is_some_and(|(_, score)| score.is_some());
    EditorPathLayout {
        view: (solid.get_view_mode(), ui.global::<ViewportModel>().get_view_owner()),
        backend: ui.global::<SettingsModel>().get_live_compute_effective_index(),
        revisions: [
            solid.get_viewport_layout_revision(), solid.get_viewport_layout_submitted(),
            solid.get_viewport_layout_applied(),
        ],
        geometry: [
            solid.get_viewport_width(), solid.get_viewport_height(), solid.get_frame_top_cover(),
            solid.get_frame_bottom_cover(),
        ],
        measured: editor.get_solve_state() == SolverState::Solved && !editor.get_solve_running()
            && rated && gui::harness_baseline_at_rest() && !baseline.get_stale()
            && !baseline.get_card_copy().is_empty()
            && !verdict.get_stale() && !verdict.get_busy() && matches!(verdict.get_level(), 0..=2),
    }
}

/// What the settle waits read from the window.
fn facts_for(ui: &MainWindow, need: SettleNeed) -> SettleFacts {
    let editor = ui.global::<EditorModel>();
    let verdict = ui.global::<VerdictModel>();
    let viewport = ui.global::<ViewportModel>();
    // One picture, one view mode. A render held for a running Optimize, Deep Solve or Angle
    // Sweep traces nothing, so there is no frame to wait for.
    let traced = matches!(ui.global::<SolidPreviewModel>().get_view_mode(), 1 | 2 | 4 | 5);
    let trace = if !traced {
        TraceState::Idle
    } else if !viewport.get_trace_refusal().is_empty() {
        TraceState::Refused
    } else if routes::trace_running(ui) {
        TraceState::Running
    } else {
        TraceState::Idle
    };
    // The current scene is asked anew, so a camera or light change the render loop has not seen
    // yet already leaves the picture on screen behind.
    let scenes = harness_support::picture_scenes();
    let badge = SolveBadge::of(editor.get_solve_state());
    let revision = harness_support::design_revision();
    SettleFacts {
        solve: SolveFacts {
            running: editor.get_solve_running(),
            generation: harness_support::solve_generation(),
            design: revision.map(|(_, generation)| generation),
            epoch: revision.map(|(epoch, _)| epoch),
            girdle: if need.reads_girdle() {
                girdle_readback(&editor)
            } else {
                GirdleSolveReadback::default()
            },
            tier_lesson: if let SettleNeed::TierLesson(lesson) = need {
                TierLessonReadback::from_window(
                    lesson,
                    harness_support::editor_design().as_ref(),
                    editor.get_status_is_problem(),
                    editor.get_status_text().as_str(),
                    editor.get_facet_count(),
                )
            } else {
                TierLessonReadback::default()
            },
            owes_solve: editor.get_has_design()
                && editor.get_auto_solve_budget_ms() > 0
                && badge == SolveBadge::NotSolved,
            canceled: editor.get_status_text() == SOLVE_CANCELLED_TEXT,
            badge,
        },
        verdict: VerdictFacts {
            busy: verdict.get_busy(),
            stale: verdict.get_stale(),
        },
        render: RenderFacts {
            expected: traced && viewport.get_render_hold_reason().is_empty() && has_design_picture(ui),
            editor_picture: viewport.get_view_owner() == 1,
            trace,
            scene: scenes.map(|(current, _)| current),
            picture_scene: scenes.filter(|_| viewport.get_has_render()).map(|(_, shown)| shown),
            frame_generation: harness_support::render_generation(),
            trace_frame: accepted_live_frame(),
            local: ui.global::<SettingsModel>().get_live_compute_effective_index() == LOCAL_ONLY,
            editor_path: (need == SettleNeed::EditorPathEntry)
                .then(|| editor_path_layout(ui, revision.map(|(_, generation)| generation))),
        },
    }
}

fn facts(ui: &MainWindow) -> SettleFacts {
    facts_for(ui, SettleNeed::Observe)
}

/// Takes the generations before an input can arm or complete a background action.
pub(super) fn settlement_mark(ui: &MainWindow) -> SettleMark {
    facts(ui).mark()
}

/// Checks the real clock on both sides of the observation. The common wait still pumps mock
/// time between polls, but a condition first seen after the deadline cannot win.
fn wait_strict(cap: Duration, mut condition: impl FnMut(&Instant) -> bool) -> bool {
    let start = Instant::now();
    let mut answer = None;
    pacing::wait_real(cap, || {
        answer = before_deadline(cap, || start.elapsed(), || condition(&start));
        answer != Some(false)
    });
    answer == Some(true)
}

/// The live window and whether this check also needs the camera at rest.
struct LiveProbe<'a> {
    ui: &'a MainWindow,
    camera: bool,
    need: SettleNeed,
}

impl SettleProbe for LiveProbe<'_> {
    fn facts(&mut self) -> SettleFacts {
        facts_for(self.ui, self.need)
    }

    fn pump(&mut self, time: Duration) {
        pump(u64::try_from(time.as_millis()).unwrap_or(u64::MAX));
    }

    fn wait(&mut self, cap: Duration, done: &mut dyn FnMut(&SettleFacts, Duration) -> bool) -> bool {
        wait_strict(cap, |start| {
            let observed = facts_for(self.ui, self.need);
            done(&observed, start.elapsed())
        })
    }

    fn settle_camera(&mut self) -> Result<(), &'static str> {
        if self.camera && has_design_picture(self.ui) {
            camera_still()
        } else {
            Ok(())
        }
    }
}

/// Waits for the camera pose and fit distance to stay unchanged for a full interval.
fn camera_still() -> Result<(), &'static str> {
    let mut last = None;
    let mut since = Instant::now();
    let still = wait_strict(Duration::from_secs(3), |_| {
        let (yaw, pitch, distance) = harness_support::camera_pose();
        let now = (yaw, pitch, distance, harness_support::fit_distance_now());
        if last != Some(now) {
            last = Some(now);
            since = Instant::now();
            return false;
        }
        since.elapsed() >= CAMERA_STILL
    });
    still.then_some(()).ok_or("the camera did not settle before its wait expired")
}

impl Film<'_> {
    /// Reads the generations before an authored action.
    pub(crate) fn settlement_start(&self) -> SettleMark {
        settlement_mark(self.ui)
    }

    /// Checks an intermediate outcome without advancing the step's successful marker.
    pub(crate) fn settle_solve_and_render(
        &self,
        before: SettleMark,
        need: SettleNeed,
    ) -> Result<(), String> {
        let need = match (self.lesson_settlement, need) {
            (lesson, SettleNeed::Observe) if lesson.reads_girdle() => lesson,
            (lesson @ SettleNeed::TierLesson(_), SettleNeed::Observe) => lesson,
            (SettleNeed::EditorPathEntry, SettleNeed::Observe | SettleNeed::Render) => {
                SettleNeed::EditorPathEntry
            }
            (SettleNeed::GirdleAnchorSolve, SettleNeed::Solve) => SettleNeed::GirdleAnchorSolve,
            _ => need,
        };
        self.wait_for_settlement(before, need, false).map(drop)
    }

    /// Uses the same current-frame wait for a performed action and an intermediate gesture.
    pub(crate) fn settle_performed_trace(&self, before: SettleMark, previous_mode: i32) -> Result<bool, String> {
        let render = facts(self.ui).render;
        if !render.expected {
            if render.trace == TraceState::Refused {
                let viewport = self.ui.global::<ViewportModel>();
                let said = self.cfg.safe_text(&viewport.get_trace_refusal(), "the trace refusal");
                return Err(format!("settle: the live trace was refused: {said}"));
            }
            return Ok(false);
        }
        let mode = self.ui.global::<SolidPreviewModel>().get_view_mode();
        let need = if mode == previous_mode { SettleNeed::Observe } else { SettleNeed::Render };
        self.settle_solve_and_render(before, need)?;
        Ok(true)
    }

    /// Waits for the solve, verdict and frame, optionally including the camera's final pose.
    pub(super) fn wait_for_settlement(
        &self,
        before: SettleMark,
        need: SettleNeed,
        camera: bool,
    ) -> Result<SettleMark, String> {
        let mut probe = LiveProbe { ui: self.ui, camera, need };
        settle_step(&mut probe, before, need, AUTO_SOLVE_SETTLE).map_err(|why| {
            let refusal = self.ui.global::<ViewportModel>().get_trace_refusal();
            if !refusal.is_empty() {
                let said = self.cfg.safe_text(&refusal, "the trace refusal");
                return format!("settle: {why}: {said}");
            }
            if matches!(need, SettleNeed::TierLesson(_)) {
                let editor = self.ui.global::<EditorModel>();
                let said = self.cfg.safe_text(&editor.get_status_text(), "the solver status");
                return format!("settle: {why}: {:?}, {} facets, {said}",
                    editor.get_solve_state(), editor.get_facet_count());
            }
            let render = facts_for(self.ui, need).render;
            if let Some(layout) = render.editor_path {
                return format!(
                    "settle: {why}: viewport {layout:?}, current/shown scenes {:?}/{:?}, receipt {:?}",
                    render.scene, render.picture_scene, render.trace_frame,
                );
            }
            render
                .trace_frame
                .filter(|frame| {
                    Some(frame.scene) == render.scene
                        && render.picture_scene == render.scene
                        && frame.frame == render.frame_generation
                })
                .map_or_else(
                    || format!("settle: {why}"),
                    |frame| format!("settle: {why} ({}/{} samples shown)", frame.samples, frame.target),
                )
        })
    }

    /// Abandons the video on, in this order: a panic, an unexpected file dialog, an error or
    /// warning message sent since the last check, one still shown in any window, or private text
    /// on screen.
    pub(super) fn health(&self, label: &str) -> Result<(), String> {
        let words = &self.cfg.private_words;
        let panics = said::panics(&mut |_| false);
        if !panics.is_empty() {
            let shown = said::joined(&panics, words);
            return Err(format!("{label}: panic: {shown}"));
        }
        let dialogs = said::picker_failures();
        if !dialogs.is_empty() {
            let shown = said::joined(&dialogs, words);
            return Err(format!("{label}: unexpected file dialog: {shown}"));
        }
        // The mark is taken before the messages are read, so none is skipped.
        let mark = self.heard.replace(harness_support::message_mark());
        if let Some(message) = said::failed_message(mark).or_else(said::shown_card) {
            return Err(format!(
                "{label}: {} message in {}: {}",
                message.kind,
                message.window,
                message.said.safe(words)
            ));
        }
        self.privacy_scan()
            .map_err(|finding| format!("{label}: {finding}"))
    }

    /// Reads every shown window and the messages for private text.
    ///
    /// # Errors
    ///
    /// The place that shows private text, or the window that cannot be read.
    pub(super) fn privacy_scan(&self) -> Result<(), String> {
        harness_support::scan_shown_windows(self.ui, &self.cfg.private_words).map(drop)
    }
}
