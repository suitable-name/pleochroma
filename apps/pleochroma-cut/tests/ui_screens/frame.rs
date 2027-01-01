//! The one place of the screenshot run that scrolls a scroll area and crops a picture.
//!
//! A scroll area is turned with the wheel over its right edge, under its scroll bar, so that no
//! control of the content takes the wheel. What a picture keeps of a window is a
//! [`Rect`] in logical pixels; the arithmetic of both is in the test support crate, where unit
//! tests run it.

use crate::{
    kit::Sc,
    support::{ElementHandle, WindowView, app::pump},
};
use pleochroma_cut_test_support::screen_rect::{self, NestedTurn, Rect, Turn};
use slint::{ComponentHandle, LogicalPosition, platform::WindowEvent};
use uiprobe::screenshot::Shot;

/// Room left above an element that was brought to the top of its area, in logical pixels.
const TOP_ROOM: f32 = 8.0;
/// How many turns of the wheel a search for an element may take.
const TURNS: usize = 40;

/// What the screenshot run does with a [`Rect`]: take it from an element and crop to it.
pub trait ScreenRect {
    /// The rectangle `element` covers in its window.
    fn of(element: &ElementHandle) -> Self;
    /// The part of `shot` this rectangle covers.
    fn crop(self, shot: &Shot) -> Shot;
}

impl ScreenRect for Rect {
    fn of(element: &ElementHandle) -> Self {
        let position = element.absolute_position();
        let size = element.size();
        Self {
            x: position.x,
            y: position.y,
            w: size.width,
            h: size.height,
        }
    }

    fn crop(self, shot: &Shot) -> Shot {
        shot.crop_logical(self.x, self.y, self.w, self.h)
    }
}

/// The first element below `view`'s root that is, or inherits, the component `name`.
#[must_use]
pub fn find_inherits(view: &WindowView, name: &str) -> Option<ElementHandle> {
    view.root
        .query_descendants()
        .match_inherits(name)
        .find_first()
}

/// The rectangle of a component, or an error naming it.
///
/// # Errors
///
/// The component is not on screen.
pub fn rect_of(view: &WindowView, component: &str) -> Result<Rect, String> {
    find_inherits(view, component)
        .map(|element| Rect::of(&element))
        .ok_or_else(|| format!("the component {component} is not on screen"))
}

/// The rectangle of the Design place's side panel: its tab row and the open tab.
///
/// # Errors
///
/// The panel is not on screen.
pub fn panel_rect(view: &WindowView) -> Result<Rect, String> {
    rect_of(view, "DesignPanel")
}

/// The picture and the side panel of the Design place as one rectangle.
///
/// # Errors
///
/// The picture or the panel is not on screen.
pub fn place_rect(view: &WindowView) -> Result<Rect, String> {
    Ok(rect_of(view, "SolidViewportView")?.union(panel_rect(view)?))
}

/// The card of a modal dialog: the largest element below the dialog's root that lies inside it
/// and is smaller than it in both directions (the root is the dimmed backdrop over the window).
/// Falls back to the root's own rectangle.
///
/// # Errors
///
/// The dialog is not on screen.
pub fn card_rect(view: &WindowView, component: &str) -> Result<Rect, String> {
    let root = find_inherits(view, component)
        .ok_or_else(|| format!("the dialog {component} is not on screen"))?;
    let outer = Rect::of(&root);
    let card = root
        .query_descendants()
        .find_all()
        .iter()
        .map(Rect::of)
        .filter(|r| {
            r.w > 40.0
                && r.h > 40.0
                && r.w < outer.w - 1.0
                && r.h < outer.h - 1.0
                && outer.holds(*r)
        })
        .max_by(|a, b| (a.w * a.h).total_cmp(&(b.w * b.h)));
    Ok(card.unwrap_or(outer))
}

/// The first element with exactly the label `label`: the target of a [`Pane::bring_to_top`].
pub fn heading(label: &str) -> impl Fn(&WindowView) -> Option<ElementHandle> {
    move |view| view.try_find(label)
}

/// Scrolls the side panel until the header of the Stone tab's card `card` is at the top of it,
/// and returns the panel's rectangle and the header's.
///
/// # Errors
///
/// The side panel is not on screen, or the card does not come into view.
pub fn stone_card_to_top(sc: &Sc<'_, '_>, card: &str) -> Result<(Rect, Rect), String> {
    let ui = sc.ui();
    let pane = Pane::largest_in(&ui, "MainWindow", "ParametersPanel")?;
    let header = pane.bring_to_top(&format!("the card {card:?}"), heading(card))?;
    pump(300);
    Ok((panel_rect(&sc.view())?, header))
}

/// A scroll area of a window: turns the wheel over its right edge and says what of an element
/// shows.
pub struct Pane<'a, C: ComponentHandle> {
    window: &'a C,
    name: &'a str,
    area: ElementHandle,
}

impl<'a, C: ComponentHandle> Pane<'a, C> {
    /// The scroll area with the element id `id` in the window `name`.
    ///
    /// # Errors
    ///
    /// The area is not on screen.
    pub fn by_id(window: &'a C, name: &'a str, id: &str) -> Result<Self, String> {
        Self::by_id_below(window, name, &WindowView::of(name, window).root, id)
    }

    /// The scroll area `id` inside a particular component instance.
    ///
    /// # Errors
    ///
    /// The scoped scroll area is not on screen.
    pub fn by_id_below(
        window: &'a C,
        name: &'a str,
        root: &ElementHandle,
        id: &str,
    ) -> Result<Self, String> {
        let area = root
            .query_descendants()
            .match_id(id)
            .find_first()
            .ok_or_else(|| format!("the scroll area {id} is not on screen"))?;
        Ok(Self { window, name, area })
    }

    /// The largest `ScrollView` below the component `component` in the window `name`.
    ///
    /// # Errors
    ///
    /// The component is not on screen, or holds no scroll area.
    pub fn largest_in(window: &'a C, name: &'a str, component: &str) -> Result<Self, String> {
        let area = find_inherits(&WindowView::of(name, window), component)
            .ok_or_else(|| format!("the component {component} is not on screen"))?
            .query_descendants()
            .match_inherits("ScrollView")
            .find_all()
            .into_iter()
            .max_by(|a, b| {
                let (first, second) = (a.size(), b.size());
                (first.width * first.height).total_cmp(&(second.width * second.height))
            })
            .ok_or_else(|| format!("the component {component} has no scroll area"))?;
        Ok(Self { window, name, area })
    }

    /// The window of the area as it is now.
    #[must_use]
    pub fn view(&self) -> WindowView {
        WindowView::of(self.name, self.window)
    }

    /// The area, cut to the window.
    #[must_use]
    pub fn rect(&self) -> Rect {
        let (width, height) = self.view().size;
        let window = Rect {
            x: 0.0,
            y: 0.0,
            w: width,
            h: height,
        };
        Rect::of(&self.area).common(window).unwrap_or(Rect {
            x: 0.0,
            y: 0.0,
            w: 0.0,
            h: 0.0,
        })
    }

    /// Elements inside this scroll area.
    #[must_use]
    pub fn contents(&self) -> Vec<ElementHandle> {
        self.area.query_descendants().find_all()
    }

    /// Turns the wheel over the area by `down` pixels; positive scrolls towards the end.
    pub fn wheel(&self, down: f32) {
        self.wheel_in(down, self.rect());
    }

    /// Turns the wheel in the portion of the area inside its parent's clip.
    pub fn wheel_in(&self, down: f32, visible: Rect) {
        let position = LogicalPosition::new(
            (visible.right() - 5.0).max(visible.center().0),
            visible.center().1,
        );
        let window = self.window.window();
        window.dispatch_event(WindowEvent::PointerMoved { position });
        window.dispatch_event(WindowEvent::PointerScrolled {
            position,
            delta_x: 0.0,
            delta_y: -down,
        });
        pump(200);
    }

    /// Finds an element that is not yet exposed, looking in both scroll directions.
    ///
    /// # Errors
    ///
    /// The named element never appears in this scroll area.
    pub fn discover<T>(
        &self,
        what: &str,
        find: impl Fn() -> Option<T>,
    ) -> Result<T, String> {
        for direction in [1.0, -1.0] {
            for _ in 0..TURNS {
                if let Some(found) = find() {
                    return Ok(found);
                }
                let visible = self.rect();
                if visible.h <= 0.0 || visible.w <= 0.0 {
                    return Err(format!("cannot look for {what} in the clipped scroll area {visible:?}"));
                }
                self.wheel_in(direction * visible.h / 2.0, visible);
            }
        }
        find().ok_or_else(|| format!("{what} did not appear while scrolling {:?}", self.rect()))
    }

    /// Discovers the pieces of a nested group that may be missing from the clipped UI tree.
    ///
    /// # Errors
    ///
    /// The group never appears, or there is not enough room in the two panes.
    pub fn discover_nested(
        &self,
        inner: &Self,
        minimum_height: f32,
        caption: impl Fn(&WindowView) -> Option<Rect>,
        group: impl Fn(&WindowView) -> Result<Option<Rect>, String>,
    ) -> Result<(), String> {
        for forward in [true, false] {
            let mut last = None;
            for _ in 0..TURNS {
                let view = self.view();
                if group(&view)?.is_some() {
                    return Ok(());
                }
                let outer_rect = self.rect();
                let inner_rect = Rect::of(&inner.area);
                let heading = caption(&view);
                let geometry = (outer_rect, inner_rect, heading);
                let describe = |reason| {
                    format!("{reason}; outer {outer_rect:?}, inner {inner_rect:?}, caption {heading:?}")
                };
                let next = screen_rect::next_nested_discovery_turn(
                    outer_rect, inner_rect, heading, minimum_height, forward,
                )
                .map_err(describe)?;
                let turn = match (last, heading) {
                    (Some((previous, NestedTurn::Inner { .. })), Some(caption))
                        if previous == geometry =>
                    {
                        let band = Rect { h: minimum_height.max(caption.h), ..caption };
                        let down = screen_rect::outer_turn_at_inner_limit(outer_rect, inner_rect, band)
                            .ok_or_else(|| describe("the inner scroll cannot reveal the tilt rows"))?;
                        NestedTurn::Outer(down)
                    }
                    (Some((previous, NestedTurn::Outer(_))), _) if previous == geometry => {
                        return Err(describe("the outer scroll cannot expose the figures pane"));
                    }
                    _ => next,
                };
                last = Some((geometry, turn));
                match turn {
                    NestedTurn::Outer(down) => self.wheel_in(down, outer_rect),
                    NestedTurn::Inner { down, visible } => inner.wheel_in(down, visible),
                    NestedTurn::Shown => return Err(describe("the figures still have missing rows")),
                }
            }
        }
        if group(&self.view())?.is_some() {
            Ok(())
        } else {
            Err("the tilt caption and three rows never appeared in the comparison scroll areas".to_owned())
        }
    }

    /// Reveals the complete group in a nested pane, using only the visible clip for wheel input.
    ///
    /// # Errors
    ///
    /// The group is absent, does not fit, or cannot be reached by scrolling.
    pub fn reveal_nested(
        &self,
        inner: &Self,
        group: impl Fn(&WindowView) -> Result<Rect, String>,
    ) -> Result<(), String> {
        let mut previous = None;
        for _ in 0..TURNS {
            let outer_rect = self.rect();
            let inner_rect = Rect::of(&inner.area);
            let group_rect = group(&self.view())?;
            let geometry = (outer_rect, inner_rect, group_rect);
            let describe = |reason| {
                format!("{reason}; outer {outer_rect:?}, inner {inner_rect:?}, figures {group_rect:?}")
            };
            let next =
                screen_rect::next_nested_turn(outer_rect, inner_rect, group_rect).map_err(describe)?;
            let turn = match previous {
                Some((last, NestedTurn::Inner { .. })) if last == geometry => {
                    let down = screen_rect::outer_turn_at_inner_limit(outer_rect, inner_rect, group_rect)
                        .ok_or_else(|| describe("the inner comparison scroll stopped moving"))?;
                    NestedTurn::Outer(down)
                }
                Some((last, _)) if last == geometry && next != NestedTurn::Shown => {
                    return Err(describe("the outer comparison scroll stopped moving"));
                }
                _ => next,
            };
            previous = Some((geometry, turn));
            match turn {
                NestedTurn::Outer(down) => self.wheel_in(down, outer_rect),
                NestedTurn::Inner { down, visible } => inner.wheel_in(down, visible),
                NestedTurn::Shown => return Ok(()),
            }
        }
        Err("the figures of the comparison did not come into view after scrolling".to_owned())
    }

    /// The part of `of` that shows in the area.
    #[must_use]
    pub fn visible(&self, of: Rect) -> Option<Rect> {
        of.common(self.rect())
    }

    /// Scrolls until the element `find` gives stands at the top of the area, or the content
    /// ends, and returns its rectangle.
    ///
    /// # Errors
    ///
    /// The element, called `what`, does not come into view.
    pub fn bring_to_top(
        &self,
        what: &str,
        find: impl Fn(&WindowView) -> Option<ElementHandle>,
    ) -> Result<Rect, String> {
        let look = || find(&self.view()).map(|element| Rect::of(&element));
        let mut last_top = None;
        for _ in 0..TURNS {
            let seen = look();
            match screen_rect::next_turn(self.rect(), seen, last_top, TOP_ROOM) {
                Turn::Stop => break,
                Turn::Wheel(down) => {
                    last_top = seen.map(|element| element.y);
                    self.wheel(down);
                }
            }
        }
        screen_rect::in_place(what, look(), self.rect(), TOP_ROOM)
    }
}
