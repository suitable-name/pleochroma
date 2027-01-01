//! The hands a route works with. Each harness implements it: the UI harness with plain pointer
//! and key events, the video harness with its filmed cursor, pacing and checks.
//!
//! Points and rectangles are in the logical coordinates of the window they belong to (`None`:
//! the main window), popups included.

use super::control::Control;
use crate::{
    MainWindow,
    harness_lessons::pure_tables::lesson_output,
    harness_privacy::Said,
    harness_support::{self, SecondaryWindow},
};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use uiprobe::ElementHandle;

/// The moves of a glide between two points.
const GLIDE_STEPS: u8 = 16;

/// Why a route waits for a viewer. A harness that films nothing only lets the app react.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pause {
    /// A menu or popup just opened.
    Menu,
    /// The effect of an action is on screen.
    Result,
}

pub use crate::harness_effects::screen::Rect;

/// A key that is held while the pointer works.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeldKey {
    /// Shift (a fine drag; moving the light).
    Shift,
    /// Ctrl (turning the wheel over an angle).
    Control,
}

/// A control on screen, with what it says about itself.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    /// Where it is.
    pub rect: Rect,
    /// Its accessible label, empty when it has none.
    pub label: String,
    /// Its accessible value (the text of a field, the position of a slider).
    pub value: Option<String>,
    /// Its place in a list.
    pub item_index: Option<usize>,
    /// Whether it is ticked or selected.
    pub checked: Option<bool>,
}

impl Found {
    /// What `element` says, with its top left corner at `at` on its window.
    #[must_use]
    pub fn of(element: &ElementHandle, at: (f32, f32)) -> Self {
        let size = element.size();
        Self {
            rect: Rect {
                x: at.0,
                y: at.1,
                w: size.width,
                h: size.height,
            },
            label: element.accessible_label().unwrap_or_default().to_string(),
            value: element.accessible_value().map(|value| value.to_string()),
            item_index: element.accessible_item_index(),
            checked: element.accessible_checked(),
        }
    }
}

/// The app as a person operates it. Every `Err` names what could not be done.
pub trait Operator {
    /// The app's main window, for reading models. A route never writes one.
    fn ui(&self) -> MainWindow;

    /// Records a callback whose effect the route has observed.
    fn credit(&mut self, _callback: &'static str) {}

    /// Every match of `control` that is on screen now, in drawing order.
    fn find(&mut self, control: Control<'_>) -> Vec<Found>;

    /// Presses `control` once, waiting a moment for it to appear.
    ///
    /// # Errors
    ///
    /// No visible, enabled control matches.
    fn press(&mut self, control: Control<'_>) -> Result<(), String>;

    /// Clicks into the field `control`, replaces what it holds with `text` by typing. No key
    /// commits it: follow with [`Operator::keys_in`] where the field wants `Return`.
    ///
    /// # Errors
    ///
    /// The field is not there, or does not take the text.
    fn type_into(&mut self, control: Control<'_>, text: &str) -> Result<(), String>;

    /// Types `text` into whatever has the focus in `window` (a palette's search).
    ///
    /// # Errors
    ///
    /// The window is not shown.
    fn type_text(&mut self, window: Option<SecondaryWindow>, text: &str) -> Result<(), String>;

    /// Presses a key chord such as `Ctrl+K`, `Escape` or `Down` in `window`.
    ///
    /// # Errors
    ///
    /// The window is not shown, or the chord cannot be sent.
    fn keys_in(&mut self, window: Option<SecondaryWindow>, chord: &str) -> Result<(), String>;

    /// Clicks the left button at the point `at` of `window` (a point of the picture, a part of a
    /// control).
    ///
    /// # Errors
    ///
    /// The window is not shown.
    fn click_at(&mut self, window: Option<SecondaryWindow>, at: (f32, f32)) -> Result<(), String>;

    /// Moves to `at` and presses the left button, which stays down.
    ///
    /// # Errors
    ///
    /// The window is not shown.
    fn pointer_down(
        &mut self,
        window: Option<SecondaryWindow>,
        at: (f32, f32),
    ) -> Result<(), String>;

    /// Moves the pointer to `at`: a drag while the button is down, else a hover.
    ///
    /// # Errors
    ///
    /// The window is not shown.
    fn pointer_move(
        &mut self,
        window: Option<SecondaryWindow>,
        at: (f32, f32),
    ) -> Result<(), String>;

    /// Releases the left button at `at`.
    ///
    /// # Errors
    ///
    /// The window is not shown.
    fn pointer_up(&mut self, window: Option<SecondaryWindow>, at: (f32, f32))
    -> Result<(), String>;

    /// Presses (`down`) or releases `key`, for a drag or wheel turn made while it is down. Every
    /// press is followed by its release, also after an error.
    ///
    /// # Errors
    ///
    /// The window is not shown.
    fn hold(
        &mut self,
        window: Option<SecondaryWindow>,
        key: HeldKey,
        down: bool,
    ) -> Result<(), String>;

    /// Turns the mouse wheel at `at` (positive `delta_y` scrolls towards the top, negative
    /// `delta_x` brings later columns into view).
    ///
    /// # Errors
    ///
    /// The window is not shown.
    fn wheel_at(
        &mut self,
        window: Option<SecondaryWindow>,
        at: (f32, f32),
        delta_x: f32,
        delta_y: f32,
    ) -> Result<(), String>;

    /// Waits in real time until `condition` holds or `timeout` passed; whether it held.
    fn wait(&mut self, timeout: Duration, condition: &mut dyn FnMut() -> bool) -> bool;

    /// How long a route waits for work the app does in the background.
    fn timeout(&self) -> Duration;

    /// Makes the secondary window `window`, which a press just opened, ready to be operated.
    ///
    /// # Errors
    ///
    /// The window did not open, or another one is still attached.
    fn attach(&mut self, window: SecondaryWindow) -> Result<(), String>;

    /// Lets go of the attached secondary window, which was just closed.
    fn detach(&mut self);

    /// Brings up the Design place, where the command bar and its File menu are.
    ///
    /// # Errors
    ///
    /// The Design place cannot be shown.
    fn design_place(&mut self) -> Result<(), String>;

    /// The folder that output goes below; empty: the working directory.
    fn output_root(&self) -> PathBuf;

    /// The id of the lesson the routes work for.
    fn lesson(&self) -> String;

    /// A path for the file `name` that a lesson writes or reads, private to this run and lesson.
    /// Its folder exists; the file is left as it is.
    ///
    /// # Errors
    ///
    /// The folder cannot be made.
    fn output_file(&mut self, name: &str) -> Result<PathBuf, String> {
        lesson_output(&self.output_root(), &self.lesson(), name)
    }

    /// Lets a viewer see what happened.
    ///
    /// # Errors
    ///
    /// The frame cannot be recorded.
    fn pause(&mut self, pause: Pause) -> Result<(), String>;

    /// Where the first match of `control` is, when it is on screen.
    fn rect(&mut self, control: Control<'_>) -> Option<Rect> {
        self.find(control).first().map(|found| found.rect)
    }

    /// Whether `control` is on screen now.
    fn shows(&mut self, control: Control<'_>) -> bool {
        self.rect(control).is_some()
    }

    /// [`Operator::keys_in`] the main window.
    ///
    /// # Errors
    ///
    /// The chord cannot be sent.
    fn keys(&mut self, chord: &str) -> Result<(), String> {
        self.keys_in(None, chord)
    }

    /// Clicks into the middle of `control`, for a control that takes no press (a text area). A
    /// button is [`Operator::press`].
    ///
    /// # Errors
    ///
    /// The control is not on screen.
    fn click(&mut self, control: Control<'_>) -> Result<(), String> {
        let at = self
            .rect(control)
            .ok_or_else(|| format!("no visible, enabled control {:?}", control.label()))?
            .center();
        self.click_at(control.window(), at)
    }

    /// Waits for `condition` for as long as the app's background work may take; `what` is the
    /// error.
    ///
    /// # Errors
    ///
    /// The condition did not hold in time.
    fn wait_for(&mut self, what: &str, condition: &mut dyn FnMut() -> bool) -> Result<(), String> {
        let limit = self.timeout();
        self.wait_within(limit, what, condition)
    }

    /// [`Operator::wait_for`] with a limit of its own.
    ///
    /// # Errors
    ///
    /// The condition did not hold within `limit`.
    fn wait_within(
        &mut self,
        limit: Duration,
        what: &str,
        condition: &mut dyn FnMut() -> bool,
    ) -> Result<(), String> {
        if self.wait(limit, condition) {
            Ok(())
        } else {
            Err(what.to_owned())
        }
    }

    /// Moves from `from` to `to` through intermediate points.
    ///
    /// # Errors
    ///
    /// The window is not shown.
    fn glide(
        &mut self,
        window: Option<SecondaryWindow>,
        from: (f32, f32),
        to: (f32, f32),
    ) -> Result<(), String> {
        for step in 1..=GLIDE_STEPS {
            let along = f32::from(step) / f32::from(GLIDE_STEPS);
            let at = (
                (to.0 - from.0).mul_add(along, from.0),
                (to.1 - from.1).mul_add(along, from.1),
            );
            self.pointer_move(window, at)?;
        }
        Ok(())
    }

    /// Presses at `from`, glides to `to` and releases. A route that has to check what the press
    /// grabbed calls [`Operator::pointer_down`], [`Operator::glide`] and
    /// [`Operator::pointer_up`] itself.
    ///
    /// # Errors
    ///
    /// The window is not shown.
    fn drag(
        &mut self,
        window: Option<SecondaryWindow>,
        from: (f32, f32),
        to: (f32, f32),
    ) -> Result<(), String> {
        self.pointer_down(window, from)?;
        let moved = self.glide(window, from, to);
        self.pointer_up(window, to)?;
        moved
    }

    /// `text` (called `what`) as it may be written into an error or a log.
    fn redact(&self, text: &str, what: &str) -> String {
        let _ = what;
        text.to_owned()
    }

    /// A text the program said, as it may be written into an error or a log.
    fn show(&self, said: &Said) -> String {
        said.safe(&[])
    }

    /// Queues the answer of the next native file dialog, which a press is about to open.
    fn answer_picker(&mut self, path: &Path) {
        harness_support::queue_picker_path(path.to_path_buf());
    }
}
