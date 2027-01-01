//! Every time constant of a tutorial video in one place, and the real-time wait. Reading time,
//! glide duration and captions come from `uiprobe::recording::pacing`.

pub use crate::support::wait_real;
use std::time::Duration;

/// Time the first picture stays before anything moves (the "Intro" chapter).
pub const INTRO_HOLD: Duration = Duration::from_millis(1000);
/// Time the tutorial browser stays on screen before the cursor goes to the row.
pub const BROWSER_HOLD: Duration = Duration::from_millis(800);
/// Time after the Start press, for the first step to appear.
pub const AFTER_START_HOLD: Duration = Duration::from_millis(300);
/// Frames shown for a step that has just been entered, before it is read.
pub const ENTRY_SETTLE: Duration = Duration::from_millis(150);
/// Time the cursor rests on the control a step is about.
pub const TARGET_HOLD: Duration = Duration::from_millis(800);
/// Time between the cursor arriving on a button and the click ripple.
pub const BEFORE_CLICK: Duration = Duration::from_millis(150);
/// Time after Next, for the next step to build.
pub const AFTER_NEXT_HOLD: Duration = Duration::from_millis(400);
/// Time held after a stage transition (inspector tab, side panel tab, view mode, library toggle).
pub const STAGE_HOLD: Duration = Duration::from_millis(400);
/// Time held after a place or panel tab switch (Design, the side panel's tabs).
pub const VIEW_SWITCH_HOLD: Duration = Duration::from_millis(500);
/// Multiplier applied to fit distance for framing margin (8%).
pub const FIT_MARGIN: f32 = 1.08;
/// Minimum stone radius change (3%) to trigger a camera refit when focus is Keep.
pub const REFIT_THRESHOLD: f64 = 0.03;
/// Time the result of a step the app performed stays on screen before the guide moves on.
/// The presentation hold keeps the guide on the current step through this result reading.
pub const RESULT_HOLD: Duration = Duration::from_millis(600);
/// Time a settled live render stays on screen after a step that started it.
pub const RENDER_HOLD: Duration = Duration::from_millis(1200);
/// Time the File menu stays open before the cursor goes to its item.
pub const MENU_HOLD: Duration = Duration::from_millis(600);
/// Time the final state stays on screen after the last step.
pub const OUTRO_HOLD: Duration = Duration::from_millis(2000);
/// How long after releasing the presentation hold the guide may take to show the next step,
/// mock time, so also video time.
pub const ADVANCE_LIMIT: Duration = Duration::from_millis(1600);
/// Time held between characters when typing into a field.
pub const KEY_HOLD: Duration = Duration::from_millis(55);
/// Time held after finishing a field or toggling a control before moving to the next one.
pub const FIELD_PAUSE: Duration = Duration::from_millis(200);
/// Time held after one sideways wheel turn, long enough for the content to be seen moving.
pub const WHEEL_ACROSS_HOLD: Duration = Duration::from_millis(120);
/// The granularity of the waits that emit frames.
pub const WAIT_STEP: Duration = Duration::from_millis(100);

/// How long one step may take (a solve takes seconds), real time.
pub const STEP_TIMEOUT: Duration = Duration::from_secs(30);
/// How long the guide may take to show the next step after a press or a finished goal, real
/// time.
pub const ADVANCE_TIMEOUT: Duration = Duration::from_secs(8);
/// How long a started tutorial may take to open its first step.
pub const START_TIMEOUT: Duration = Duration::from_secs(20);
/// How long the design a tutorial needs may take to appear and solve.
pub const PREPARE_TIMEOUT: Duration = Duration::from_secs(30);
/// How long a render job may take to show its first progress, including cold GPU preparation.
pub const RENDER_CAP: Duration = Duration::from_secs(300);
/// How long the library copy may take to list its first design.
pub const LIBRARY_LOAD: Duration = Duration::from_secs(120);

/// A background wait is shown sped up by this factor.
pub const LAPSE_SPEED: f32 = 8.0;
/// The most video a background wait emits; the rest of the wait is a cut.
pub const LAPSE_MAX_VIDEO: Duration = Duration::from_secs(4);
