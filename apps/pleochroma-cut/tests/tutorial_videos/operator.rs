//! The video harness' hands for the shared routes (`pleochroma_cut::harness_routes`): every
//! action is the filmed one, with the recorder's cursor, holds and checks. A secondary window is
//! drawn where `attach` placed it, so the cursor goes to its origin plus the point.

use crate::{
    debug_log, director::Film, pacing, popup_geometry, support::app::pump, targets::Spot,
};
use pleochroma_cut::{
    MainWindow,
    harness_privacy::Said,
    harness_routes::{
        control::Control,
        operator::{Found, HeldKey, Operator, Pause},
    },
    harness_support::SecondaryWindow,
};
use slint::{
    ComponentHandle, LogicalPosition, SharedString,
    platform::{Key, PointerEventButton, WindowEvent},
};
use std::{path::PathBuf, time::Duration};

/// How long a press waits for a control that is not there yet.
const APPEAR: Duration = Duration::from_secs(2);

impl Film<'_> {
    /// Every element matching `control` that can be reached on its window.
    fn locate_all(&self, control: Control<'_>) -> Vec<Spot> {
        let shown = match control.window() {
            None => None,
            Some(which) => match which.shown_window() {
                Some(shown) => Some(shown),
                None => return Vec::new(),
            },
        };
        let view = shown
            .as_ref()
            .map_or_else(|| self.view(), |window| window.view.clone());
        let surface = shown.as_ref().map_or_else(|| self.ui.window(), |window| window.window());
        control
            .find_all(&view)
            .iter()
            .map(|element| popup_geometry::map_to_surface(surface, Spot::of(element)))
            .filter(|spot| spot.usable(view.size))
            .collect()
    }

    /// The first match of `control`, waiting for a control that takes a moment to appear.
    fn locate_when_shown(&self, control: Control<'_>) -> Result<Spot, String> {
        let mut found = self.locate_all(control).into_iter().next();
        if found.is_none() {
            pacing::wait_real(APPEAR, || {
                found = self.locate_all(control).into_iter().next();
                found.is_some()
            });
        }
        found.ok_or_else(|| {
            self.cfg.safe_text(
                &format!("no visible, enabled control {:?}", control.label()),
                "a missing control",
            )
        })
    }

}

impl Operator for Film<'_> {
    fn ui(&self) -> MainWindow {
        self.ui.clone_strong()
    }

    fn find(&mut self, control: Control<'_>) -> Vec<Found> {
        self.locate_all(control)
            .iter()
            .filter_map(|spot| {
                spot.handle
                    .as_ref()
                    .map(|element| Found::of(element, (spot.x, spot.y)))
            })
            .collect()
    }

    fn press(&mut self, control: Control<'_>) -> Result<(), String> {
        let spot = self.locate_when_shown(control)?;
        match control.window() {
            None => self.click_and_invoke(&spot),
            Some(which) => self.click_in_window(which, &spot),
        }
    }

    fn type_into(&mut self, control: Control<'_>, text: &str) -> Result<(), String> {
        let spot = self.locate_when_shown(control)?;
        match control.window() {
            None => self.click_and_type(&spot, text),
            Some(which) => self.type_secondary(which, &spot, text),
        }
    }

    fn type_text(&mut self, window: Option<SecondaryWindow>, text: &str) -> Result<(), String> {
        let target = self.drawn(window)?;
        self.rec
            .type_text(target.window(self.ui.window()), text, pacing::KEY_HOLD)?;
        pump(20);
        Ok(())
    }

    fn keys_in(&mut self, window: Option<SecondaryWindow>, chord: &str) -> Result<(), String> {
        let target = self.drawn(window)?;
        self.rec
            .press_keys(target.window(self.ui.window()), chord)
            .map_err(|e| format!("press {chord}: {e:?}"))
    }

    fn click_at(&mut self, window: Option<SecondaryWindow>, at: (f32, f32)) -> Result<(), String> {
        if window.is_none() {
            self.uncover(at)?;
        }
        let target = self.drawn(window)?;
        let surface = target.window(self.ui.window());
        self.rec.click_at(surface, at, target.origin)?;
        self.cursor = target.frame(at);
        pump(60);
        Ok(())
    }

    fn pointer_down(
        &mut self,
        window: Option<SecondaryWindow>,
        at: (f32, f32),
    ) -> Result<(), String> {
        if window.is_none() {
            self.uncover(at)?;
        }
        let target = self.drawn(window)?;
        self.glide_to(target.frame(at))?;
        let surface = target.window(self.ui.window());
        surface.dispatch_event(WindowEvent::PointerPressed {
            position: LogicalPosition::new(at.0, at.1),
            button: PointerEventButton::Left,
        });
        debug_log::pointer("click", surface, at, target.origin, "press, drag begins");
        pump(30);
        Ok(())
    }

    fn pointer_move(
        &mut self,
        window: Option<SecondaryWindow>,
        at: (f32, f32),
    ) -> Result<(), String> {
        // A move over the attached window would reach that window and not the main one.
        if window.is_none() {
            self.uncover(at)?;
        }
        let target = self.drawn(window)?;
        // The recorder's move sends the main window its events; an attached window gets its own
        // as well, whether or not the recorder sends hover events.
        self.glide_to(target.frame(at))?;
        if target.shown.is_some() {
            target
                .window(self.ui.window())
                .dispatch_event(WindowEvent::PointerMoved {
                    position: LogicalPosition::new(at.0, at.1),
                });
        }
        Ok(())
    }

    fn glide(
        &mut self,
        window: Option<SecondaryWindow>,
        from: (f32, f32),
        to: (f32, f32),
    ) -> Result<(), String> {
        self.drag_along(window, from, to)
    }

    fn pointer_up(
        &mut self,
        window: Option<SecondaryWindow>,
        at: (f32, f32),
    ) -> Result<(), String> {
        let target = self.drawn(window)?;
        let surface = target.window(self.ui.window());
        debug_log::pointer("click", surface, at, target.origin, "release, drag ends");
        surface.dispatch_event(WindowEvent::PointerReleased {
            position: LogicalPosition::new(at.0, at.1),
            button: PointerEventButton::Left,
        });
        pump(60);
        self.cursor = target.frame(at);
        Ok(())
    }

    fn hold(
        &mut self,
        window: Option<SecondaryWindow>,
        key: HeldKey,
        down: bool,
    ) -> Result<(), String> {
        let target = self.drawn(window)?;
        let (name, key) = match key {
            HeldKey::Shift => ("Shift", Key::Shift),
            HeldKey::Control => ("Ctrl", Key::Control),
        };
        let text = SharedString::from(key);
        let surface = target.window(self.ui.window());
        if down {
            self.rec.show_keys(name);
            surface.dispatch_event(WindowEvent::KeyPressed { text });
        } else {
            surface.dispatch_event(WindowEvent::KeyReleased { text });
        }
        Ok(())
    }

    fn wheel_at(
        &mut self,
        window: Option<SecondaryWindow>,
        at: (f32, f32),
        delta_x: f32,
        delta_y: f32,
    ) -> Result<(), String> {
        if window.is_none() {
            self.uncover(at)?;
        }
        let target = self.drawn(window)?;
        let surface = target.window(self.ui.window());
        if delta_x == 0.0 {
            if target.shown.is_some() {
                self.rec.scroll_at_in(surface, at, target.origin, delta_y)?;
            } else {
                self.rec.scroll_at(surface, at, delta_y)?;
            }
            self.cursor = target.frame(at);
            pump(20);
            return Ok(());
        }
        self.glide_to(target.frame(at))?;
        debug_log::pointer(
            "wheel",
            surface,
            at,
            target.origin,
            &format!("sideways delta {delta_x}"),
        );
        let position = LogicalPosition::new(at.0, at.1);
        surface.dispatch_event(WindowEvent::PointerMoved { position });
        surface.dispatch_event(WindowEvent::PointerScrolled {
            position,
            delta_x,
            delta_y,
        });
        pump(20);
        self.rec.hold(pacing::WHEEL_ACROSS_HOLD)
    }

    fn wait(&mut self, timeout: Duration, condition: &mut dyn FnMut() -> bool) -> bool {
        pacing::wait_real(timeout, condition)
    }

    fn timeout(&self) -> Duration {
        pacing::STEP_TIMEOUT
    }

    fn attach(&mut self, window: SecondaryWindow) -> Result<(), String> {
        self.attach_window(window)
    }

    fn detach(&mut self) {
        self.detach_window();
    }

    fn design_place(&mut self) -> Result<(), String> {
        self.ensure_design_place()
    }

    /// Relative to uiprobe's isolated profile CWD, so success messages stay neutral.
    fn output_root(&self) -> PathBuf {
        PathBuf::new()
    }

    fn lesson(&self) -> String {
        self.id.clone()
    }

    fn pause(&mut self, pause: Pause) -> Result<(), String> {
        // `Film::hold`, not the trait's key hold of the same name.
        Film::hold(
            self,
            match pause {
                Pause::Menu => pacing::MENU_HOLD,
                Pause::Result => pacing::RESULT_HOLD,
            },
        )
    }

    fn redact(&self, text: &str, what: &str) -> String {
        self.cfg.safe_text(text, what)
    }

    fn show(&self, said: &Said) -> String {
        said.safe(&self.cfg.private_words)
    }
}
