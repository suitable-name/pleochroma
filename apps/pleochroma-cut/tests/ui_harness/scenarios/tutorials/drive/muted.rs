//! Hands that pass everything on to the real ones and swallow one kind of input, so that a
//! check can show a route noticing a control that does nothing.

pub use pleochroma_cut::harness_effects::route_rules::Mute;
use pleochroma_cut::{
    MainWindow,
    harness_privacy::Said,
    harness_routes::{
        control::Control,
        operator::{Found, HeldKey, Operator, Pause},
    },
    harness_support::SecondaryWindow,
};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

/// How long a route waits while an input is muted, so that the check of a dead control is
/// short.
const MUTED_TIMEOUT: Duration = Duration::from_secs(2);

/// The hands `hands` with `mute` swallowed.
pub struct Muted<'o> {
    hands: &'o mut dyn Operator,
    mute: Option<Mute>,
    missed: u32,
}

impl<'o> Muted<'o> {
    /// Wraps `hands`; `None` mutes nothing.
    pub const fn new(hands: &'o mut dyn Operator, mute: Option<Mute>) -> Self {
        Self {
            hands,
            mute,
            missed: 0,
        }
    }

    /// The waits that ended without their condition.
    pub const fn missed(&self) -> u32 {
        self.missed
    }
}

impl Operator for Muted<'_> {
    fn ui(&self) -> MainWindow {
        self.hands.ui()
    }

    fn credit(&mut self, callback: &'static str) {
        self.hands.credit(callback);
    }

    fn redact(&self, text: &str, what: &str) -> String {
        self.hands.redact(text, what)
    }

    fn show(&self, said: &Said) -> String {
        self.hands.show(said)
    }

    fn answer_picker(&mut self, path: &Path) {
        self.hands.answer_picker(path);
    }

    fn find(&mut self, control: Control<'_>) -> Vec<Found> {
        self.hands.find(control)
    }

    fn press(&mut self, control: Control<'_>) -> Result<(), String> {
        self.mute
            .and_then(|mute| mute.press(control.label()))
            .unwrap_or_else(|| self.hands.press(control))
    }

    fn type_into(&mut self, control: Control<'_>, text: &str) -> Result<(), String> {
        self.hands.type_into(control, text)
    }

    fn type_text(&mut self, window: Option<SecondaryWindow>, text: &str) -> Result<(), String> {
        self.hands.type_text(window, text)
    }

    fn keys_in(&mut self, window: Option<SecondaryWindow>, chord: &str) -> Result<(), String> {
        self.hands.keys_in(window, chord)
    }

    fn click_at(&mut self, window: Option<SecondaryWindow>, at: (f32, f32)) -> Result<(), String> {
        if self.mute == Some(Mute::Clicks) {
            return Ok(());
        }
        self.hands.click_at(window, at)
    }

    fn pointer_down(
        &mut self,
        window: Option<SecondaryWindow>,
        at: (f32, f32),
    ) -> Result<(), String> {
        self.hands.pointer_down(window, at)
    }

    fn pointer_move(
        &mut self,
        window: Option<SecondaryWindow>,
        at: (f32, f32),
    ) -> Result<(), String> {
        if self.mute == Some(Mute::Moves) {
            return Ok(());
        }
        self.hands.pointer_move(window, at)
    }

    fn pointer_up(
        &mut self,
        window: Option<SecondaryWindow>,
        at: (f32, f32),
    ) -> Result<(), String> {
        self.hands.pointer_up(window, at)
    }

    fn hold(
        &mut self,
        window: Option<SecondaryWindow>,
        key: HeldKey,
        down: bool,
    ) -> Result<(), String> {
        self.hands.hold(window, key, down)
    }

    fn wheel_at(
        &mut self,
        window: Option<SecondaryWindow>,
        at: (f32, f32),
        delta_x: f32,
        delta_y: f32,
    ) -> Result<(), String> {
        self.hands.wheel_at(window, at, delta_x, delta_y)
    }

    fn wait(&mut self, timeout: Duration, condition: &mut dyn FnMut() -> bool) -> bool {
        let met = self.hands.wait(timeout, condition);
        if !met {
            self.missed += 1;
        }
        met
    }

    fn timeout(&self) -> Duration {
        if self.mute.is_some() {
            MUTED_TIMEOUT
        } else {
            self.hands.timeout()
        }
    }

    fn attach(&mut self, window: SecondaryWindow) -> Result<(), String> {
        self.hands.attach(window)
    }

    fn detach(&mut self) {
        self.hands.detach();
    }

    fn design_place(&mut self) -> Result<(), String> {
        self.hands.design_place()
    }

    fn output_root(&self) -> PathBuf {
        self.hands.output_root()
    }

    fn lesson(&self) -> String {
        self.hands.lesson()
    }

    fn pause(&mut self, pause: Pause) -> Result<(), String> {
        self.hands.pause(pause)
    }
}
