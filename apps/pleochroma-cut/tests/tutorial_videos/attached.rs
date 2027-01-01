//! The secondary window that is drawn into the video: its place, its size and the clicks in it.
//!
//! The window is placed beside the docked guide panel, so the step text stays in the picture, and
//! moves aside before a press on something under it.

use crate::{
    config::{SCALE, WINDOW_CENTER},
    debug_log,
    director::Film,
    pacing, popup_geometry,
    support::app::pump,
    targets::{self, Spot},
    video_frame::{FilmSize, film_size, free_place, may_attach, way_clear},
};
use pleochroma_cut::{
    GuideModel, KeyboardHolder, ParametersModel,
    harness_support::{self, SecondaryWindow, ShownWindow},
};
use pleochroma_cut_test_support::screen_rect::Rect;
use slint::{ComponentHandle, platform::WindowEvent};
use std::time::Duration;
use uiprobe::screenshot;

/// The size of the video picture in logical pixels.
const FRAME: (f32, f32) = (WINDOW_CENTER.0 * 2.0, WINDOW_CENTER.1 * 2.0);

/// The secondary window that is drawn into the video.
#[derive(Clone, Copy, Debug)]
pub struct AttachedWindow {
    /// Which window it is.
    pub which: SecondaryWindow,
    /// Where it lies in the picture.
    pub area: Rect,
}

/// A window the video draws: the secondary one (`None`: the main window) and where it lies in
/// the frame.
pub struct Target {
    pub(crate) shown: Option<ShownWindow>,
    pub(crate) origin: (f32, f32),
}

impl Target {
    /// The Slint window events go to.
    pub(crate) fn window<'a>(&'a self, main: &'a slint::Window) -> &'a slint::Window {
        self.shown.as_ref().map_or(main, ShownWindow::window)
    }

    /// The point of the video frame that shows the window point `at`.
    pub(crate) fn frame(&self, at: (f32, f32)) -> (f32, f32) {
        (self.origin.0 + at.0, self.origin.1 + at.1)
    }
}

/// A non-negative size as whole pixels.
fn pixels(value: f32) -> u32 {
    pleochroma::cast::f32_to_u32(value.round().clamp(0.0, 65_535.0))
}

/// The film size of `which`.
fn size_of(which: SecondaryWindow) -> Result<&'static FilmSize, String> {
    film_size(which.type_name())
        .ok_or_else(|| format!("the {} window has no film size", which.label()))
}

impl Film<'_> {
    /// The window `which` as the video draws it.
    ///
    /// # Errors
    ///
    /// The window is not shown, or it is not the one in the video.
    pub(crate) fn drawn(&self, which: Option<SecondaryWindow>) -> Result<Target, String> {
        let Some(which) = which else {
            return Ok(Target {
                shown: None,
                origin: (0.0, 0.0),
            });
        };
        let shown = which
            .shown_window()
            .ok_or_else(|| format!("the {} window is not shown", which.label()))?;
        let attached = self
            .attached
            .as_ref()
            .filter(|attached| attached.which == which)
            .ok_or_else(|| format!("the {} window is not attached to the video", which.label()))?;
        Ok(Target {
            shown: Some(shown),
            origin: (attached.area.x, attached.area.y),
        })
    }

    /// A filmed click at `spot` in the secondary window's logical coordinates.
    pub(crate) fn click_in_window(
        &mut self,
        which: SecondaryWindow,
        spot: &Spot,
    ) -> Result<(), String> {
        let target = self.drawn(Some(which))?;
        let at = spot.center();
        debug_log::target(spot);
        self.rec
            .click_at(target.window(self.ui.window()), at, target.origin)?;
        self.cursor = target.frame(at);
        pump(60);
        Ok(())
    }

    /// Clicks into the field at `spot` of a secondary window and types `text` over its content.
    pub(crate) fn type_secondary(
        &mut self,
        which: SecondaryWindow,
        spot: &Spot,
        text: &str,
    ) -> Result<(), String> {
        // The window may have been laid out after the field was measured: aim at where the
        // field is now. A fresh handle reports popup-local coordinates if it is in a popup.
        let target = self.drawn(Some(which))?;
        let now = spot
            .handle
            .as_ref()
            .filter(|field| field.is_valid())
            .map(|field| popup_geometry::map_to_surface(target.window(self.ui.window()), Spot::of(field)));
        self.click_in_window(which, now.as_ref().unwrap_or(spot))?;
        let target = self.drawn(Some(which))?;
        let window = target.window(self.ui.window());
        if !pacing::wait_real(Duration::from_secs(1), || {
            matches!(
                harness_support::keyboard_holder(window),
                KeyboardHolder::Line | KeyboardHolder::Text
            )
        }) {
            let field = spot
                .handle
                .as_ref()
                .and_then(uiprobe::ElementHandle::accessible_label)
                .unwrap_or_default();
            return Err(self.cfg.safe_text(
                &format!(
                    "the click into {field:?} of the {} window did not give it the keyboard",
                    which.label()
                ),
                "a typed input",
            ));
        }
        self.rec
            .press_keys(window, "Ctrl+A")
            .map_err(|e| format!("field Ctrl+A: {e:?}"))?;
        self.rec
            .press_keys(window, "Backspace")
            .map_err(|e| format!("field Backspace: {e:?}"))?;
        self.rec.type_text(window, text, pacing::KEY_HOLD)?;
        pump(20);
        if pacing::wait_real(Duration::from_millis(400), || {
            spot.handle
                .as_ref()
                .and_then(uiprobe::ElementHandle::accessible_value)
                .is_some_and(|value| value == text)
        }) {
            return self.hold(pacing::FIELD_PAUSE);
        }
        Err(self
            .cfg
            .safe_text(&format!("the field did not take {text:?}"), "a typed input"))
    }

    /// Draws the window `which` into the video, beside the guide panel. Nothing changes when it
    /// is in the video already.
    ///
    /// # Errors
    ///
    /// The window does not open, another one is in the video, there is no room for it, or it
    /// shows private text.
    pub(crate) fn attach_window(&mut self, which: SecondaryWindow) -> Result<(), String> {
        if !pacing::wait_real(pacing::START_TIMEOUT, || which.shown_window().is_some()) {
            return Err(format!("the {} window did not open", which.label()));
        }
        let current = self.attached.map(|attached| attached.which.label());
        if !may_attach(current, which.label())? {
            return Ok(());
        }
        let area = self.free_area(which)?;
        self.draw_at(which, area)
    }

    /// Takes the attached window out of the video.
    pub(crate) fn detach_window(&mut self) {
        self.rec.detach_window();
        self.attached = None;
        self.ui
            .window()
            .dispatch_event(WindowEvent::WindowActiveChanged(true));
    }

    /// Moves the attached window when the guide panel has come to lie under it.
    pub(crate) fn keep_guide_clear(&mut self) -> Result<(), String> {
        let Some(AttachedWindow { which, area }) = self.attached else {
            return Ok(());
        };
        if which.shown_window().is_none()
            || self
                .guide_area()
                .is_none_or(|guide| !guide.overlaps(area))
        {
            return Ok(());
        }
        let free = self.free_area(which)?;
        self.draw_at(which, free)
    }

    /// Moves the attached window off the main window's point `at`, so that it can be pressed.
    ///
    /// # Errors
    ///
    /// The window covers the point and has no other place.
    pub(crate) fn uncover(&mut self, at: (f32, f32)) -> Result<(), String> {
        let Some((which, area)) = self.way_for(at)? else {
            return Ok(());
        };
        self.draw_at(which, area)?;
        self.rec.hold(pacing::STAGE_HOLD)
    }

    /// Whether the attached window lies over the main window's point `at`.
    pub(crate) fn covered(&self, at: (f32, f32)) -> bool {
        !matches!(self.way_for(at), Ok(None))
    }

    /// The window in the video that lies over `at`, with the place it has to move to. A window
    /// the app has hidden is not drawn and covers nothing.
    fn way_for(&self, at: (f32, f32)) -> Result<Option<(SecondaryWindow, Rect)>, String> {
        let Some(AttachedWindow { which, area }) = self.attached else {
            return Ok(None);
        };
        if which.shown_window().is_none() {
            return Ok(None);
        }
        let moved = way_clear(
            FRAME,
            size_of(which)?,
            which.label(),
            area,
            self.guide_area(),
            at,
        )?;
        Ok(moved.map(|to| (which, to)))
    }

    /// Where the guide panel stands, when the guide is open and the panel has a size.
    fn guide_area(&self) -> Option<Rect> {
        if !self.ui.global::<GuideModel>().get_open() {
            return None;
        }
        let panel = self
            .view()
            .root
            .query_descendants()
            .match_inherits("GuidePanel")
            .find_first()?;
        let spot = Spot::of(&panel);
        (spot.w > 0.0 && spot.h > 0.0).then_some(Rect {
            x: spot.x,
            y: spot.y,
            w: spot.w,
            h: spot.h,
        })
    }

    /// The place of `which` that leaves the guide panel free.
    fn beside_guide(&self, size: &FilmSize) -> Option<Rect> {
        let keep: Vec<Rect> = self.guide_area().into_iter().collect();
        free_place(FRAME, size.wanted, size.least, &keep)
    }

    /// A place for `which` beside the guide panel; folds the side panel when that is what makes
    /// the room.
    fn free_area(&mut self, which: SecondaryWindow) -> Result<Rect, String> {
        let size = size_of(which)?;
        if let Some(area) = self.beside_guide(size) {
            return Ok(area);
        }
        if self.ui.global::<ParametersModel>().get_open() {
            // The window is taken out first, or it could lie over the fold button.
            self.detach_window();
            self.fold_side_panel()?;
            if let Some(area) = self.beside_guide(size) {
                return Ok(area);
            }
        }
        Err(format!(
            "no room for the {} window beside the guide panel",
            which.label()
        ))
    }

    /// Folds the side panel to its rail with its own button.
    pub(crate) fn fold_side_panel(&mut self) -> Result<(), String> {
        let fold = targets::role_label(
            &self.view(),
            "Fold the panel away to its rail: the picture takes the room",
            uiprobe::AccessibleRole::Button,
            None,
        )
        .ok_or("the fold button of the side panel is missing")?;
        self.click_and_invoke(&fold)?;
        pump(60);
        if self.ui.global::<ParametersModel>().get_open() {
            return Err("the fold button did not fold the side panel".into());
        }
        Ok(())
    }

    /// Sizes the window `which` to `area` and draws it there.
    fn draw_at(&mut self, which: SecondaryWindow, area: Rect) -> Result<(), String> {
        let gone = || format!("the {} window disappeared", which.label());
        match which {
            SecondaryWindow::Help => {
                let component = harness_support::help_window().ok_or_else(gone)?;
                self.attach_component(&component, which, area);
            }
            SecondaryWindow::Compare => {
                let component = harness_support::compare_window().ok_or_else(gone)?;
                self.attach_component(&component, which, area);
            }
            SecondaryWindow::RoughPlanner => {
                let component = harness_support::rough_planner_window().ok_or_else(gone)?;
                self.attach_component(&component, which, area);
            }
            SecondaryWindow::Locate => {
                let component = harness_support::locate_window().ok_or_else(gone)?;
                self.attach_component(&component, which, area);
            }
            SecondaryWindow::Rig => {
                let component = harness_support::rig_window().ok_or_else(gone)?;
                self.attach_component(&component, which, area);
            }
            SecondaryWindow::RoughColor => {
                let component = harness_support::rough_color_window().ok_or_else(gone)?;
                self.attach_component(&component, which, area);
            }
            SecondaryWindow::ColorPattern => {
                let component = harness_support::color_pattern_window().ok_or_else(gone)?;
                self.attach_component(&component, which, area);
            }
            SecondaryWindow::MaterialReference => {
                let component = harness_support::material_reference_window().ok_or_else(gone)?;
                self.attach_component(&component, which, area);
            }
            SecondaryWindow::Paths => {
                let component = harness_support::paths_window().ok_or_else(gone)?;
                self.attach_component(&component, which, area);
            }
        }
        Ok(())
    }

    /// Sizes `component` and draws it into the video.
    fn attach_component<C: ComponentHandle + 'static>(
        &mut self,
        component: &C,
        which: SecondaryWindow,
        area: Rect,
    ) {
        screenshot::set_window_size(component.window(), (pixels(area.w), pixels(area.h)), SCALE);
        // The system does this for a window that comes to the front. The layout for the new size
        // stands after the pump.
        component
            .window()
            .dispatch_event(WindowEvent::WindowActiveChanged(true));
        pump(60);
        self.rec.attach_window(component, (area.x, area.y));
        self.attached = Some(AttachedWindow { which, area });
    }
}
