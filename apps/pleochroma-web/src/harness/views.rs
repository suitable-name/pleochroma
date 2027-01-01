//! Places of the Solid view in window coordinates, and a drag that is held between moves.

use slint::ComponentHandle;
use uiprobe::view::WindowView;

use super::Page;
use crate::ManipulateModel;

/// How long a held drag rests after a move: longer than the timer that applies the queued
/// drag sample and than the polls that bring the design to the table and the form.
const DRAG_REST_MS: u64 = 120;

impl Page {
    /// The window position of a point of the Solid view, given in the view's own logical
    /// coordinates (the ones the view's models publish).
    ///
    /// # Panics
    ///
    /// When the Solid view is not on screen.
    #[must_use]
    pub fn view_point(&self, (x, y): (f32, f32)) -> (f32, f32) {
        let (left, top, _, _) = self.rect_of_id("SolidView::touch");
        (left + x, top + y)
    }

    /// Where the facet handles' shared anchor lies in the window.
    #[must_use]
    pub fn handle_anchor(&self) -> (f32, f32) {
        let model = self.ui().global::<ManipulateModel>();
        self.view_point((model.get_anchor_x(), model.get_anchor_y()))
    }

    /// Where the angle handle's tip lies in the window (also while it is not offered).
    #[must_use]
    pub fn angle_tip(&self) -> (f32, f32) {
        let model = self.ui().global::<ManipulateModel>();
        self.view_point((model.get_angle_tip_x(), model.get_angle_tip_y()))
    }

    /// Where the depth handle's tip lies in the window.
    #[must_use]
    pub fn depth_tip(&self) -> (f32, f32) {
        let model = self.ui().global::<ManipulateModel>();
        self.view_point((model.get_depth_tip_x(), model.get_depth_tip_y()))
    }

    /// Where the index handle's tip lies in the window.
    #[must_use]
    pub fn index_tip(&self) -> (f32, f32) {
        let model = self.ui().global::<ManipulateModel>();
        self.view_point((model.get_index_tip_x(), model.get_index_tip_y()))
    }

    /// Clicks the `nth` control (in drawing order, from 0) labelled `label`, where a form has
    /// the same label more than once.
    ///
    /// # Panics
    ///
    /// When there are not that many or it is out of view.
    pub fn click_nth_control(&self, label: &str, nth: usize) {
        // Searched for until there are that many: a later one can be scrolled wholly away.
        self.bring_up(label, move |view: &WindowView, label: &str| {
            Self::controls(view, label).into_iter().skip(nth).collect()
        });
        let view = self.view();
        let found = Self::controls(&view, label);
        let element = found
            .get(nth)
            .unwrap_or_else(|| panic!("{} controls are labelled {label:?}", found.len()));
        let point = self
            .spot_in(&view, element)
            .click_point()
            .unwrap_or_else(|| panic!("{label:?} number {nth} is scrolled out of view"));
        self.click_at(point);
    }

    /// Presses the left button at `at` and leaves it down.
    pub fn hold_at(&self, (x, y): (f32, f32)) {
        self.pointer_move(x, y);
        self.pointer_down(x, y);
    }

    /// Moves the held pointer to `at` and lets the drag sample apply.
    pub fn drag_to(&self, (x, y): (f32, f32)) {
        self.pointer_move(x, y);
        self.wait_ms(DRAG_REST_MS);
    }

    /// Releases the left button at `at`.
    pub fn release_at(&self, (x, y): (f32, f32)) {
        self.pointer_up(x, y);
        self.wait_ms(DRAG_REST_MS);
    }
}
