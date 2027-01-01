//! The card of the build, the status-strip activity and the render stage, and the timer that
//! keeps them current.

use super::{
    Bar, BarState, HANDOFF, Progress, cancel,
    progress::{JOB_NAME, SHOW_AFTER},
};
use crate::{
    ActivityModel, MainWindow, ShaderCacheModel, ViewportModel,
    bridge::render_thread::progress::PREPARING_TRACE,
};
use pleochroma::renderer::gpu_backend::GpuBackend;
use slint::ComponentHandle;
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

/// How long the card stays up, saying how the build ended, after the job.
const LINGER: Duration = Duration::from_secs(4);
/// How often the UI reads the job's progress.
const TICK: Duration = Duration::from_millis(200);
const NOTE_ONCE: &str = "Path-Traced and Ray-Traced render on the graphics card, which needs its \
                         shaders compiled first. This runs in the background after an install or \
                         an update; later starts load the finished cache.";
const NOTE_EVERY_START: &str = "Path-Traced and Ray-Traced render on the graphics card, which \
                                needs its shaders compiled first. This graphics driver keeps no \
                                cache between starts, so the shaders for the current material are \
                                built at every start.";
const NOTE_PARTIAL: &str = "Path-Traced and Ray-Traced render on the graphics card, which needs \
                            its shaders compiled first. Some shaders were not built; they compile \
                            when a renderer first needs them.";

/// The card's own state between ticks.
struct Card {
    started: Instant,
    /// The disk cache's fresh-compile count when the job started.
    baseline: u64,
    /// The card was put up: a step compiled fresh (see [`Progress::card_due`]).
    shown: bool,
    /// The status-strip activity was started: the job ran past [`SHOW_AFTER`], fresh or not.
    strip: bool,
    /// The user pressed Hide.
    dismissed: bool,
    /// When the job ended.
    finished: Option<Instant>,
    /// The status-strip activity, while one is up.
    activity: Option<i32>,
}

crate::gui::window_local::window_local! {
    static TIMER: Option<slint::Timer>, holds: |_| false;
}

/// Installs the UI-thread timer that reports the job, and the card's Hide.
pub(super) fn watch(ui: &MainWindow, baseline: u64) {
    let card = Rc::new(RefCell::new(Card {
        started: Instant::now(),
        baseline,
        shown: false,
        strip: false,
        dismissed: false,
        finished: None,
        activity: None,
    }));
    let hide_card = Rc::clone(&card);
    let hide_ui = ui.as_weak();
    ui.global::<ShaderCacheModel>().on_hide(move || {
        if let Some(ui) = hide_ui.upgrade() {
            hide(&ui, &mut hide_card.borrow_mut());
        }
    });
    let weak = ui.as_weak();
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, TICK, move || {
        let again = weak.upgrade().map_or_else(
            || {
                cancel();
                false
            },
            |ui| tick(&ui, &mut card.borrow_mut(), Instant::now()),
        );
        if !again {
            TIMER.with(|slot| {
                if let Some(timer) = slot.as_ref() {
                    timer.stop();
                }
            });
        }
    });
    TIMER.set(Some(timer));
}

/// Whether the card is on screen: it came up, was not hidden, and the job runs or ended less
/// than [`LINGER`] ago.
fn card_is_up(card: &Card, running: bool, now: Instant) -> bool {
    let lingering = card
        .finished
        .is_some_and(|at| now.duration_since(at) < LINGER);
    card.shown && !card.dismissed && (running || lingering)
}

/// Hide: the card goes at once and stays away until the job is over.
fn hide(ui: &MainWindow, card: &mut Card) {
    card.dismissed = true;
    ui.global::<ShaderCacheModel>().set_visible(false);
}

/// One look at the job: the card, the activity and the render stage. Returns whether to
/// look again.
fn tick(ui: &MainWindow, card: &mut Card, now: Instant) -> bool {
    let mut progress = HANDOFF.progress();
    // The disk cache counts a missing kernel before it compiles, so a rise over the job's baseline
    // means a compile is running now: the card need not wait for the step to finish.
    if GpuBackend::fresh_pipeline_compiles() > card.baseline {
        progress.fresh = true;
    }
    if !progress.running && card.finished.is_none() {
        card.finished = Some(now);
    }
    let elapsed = now.duration_since(card.started);
    // The card comes up only for a fresh build, never for a start that loads the finished cache;
    // the status-strip activity keeps its own rule (the job ran past SHOW_AFTER).
    if !card.shown && (progress.card_due(elapsed) || progress.stopped_fresh()) {
        card.shown = true;
    }
    let strip_due = progress.running && elapsed >= SHOW_AFTER;
    if strip_due && !card.strip {
        card.strip = true;
        card.activity = Some(ui.global::<ActivityModel>().invoke_start_external(
            "shader_cache".into(),
            JOB_NAME.into(),
            false,
        ));
    }
    let visible = card_is_up(card, progress.running, now);
    publish(ui, &progress, visible);
    if let Some(id) = card.activity {
        let activity = ui.global::<ActivityModel>();
        if progress.running {
            activity.invoke_progress_external(id, progress.fraction());
        } else {
            activity.invoke_finish_external(id);
            card.activity = None;
        }
    }
    refresh_stage(ui, &progress);
    progress.running || visible
}

/// The card's texts.
struct CardText {
    title: &'static str,
    note: &'static str,
    ray: String,
    path: String,
    /// The Ray-Traced bar pulses.
    ray_busy: bool,
    /// The Path-Traced bar pulses: its number of steps is not known yet.
    path_busy: bool,
}

const fn state_word(state: BarState) -> &'static str {
    match state {
        BarState::Waiting => "Waiting",
        BarState::Running => "Compiling",
        BarState::Ready => "Ready",
        BarState::Stopped => "Stopped",
        BarState::Unavailable => "Not Available",
    }
}

fn card_text(progress: &Progress) -> CardText {
    let stopped = progress.path.state == BarState::Stopped;
    let title = if progress.running {
        JOB_NAME
    } else if stopped {
        "Shader Cache Partly Built"
    } else if progress.ray.state == BarState::Ready || progress.path.state == BarState::Ready {
        "Shader Cache Ready"
    } else {
        "Shader Cache Not Built"
    };
    let note = if progress.persistent == Some(false) {
        NOTE_EVERY_START
    } else if stopped {
        NOTE_PARTIAL
    } else {
        NOTE_ONCE
    };
    let path = match progress.path {
        Bar {
            state: BarState::Running,
            total: 0,
            ..
        } => "Starting".to_owned(),
        Bar {
            state: BarState::Running,
            done,
            total,
        } => format!("{done} of {total}"),
        Bar {
            state: BarState::Stopped,
            done,
            total,
        } => format!("Built {done} of {total}"),
        bar => state_word(bar.state).to_owned(),
    };
    CardText {
        title,
        note,
        ray: state_word(progress.ray.state).to_owned(),
        path,
        ray_busy: progress.ray.state == BarState::Running,
        path_busy: matches!(
            progress.path,
            Bar {
                state: BarState::Running,
                total: 0,
                ..
            }
        ),
    }
}

fn publish(ui: &MainWindow, progress: &Progress, visible: bool) {
    let text = card_text(progress);
    let model = ui.global::<ShaderCacheModel>();
    model.set_visible(visible);
    model.set_title(text.title.into());
    model.set_note(text.note.into());
    model.set_ray_text(text.ray.into());
    model.set_ray_fraction(progress.ray.fraction());
    model.set_ray_busy(text.ray_busy);
    model.set_path_text(text.path.into());
    model.set_path_fraction(progress.path.fraction());
    model.set_path_busy(text.path_busy);
}

/// Keeps the render stage on the job's step while no sample has landed, and gives
/// [`PREPARING_TRACE`] back once the job ends. The render loop writes the stage when a frame
/// starts, and a viewport waiting for its kernels starts none.
fn refresh_stage(ui: &MainWindow, progress: &Progress) {
    let model = ui.global::<ViewportModel>();
    if model.get_render_samples_done() > 0 {
        return;
    }
    let stage = model.get_render_progress_stage();
    if stage.as_str() != PREPARING_TRACE && !stage.starts_with(JOB_NAME) {
        return;
    }
    let text = progress
        .stage_text()
        .unwrap_or_else(|| PREPARING_TRACE.to_owned());
    if stage.as_str() != text {
        model.set_render_progress_stage(text.into());
    }
}

#[cfg(test)]
mod tests;
