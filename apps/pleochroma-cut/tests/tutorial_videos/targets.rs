//! Looks a target or a control up on screen. The table of the guide targets is in the app
//! library (`harness_lessons::targets`).

use crate::{
    debug_log,
    support::{ElementHandle, WindowView},
};
use pleochroma_cut::{MainWindow, harness_effects::screen::Rect, harness_lessons::targets};
use uiprobe::AccessibleRole;

pub use targets::Query;

/// A rectangle on screen in logical pixels, with the element it came from (a group has none).
#[derive(Clone)]
pub struct Spot {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width.
    pub w: f32,
    /// Height.
    pub h: f32,
    /// The element, when the spot is one element.
    pub handle: Option<ElementHandle>,
}

impl From<Rect> for Spot {
    fn from(rect: Rect) -> Self {
        Self {
            x: rect.x,
            y: rect.y,
            w: rect.w,
            h: rect.h,
            handle: None,
        }
    }
}

impl Spot {
    /// The rectangle of the spot, without its element.
    #[must_use]
    pub const fn rect(&self) -> Rect {
        Rect {
            x: self.x,
            y: self.y,
            w: self.w,
            h: self.h,
        }
    }

    /// The rectangle `element` covers.
    #[must_use]
    pub fn of(element: &ElementHandle) -> Self {
        let position = element.absolute_position();
        let size = element.size();
        Self {
            x: position.x,
            y: position.y,
            w: size.width,
            h: size.height,
            handle: Some(element.clone()),
        }
    }

    /// The centre.
    #[must_use]
    pub fn center(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    /// The smallest rectangle holding both (without an element).
    #[must_use]
    pub fn union(&self, other: &Self) -> Self {
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        Self {
            x,
            y,
            w: (self.x + self.w).max(other.x + other.w) - x,
            h: (self.y + self.h).max(other.y + other.h) - y,
            handle: None,
        }
    }

    /// Whether the rectangle is big enough to be a control and its centre is inside a window of
    /// `window` logical pixels.
    pub(crate) fn usable(&self, window: (f32, f32)) -> bool {
        let (cx, cy) = self.center();
        self.w >= 2.0 && self.h >= 2.0 && cx >= 0.0 && cy >= 0.0 && cx <= window.0 && cy <= window.1
    }

    /// Returns this spot clipped to a known viewport and the window bounds.
    pub(crate) fn clipped_to(&self, viewport: &Self, window: (f32, f32)) -> Option<Self> {
        let left = self.x.max(viewport.x).max(0.0);
        let top = self.y.max(viewport.y).max(0.0);
        let right = (self.x + self.w).min(viewport.x + viewport.w).min(window.0);
        let bottom = (self.y + self.h).min(viewport.y + viewport.h).min(window.1);
        (right - left >= 2.0 && bottom - top >= 2.0).then(|| Self {
            x: left,
            y: top,
            w: right - left,
            h: bottom - top,
            handle: self.handle.clone(),
        })
    }
}

/// What looking up a target found.
pub enum Resolved {
    /// The target is on screen here.
    Found(Spot),
    /// The name has no table entry.
    Unmapped,
    /// The entry's queries found nothing visible; carries the row's `drawn_in` (the `ui/` files
    /// that draw the outline), which the failure message names.
    NotOnScreen(&'static [&'static str]),
}

/// Looks `target` up in the table and on screen.
#[must_use]
pub fn resolve(ui: &MainWindow, view: &WindowView, target: &str) -> Resolved {
    let Some(entry) = targets::target(target) else {
        return Resolved::Unmapped;
    };
    entry
        .queries
        .iter()
        .find_map(|query| run_with(ui, view, query))
        .map_or(Resolved::NotOnScreen(entry.drawn_in), Resolved::Found)
}

/// The first usable element among `elements`.
fn first_usable(elements: &[ElementHandle], window: (f32, f32)) -> Option<Spot> {
    elements
        .iter()
        .map(Spot::of)
        .find(|spot| spot.usable(window))
}

/// `elements` without the guide panel's own text, when a control outside it carries the label
/// too.
///
/// The guide panel shows the lesson's title and the step's title as plain text. A lesson called
/// "Auto-Solve" or "Variants" would otherwise answer the lookup of the control of that name, and
/// the click would land on the panel.
#[must_use]
pub fn without_guide_text(view: &WindowView, elements: Vec<ElementHandle>) -> Vec<ElementHandle> {
    let panels: Vec<Spot> = view
        .root
        .query_descendants()
        .match_inherits("GuidePanel")
        .find_all()
        .iter()
        .map(Spot::of)
        .collect();
    if panels.is_empty() {
        return elements;
    }
    let guide_text = |element: &ElementHandle| {
        let (x, y) = Spot::of(element).center();
        element.accessible_role() == Some(AccessibleRole::Text)
            && panels.iter().any(|panel| {
                x >= panel.x && x <= panel.x + panel.w && y >= panel.y && y <= panel.y + panel.h
            })
    };
    if elements.iter().all(&guide_text) {
        return elements;
    }
    elements
        .into_iter()
        .filter(|element| !guide_text(element))
        .collect()
}

/// Runs one query.
#[must_use]
pub fn run(view: &WindowView, query: &Query) -> Option<Spot> {
    let found = run_query(view, query);
    debug_log::lookup("query", query, found.as_ref());
    found
}

/// Runs one query and moves a control inside an open popup window from the popup's own
/// coordinates into the main window's, the way a pointer click reaches it.
#[must_use]
pub fn run_with(ui: &MainWindow, view: &WindowView, query: &Query) -> Option<Spot> {
    run(view, query).map(|spot| crate::popup_geometry::map_to_window(ui, spot))
}

fn run_query(view: &WindowView, query: &Query) -> Option<Spot> {
    let window = view.size;
    match *query {
        Query::Id(id) => first_usable(
            &view.root.query_descendants().match_id(id).find_all(),
            window,
        ),
        Query::Label(label) => {
            first_usable(&without_guide_text(view, view.by_label(label)), window)
        }
        Query::FileButton => file_button(view),
        Query::LabelStart(prefix) => label_starting(&view.root, prefix, window),
        Query::Tab(label) => {
            let wanted = label.to_owned();
            first_usable(
                &view
                    .root
                    .query_descendants()
                    .match_accessible_role(AccessibleRole::Tab)
                    .match_predicate(move |e| e.accessible_label().is_some_and(|l| l == wanted))
                    .find_all(),
                window,
            )
        }
        Query::Inherits(name) => first_usable(
            &view
                .root
                .query_descendants()
                .match_inherits(name)
                .find_all(),
            window,
        ),
        Query::Within(container, label) => {
            let wanted = container.to_owned();
            let parent = view
                .root
                .query_descendants()
                .match_predicate(move |e| e.accessible_label().is_some_and(|l| l == wanted))
                .find_first()?;
            label_below(&parent, label, window)
        }
        Query::InComponent(component, label) => {
            let parent = view
                .root
                .query_descendants()
                .match_inherits(component)
                .find_first()?;
            label_below(&parent, label, window)
        }
        Query::Group(members) => members
            .iter()
            .filter_map(|member| run(view, member))
            .reduce(|a, b| a.union(&b)),
        Query::DockTab(tab) => dock_tab_button(view, tab),
    }
}

/// Finds the editable widget itself, never its adjacent `FieldCaption` text.
#[must_use]
pub fn text_input(view: &WindowView, label: &str) -> Option<Spot> {
    let found = view
        .root
        .query_descendants()
        .match_accessible_role(AccessibleRole::TextInput)
        .find_all()
        .into_iter()
        .filter(|element| element.accessible_label().is_some_and(|name| name == label))
        .map(|element| Spot::of(&element))
        .find(|spot| spot.usable(view.size));
    debug_log::lookup("text input", &label, found.as_ref());
    found
}

/// The first visible element with exactly this accessible label.
#[must_use]
pub fn run_label(view: &WindowView, label: &str) -> Option<Spot> {
    let found = first_usable(&without_guide_text(view, view.by_label(label)), view.size);
    debug_log::lookup("label", &label, found.as_ref());
    found
}

/// Finds a control by its real accessible role and exact label, optionally beneath a named
/// component. `run_label` remains available for instructional text and legacy queries.
#[must_use]
pub fn role_label(
    view: &WindowView,
    label: &str,
    role: AccessibleRole,
    scope: Option<&str>,
) -> Option<Spot> {
    let root = if let Some(scope) = scope {
        view.root
            .query_descendants()
            .match_inherits(scope)
            .find_first()?
    } else {
        view.root.clone()
    };
    let wanted = label.to_owned();
    let found = root
        .query_descendants()
        .match_accessible_role(role)
        .match_predicate(move |element| {
            element
                .accessible_label()
                .is_some_and(|name| name == wanted)
                && element.accessible_enabled() != Some(false)
        })
        .find_all()
        .iter()
        .map(Spot::of)
        .find(|spot| spot.usable(view.size));
    debug_log::lookup("role and label", &(role, label), found.as_ref());
    found
}

/// The first visible element whose accessible label starts with `prefix`.
#[must_use]
pub fn run_label_start(view: &WindowView, prefix: &str) -> Option<Spot> {
    let found = label_starting(&view.root, prefix, view.size);
    debug_log::lookup("label start", &prefix, found.as_ref());
    found
}

/// The menu item `label` of the open File menu.
#[must_use]
pub fn menu_item(ui: &MainWindow, view: &WindowView, label: &'static str) -> Option<Spot> {
    run_with(ui, view, &Query::Within("File Menu", label))
}

/// The File button of the command bar.
#[must_use]
pub fn file_button(view: &WindowView) -> Option<Spot> {
    // Both the native menu bar and the editor command bar expose "File".
    // Only this component owns the in-window "File Menu" queried above.
    view.root
        .query_descendants()
        .match_inherits("FileMenu")
        .find_all()
        .into_iter()
        .find_map(|menu| {
            let buttons = menu
                .query_descendants()
                .match_accessible_role(AccessibleRole::Button)
                .match_predicate(|element| {
                    element
                        .accessible_label()
                        .is_some_and(|label| label == "File")
                })
                .find_all();
            first_usable(&buttons, view.size)
        })
}

mod label;
mod pills;

use label::{label_below, label_starting};
pub use label::{run_label_in, run_label_start_in};
pub use pills::{
    design_pill, dock_tab_button, hide_library_button, inspector_tab_pill, show_library_button,
    solid_view_mode_pill,
};
