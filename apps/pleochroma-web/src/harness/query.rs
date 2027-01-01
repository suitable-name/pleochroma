//! Finding elements and reading what they show.

use slint::{
    ComponentHandle,
    private_unstable_api::re_exports::{AccessibleStringProperty, ItemRc, WindowInner},
};
use uiprobe::{
    AccessibleRole, ElementHandle,
    targeting::Spot,
    view::{WindowView, geometry::distinct_indices},
};

use super::Page;
use crate::AppModel;

/// How many labels a failed lookup lists.
const LABELS_LISTED: usize = 400;

/// `elements` without those that lie inside another one (a button and its caption).
fn distinct(mut elements: Vec<ElementHandle>) -> Vec<ElementHandle> {
    let rects: Vec<_> = elements
        .iter()
        .map(|element| Spot::of(element).rect())
        .collect();
    let keep = distinct_indices(&rects);
    let mut at = 0;
    elements.retain(|_| {
        let kept = keep.contains(&at);
        at += 1;
        kept
    });
    elements
}

/// The label of `wanted` when it lies at or below `item`: its own, else that of the nearest
/// element around it (`carried`), else empty.
fn label_towards(item: &ItemRc, wanted: &ItemRc, carried: Option<String>) -> Option<String> {
    let carried = item
        .accessible_string_property(AccessibleStringProperty::Label)
        .map(|label| label.to_string())
        .filter(|label| !label.is_empty())
        .or(carried);
    if item == wanted {
        return Some(carried.unwrap_or_default());
    }
    let mut child = item.first_child();
    while let Some(next) = child {
        if let Some(found) = label_towards(&next, wanted, carried.clone()) {
            return Some(found);
        }
        child = next.next_sibling();
    }
    None
}

impl Page {
    /// The accessible label of the element that has the keyboard, `None` when nothing has it
    /// (an element that was removed has it no longer).
    #[must_use]
    pub fn focused_label(&self) -> Option<String> {
        let inner = WindowInner::from_pub(self.ui().window());
        let focused = inner.focus_item.borrow().upgrade()?;
        let mut roots: Vec<ItemRc> = inner
            .active_popups()
            .iter()
            .map(|popup| ItemRc::new_root(popup.component.clone()))
            .collect();
        roots.push(ItemRc::new_root(inner.component()));
        roots
            .iter()
            .find_map(|root| label_towards(root, &focused, None))
    }

    pub(super) fn view(&self) -> WindowView {
        WindowView::of("AppWindow", self.ui())
    }

    /// The labels that look like `label`, else the first ones of the window.
    fn similar_labels(view: &WindowView, label: &str) -> Vec<String> {
        let wanted = label.to_lowercase();
        let word = wanted.split_whitespace().next().unwrap_or_default();
        let all = view.labels();
        let similar: Vec<String> = all
            .iter()
            .filter(|other| other.to_lowercase().contains(word))
            .cloned()
            .collect();
        if similar.is_empty() {
            all.into_iter().take(LABELS_LISTED).collect()
        } else {
            similar
        }
    }

    /// The elements labelled `label`.
    pub(super) fn labelled(view: &WindowView, label: &str) -> Vec<ElementHandle> {
        let found = distinct(view.by_label(label));
        assert!(
            !found.is_empty(),
            "no element is labelled {label:?}; there are {:?}",
            Self::similar_labels(view, label)
        );
        found
    }

    /// The only element labelled `label`.
    fn only(&self, label: &str) -> ElementHandle {
        if self.view().by_label(label).is_empty() {
            self.bring_up(label, WindowView::by_label);
        }
        let view = self.view();
        let mut found = Self::labelled(&view, label);
        assert_eq!(found.len(), 1, "several elements are labelled {label:?}");
        found.remove(0)
    }

    /// Where to click the one visible element labelled `label`.
    pub(super) fn point_of(&self, label: &str) -> (f32, f32) {
        let points = self.points_or_scroll(label, |view: &WindowView, label: &str| {
            distinct(view.by_label(label))
        });
        match points.as_slice() {
            [point] => *point,
            [] => {
                let _ = Self::labelled(&self.view(), label);
                panic!(
                    "{label:?} is scrolled out of view; it lies {:?}",
                    self.places(label)
                )
            }
            _ => panic!("several visible elements are labelled {label:?}"),
        }
    }

    /// Where to click the `nth` element (in drawing order, from 0) with the id `id`
    /// (`Component::name`).
    pub(super) fn point_of_id(&self, id: &str, nth: usize) -> (f32, f32) {
        let view = self.view();
        let found = Self::with_id(&view, id);
        let element = found
            .get(nth)
            .unwrap_or_else(|| panic!("{} elements have the id {id:?}", found.len()));
        self.spot_in(&view, element)
            .click_point()
            .unwrap_or_else(|| panic!("{id:?} number {nth} is scrolled out of view"))
    }

    fn with_id(view: &WindowView, id: &str) -> Vec<ElementHandle> {
        view.root.query_descendants().match_id(id).find_all()
    }

    /// Where the only element with the id `id` lies in the window, as
    /// `(x, y, width, height)`.
    ///
    /// # Panics
    ///
    /// When not exactly one element has the id.
    #[must_use]
    pub fn rect_of_id(&self, id: &str) -> (f32, f32, f32, f32) {
        let view = self.view();
        let found = Self::with_id(&view, id);
        assert_eq!(found.len(), 1, "elements with the id {id:?}");
        let spot = self.spot_in(&view, &found[0]);
        (spot.x, spot.y, spot.w, spot.h)
    }

    /// Where each element labelled `label` lies in the window, as `(x, y, width, height)`, in
    /// drawing order.
    #[must_use]
    pub fn rects_of(&self, label: &str) -> Vec<(f32, f32, f32, f32)> {
        let view = self.view();
        view.by_label(label)
            .iter()
            .map(|element| {
                let spot = self.spot_in(&view, element);
                (spot.x, spot.y, spot.w, spot.h)
            })
            .collect()
    }

    /// Where each element labelled `label` lies, what of it shows and what clips it, one
    /// line each: for a diagnostic.
    #[must_use]
    pub fn places(&self, label: &str) -> Vec<String> {
        let view = self.view();
        view.by_label(label)
            .iter()
            .map(|element| {
                let spot = self.spot_in(&view, element);
                let clips: Vec<_> = spot
                    .clips()
                    .iter()
                    .map(|clip| (clip.rect, clip.container.is_some()))
                    .collect();
                format!(
                    "at {:?} shows {:?} clicks {:?} clips {clips:?}",
                    spot.rect(),
                    spot.visible_rect(),
                    spot.click_point(),
                )
            })
            .collect()
    }

    /// Whether some element is labelled `label`.
    #[must_use]
    pub fn has(&self, label: &str) -> bool {
        !self.view().by_label(label).is_empty()
    }

    /// How many visible elements are labelled `label` (none is no failure).
    #[must_use]
    pub fn count(&self, label: &str) -> usize {
        distinct(self.view().by_label(label)).len()
    }

    /// Every accessible label of the window, in drawing order.
    #[must_use]
    pub fn labels(&self) -> Vec<String> {
        self.view().labels()
    }

    /// Whether some element with the id `id` is there.
    #[must_use]
    pub fn has_id(&self, id: &str) -> bool {
        !Self::with_id(&self.view(), id).is_empty()
    }

    /// The text of the only element with the id `id`.
    ///
    /// # Panics
    ///
    /// When not exactly one element has the id.
    #[must_use]
    pub fn text_of(&self, id: &str) -> String {
        let view = self.view();
        let found = Self::with_id(&view, id);
        assert_eq!(found.len(), 1, "elements with the id {id:?}");
        found[0].accessible_label().unwrap_or_default().to_string()
    }

    /// The value of the only element labelled `label` (a text field is found by its
    /// placeholder).
    ///
    /// # Panics
    ///
    /// When not exactly one element is labelled so.
    #[must_use]
    pub fn value_of(&self, label: &str) -> String {
        self.only(label)
            .accessible_value()
            .unwrap_or_default()
            .to_string()
    }

    /// The accessible description of the only element labelled `label`, empty when it has none.
    ///
    /// # Panics
    ///
    /// When not exactly one element is labelled so.
    #[must_use]
    pub fn description_of(&self, label: &str) -> String {
        self.only(label)
            .accessible_description()
            .unwrap_or_default()
            .to_string()
    }

    /// The accessible descriptions of every element labelled `label` that has one, in drawing
    /// order: for a label that two controls share.
    #[must_use]
    pub fn descriptions_of(&self, label: &str) -> Vec<String> {
        self.view()
            .by_label(label)
            .iter()
            .filter_map(uiprobe::ElementHandle::accessible_description)
            .map(|description| description.to_string())
            .collect()
    }

    /// How far down the window the only element labelled `label` begins.
    ///
    /// # Panics
    ///
    /// When not exactly one element is labelled so.
    #[must_use]
    pub fn top_of(&self, label: &str) -> f32 {
        let element = self.only(label);
        let inside = element.absolute_position().y;
        inside + self.popup_offset(&element).map_or(0.0, |(_, down)| down)
    }

    /// Whether the only element labelled `label` accepts input.
    ///
    /// # Panics
    ///
    /// When not exactly one element is labelled so.
    #[must_use]
    pub fn is_enabled(&self, label: &str) -> bool {
        self.only(label).accessible_enabled() != Some(false)
    }

    /// The controls labelled `label`: the elements with that label that are not plain text
    /// (a field's caption often repeats its label).
    pub(super) fn controls(view: &WindowView, label: &str) -> Vec<ElementHandle> {
        distinct(
            view.by_label(label)
                .into_iter()
                .filter(|element| element.accessible_role() != Some(AccessibleRole::Text))
                .collect(),
        )
    }

    /// Whether a control labelled `label` accepts input; `None` when there is no such control.
    #[must_use]
    pub fn control_enabled(&self, label: &str) -> Option<bool> {
        self.controls_enabled(&[label]).pop().flatten()
    }

    /// [`Self::control_enabled`] of every label of `labels`, read from one view of the window.
    #[must_use]
    pub fn controls_enabled(&self, labels: &[&str]) -> Vec<Option<bool>> {
        let view = self.view();
        labels
            .iter()
            .map(|label| {
                let found = Self::controls(&view, label);
                (!found.is_empty()).then(|| {
                    found
                        .iter()
                        .any(|element| element.accessible_enabled() != Some(false))
                })
            })
            .collect()
    }

    /// For every label of `labels` how many controls carry it and how many of those accept
    /// input, read from one view of the window.
    #[must_use]
    pub fn control_counts(&self, labels: &[&str]) -> Vec<(usize, usize)> {
        let view = self.view();
        labels
            .iter()
            .map(|label| {
                let found = Self::controls(&view, label);
                let enabled = found
                    .iter()
                    .filter(|element| element.accessible_enabled() != Some(false))
                    .count();
                (found.len(), enabled)
            })
            .collect()
    }

    /// The accessible value of the only control labelled `label`, empty when it has none.
    ///
    /// A caption that repeats the label is not counted.
    ///
    /// # Panics
    ///
    /// When not exactly one control is labelled so.
    #[must_use]
    pub fn control_value(&self, label: &str) -> String {
        let found = Self::controls(&self.view(), label);
        assert_eq!(found.len(), 1, "not one control is labelled {label:?}");
        found[0].accessible_value().unwrap_or_default().to_string()
    }

    /// Whether a text field has the keyboard focus, as the app sees it.
    #[must_use]
    pub fn focused(&self) -> bool {
        self.ui().global::<AppModel>().get_text_focus()
    }
}
