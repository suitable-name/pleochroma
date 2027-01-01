//! Pointer, wheel and keys, through the window as a browser delivers them.

use std::time::Duration;

use slint::{
    ComponentHandle, LogicalPosition, SharedString,
    platform::{PointerEventButton, WindowEvent},
};
use uiprobe::{
    ElementHandle,
    keys::parse_chord,
    targeting::{Spot, scroll_into_view_plan},
    view::WindowView,
};

use super::Page;

/// A lookup of the elements a label names.
pub(super) trait Find: Fn(&WindowView, &str) -> Vec<ElementHandle> + Copy {}

impl<T: Fn(&WindowView, &str) -> Vec<ElementHandle> + Copy> Find for T {}

/// Within this two presses are a double click.
const DOUBLE_CLICK: Duration = Duration::from_millis(500);

/// Longer than [`DOUBLE_CLICK`].
const DOUBLE_CLICK_PAUSE_MS: u64 = 600;

/// How long a wheel scroll takes to come to rest. Longer than the 800 ms for which Slint
/// leaves the wheel with the scroll view that had it last: a turn near that place would
/// otherwise go to that view, not to the one under the pointer.
const WHEEL_MS: u64 = 900;

/// Where the wheel is turned, in from a scroll view's side edges: beside its controls, which
/// may take the wheel for themselves. The left side comes first: in a scroll view inside
/// another, a turn on the right, where the scroll bar lies, can move the outer one instead.
const SCROLL_EDGE: f32 = 3.0;

/// A wheel turn that reaches the top of any scroll view.
const TO_THE_TOP: f32 = 100_000.0;

/// How many half pages a search for an element goes down one scroll view.
const SEARCH_STEPS: u8 = 30;

/// The moves of a drag between its ends.
const DRAG_STEPS: u8 = 5;

/// Where to turn the wheel, and by how much in x and y, for what the vertical plan does not
/// cover: a view that cuts `spot` off at a side, or the list of a popup (its clip names no
/// scroll view). `None` when the spot can be clicked or nothing cuts it so.
fn wheel_for(spot: &Spot) -> Option<((f32, f32), (f32, f32))> {
    if spot.click_point().is_some() {
        return None;
    }
    spot.clips().iter().rev().find_map(|clip| {
        let view = clip.rect;
        let beside = spot.x < view.x || spot.x + spot.w > view.x + view.w;
        let above_or_below = spot.y < view.y || spot.y + spot.h > view.y + view.h;
        let toward = |cut: bool, to: f32, from: f32| if cut { to - from } else { 0.0 };
        let (cx, cy) = view.center();
        let delta_x = toward(beside, cx, spot.x + spot.w / 2.0);
        let delta_y = toward(
            above_or_below && clip.container.is_none(),
            cy,
            spot.y + spot.h / 2.0,
        );
        let turns = beside || (above_or_below && clip.container.is_none());
        turns.then_some(((view.x + SCROLL_EDGE, cy), (delta_x, delta_y)))
    })
}

impl Page {
    fn send(&self, event: WindowEvent) {
        self.ui().window().dispatch_event(event);
        self.settle();
    }

    /// Moves the pointer to `(x, y)`.
    pub fn pointer_move(&self, x: f32, y: f32) {
        self.send(WindowEvent::PointerMoved {
            position: LogicalPosition::new(x, y),
        });
    }

    /// Presses the left button at `(x, y)`.
    pub fn pointer_down(&self, x: f32, y: f32) {
        self.send(WindowEvent::PointerPressed {
            position: LogicalPosition::new(x, y),
            button: PointerEventButton::Left,
        });
    }

    /// Releases the left button at `(x, y)`.
    pub fn pointer_up(&self, x: f32, y: f32) {
        self.send(WindowEvent::PointerReleased {
            position: LogicalPosition::new(x, y),
            button: PointerEventButton::Left,
        });
    }

    /// Clicks at `(x, y)`: whatever is on top there takes it.
    pub fn click_at(&self, (x, y): (f32, f32)) {
        self.pointer_move(x, y);
        self.pointer_down(x, y);
        self.pointer_up(x, y);
    }

    /// Double-clicks at `point`: whatever is on top there takes it.
    pub fn double_click_at(&self, point: (f32, f32)) {
        // So that no click before this counts towards it.
        self.wait_ms(DOUBLE_CLICK_PAUSE_MS);
        self.click_interval.set(DOUBLE_CLICK);
        self.click_at(point);
        self.click_at(point);
        self.click_interval.set(Duration::ZERO);
    }

    /// The place [`Self::click`] would click for `label`.
    ///
    /// # Panics
    ///
    /// When not exactly one visible element is labelled so.
    #[must_use]
    pub fn place_of(&self, label: &str) -> (f32, f32) {
        self.point_of(label)
    }

    /// Clicks the element labelled `label`, scrolling to it where a scroll view hides it.
    ///
    /// # Panics
    ///
    /// When not exactly one visible element is labelled so.
    pub fn click(&self, label: &str) {
        self.click_at(self.point_of(label));
    }

    /// Opens the menu bar's menu `title`. The bar lies above everything, so of the elements
    /// with those words the topmost is its entry (a header button can show the same word).
    ///
    /// # Panics
    ///
    /// When nothing visible is labelled so.
    pub fn open_menu(&self, title: &str) {
        let top = self
            .click_points(title, WindowView::by_label)
            .into_iter()
            .min_by(|a, b| a.1.total_cmp(&b.1));
        self.click_at(top.unwrap_or_else(|| panic!("no menu is titled {title:?}")));
    }

    /// Clicks the control labelled `label`, passing over plain text with the same words.
    ///
    /// # Panics
    ///
    /// When not exactly one visible control is labelled so.
    pub fn click_control(&self, label: &str) {
        let points = self.points_or_scroll(label, Self::controls);
        match points.as_slice() {
            &[point] => self.click_at(point),
            _ => panic!(
                "{} visible controls are labelled {label:?}; the label lies {:?}",
                points.len(),
                self.places(label)
            ),
        }
    }

    /// Double-clicks the element labelled `label`.
    ///
    /// # Panics
    ///
    /// As [`Self::click`].
    pub fn double_click(&self, label: &str) {
        // The pause of [`Self::double_click_at`] comes first, so that what it lets happen
        // cannot move the element after its place was read.
        self.wait_ms(DOUBLE_CLICK_PAUSE_MS);
        self.double_click_at(self.point_of(label));
    }

    /// Clicks the only element with the id `id` (`Component::name`).
    ///
    /// # Panics
    ///
    /// When no element has the id or it is out of view.
    pub fn click_id(&self, id: &str) {
        self.click_at(self.point_of_id(id, 0));
    }

    /// Double-clicks the `nth` element (from 0) with the id `id`.
    ///
    /// # Panics
    ///
    /// When there are not that many or it is out of view.
    pub fn double_click_nth_id(&self, id: &str, nth: usize) {
        self.wait_ms(DOUBLE_CLICK_PAUSE_MS);
        self.double_click_at(self.point_of_id(id, nth));
    }

    /// Presses the left button at `from`, moves to `to` and releases it.
    pub fn drag(&self, from: (f32, f32), to: (f32, f32)) {
        self.pointer_move(from.0, from.1);
        self.pointer_down(from.0, from.1);
        for step in 1..=DRAG_STEPS {
            let part = f32::from(step) / f32::from(DRAG_STEPS);
            self.pointer_move(
                (to.0 - from.0).mul_add(part, from.0),
                (to.1 - from.1).mul_add(part, from.1),
            );
        }
        self.pointer_up(to.0, to.1);
    }

    /// Turns the wheel at `(x, y)`; a positive `delta_y` scrolls towards the top. Returns
    /// once the scrolling has come to rest.
    pub fn scroll(&self, x: f32, y: f32, delta_x: f32, delta_y: f32) {
        self.pointer_move(x, y);
        self.send(WindowEvent::PointerScrolled {
            position: LogicalPosition::new(x, y),
            delta_x,
            delta_y,
        });
        self.wait_ms(WHEEL_MS);
    }

    /// Scrolls until the first element labelled `label` is in view, where a scroll view
    /// hides it.
    ///
    /// # Panics
    ///
    /// When no element is labelled so.
    pub fn scroll_into_view(&self, label: &str) {
        self.bring_up(label, WindowView::by_label);
        let _ = Self::labelled(&self.view(), label);
    }

    /// Where the elements `find` returns for `label` can be clicked, as the window stands.
    fn click_points(&self, label: &str, find: impl Find) -> Vec<(f32, f32)> {
        let view = self.view();
        find(&view, label)
            .iter()
            .filter_map(|element| self.spot_in(&view, element).click_point())
            .collect()
    }

    /// [`Self::click_points`], after scrolling to them when none of them is in view.
    pub(super) fn points_or_scroll(&self, label: &str, find: impl Find) -> Vec<(f32, f32)> {
        let points = self.click_points(label, find);
        if !points.is_empty() {
            return points;
        }
        self.bring_up(label, find);
        self.click_points(label, find)
    }

    /// Scrolls the first element `find` returns for `label` into view, if there is one.
    pub(super) fn bring_up(&self, label: &str, find: impl Find) {
        // What is scrolled wholly out of a view is not among its elements.
        if find(&self.view(), label).is_empty() {
            self.search_scroll_views(label, find);
        }
        for turn in 0..10 {
            let view = self.view();
            let Some(first) = find(&view, label).into_iter().next() else {
                return;
            };
            let spot = self.spot_in(&view, &first);
            let Some((container, delta)) = scroll_into_view_plan(&spot) else {
                // The plan is vertical only and leaves a popup's list out.
                match wheel_for(&spot) {
                    Some(((x, y), (dx, dy))) => self.scroll(x, y, dx, dy),
                    None => return,
                }
                continue;
            };
            let (_, y) = container.center();
            let x = if turn % 2 == 0 {
                container.x + SCROLL_EDGE
            } else {
                container.x + container.w - SCROLL_EDGE
            };
            self.scroll(x, y, 0.0, delta);
        }
    }

    /// Turns the wheel over each scroll view in turn, from its top down and then from its left
    /// to its right, until `find` returns an element for `label`.
    fn search_scroll_views(&self, label: &str, find: impl Find) {
        let scrollers = self
            .view()
            .root
            .query_descendants()
            .match_inherits("Flickable")
            .find_all();
        for scroller in scrollers {
            let view = self.view();
            let Some(shown) = self.spot_in(&view, &scroller).visible_rect() else {
                continue;
            };
            let y = shown.y + shown.h / 2.0;
            let left = (shown.x + SCROLL_EDGE, y);
            let right = (shown.x + shown.w - SCROLL_EDGE, y);
            let down = (0.0, shown.h / 2.0);
            if self.search_along(label, find, left, down)
                || self.search_along(label, find, right, down)
                || self.search_along(label, find, left, (shown.w / 2.0, 0.0))
            {
                return;
            }
        }
    }

    /// Turns the wheel at `at` back to the start and then on by `step` until `find` returns an
    /// element for `label`; goes back to the start when it never does.
    fn search_along(&self, label: &str, find: impl Find, at: (f32, f32), step: (f32, f32)) -> bool {
        let back = |amount: f32| if amount > 0.0 { TO_THE_TOP } else { 0.0 };
        self.scroll(at.0, at.1, back(step.0), back(step.1));
        for _ in 0..SEARCH_STEPS {
            if !find(&self.view(), label).is_empty() {
                return true;
            }
            self.scroll(at.0, at.1, -step.0, -step.1);
        }
        self.scroll(at.0, at.1, back(step.0), back(step.1));
        false
    }

    fn key(&self, text: &SharedString, down: bool) {
        let text = text.clone();
        self.send(if down {
            WindowEvent::KeyPressed { text }
        } else {
            WindowEvent::KeyReleased { text }
        });
    }

    /// Presses a chord such as "Ctrl+Z", "F5" or "Return".
    ///
    /// # Panics
    ///
    /// When `chord` names no key.
    pub fn press(&self, chord: &str) {
        let chord = parse_chord(chord).expect("a chord the harness knows");
        let modifiers: Vec<SharedString> = chord
            .modifier_keys()
            .into_iter()
            .map(SharedString::from)
            .collect();
        for modifier in &modifiers {
            self.key(modifier, true);
        }
        self.key(&chord.text, true);
        self.key(&chord.text, false);
        for modifier in modifiers.iter().rev() {
            self.key(modifier, false);
        }
    }

    /// Types `text` into whatever has the keyboard focus.
    pub fn type_text(&self, text: &str) {
        let mut buffer = [0; 4];
        for character in text.chars() {
            let key = SharedString::from(&*character.encode_utf8(&mut buffer));
            self.key(&key, true);
            self.key(&key, false);
        }
    }
}
