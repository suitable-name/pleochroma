//! What a route means by "the control": an accessible label and role, and where to look.

use crate::harness_support::SecondaryWindow;
use uiprobe::{AccessibleRole, ElementHandle, view::WindowView};

/// Where the control is looked for.
#[derive(Clone, Copy, Debug)]
enum Scope<'a> {
    /// The whole window, popups included.
    Window,
    /// Inside a component of this type.
    Component(&'a str),
    /// Inside the element with this accessible label.
    Labelled(&'a str),
    /// The components of this type themselves.
    Itself(&'a str),
}

/// The control a route wants. Without [`Control::role`] any clickable role matches; a disabled
/// control never does.
#[derive(Clone, Copy, Debug)]
pub struct Control<'a> {
    label: &'a str,
    prefix: bool,
    unlabelled: bool,
    role: Option<AccessibleRole>,
    kind: Option<&'a str>,
    id: Option<&'a str>,
    scope: Scope<'a>,
    window: Option<SecondaryWindow>,
}

impl<'a> Control<'a> {
    /// The control with exactly the accessible label `label`.
    #[must_use]
    pub const fn named(label: &'a str) -> Self {
        Self {
            label,
            prefix: false,
            unlabelled: false,
            role: None,
            kind: None,
            id: None,
            scope: Scope::Window,
            window: None,
        }
    }

    /// The control whose accessible label starts with `label`.
    #[must_use]
    pub const fn starting(label: &'a str) -> Self {
        let mut control = Self::named(label);
        control.prefix = true;
        control
    }

    /// The element whose id ends in `id`, whatever its label and role (a pointer surface such
    /// as `SolidViewportView::drag_area`, a slider's `Slider::thumb`).
    #[must_use]
    pub const fn element(id: &'a str) -> Self {
        let mut control = Self::named(id);
        control.unlabelled = true;
        control.id = Some(id);
        control
    }

    /// A component of type `component` itself (a panel, a gallery: its bounds).
    #[must_use]
    pub const fn component(component: &'a str) -> Self {
        let mut control = Self::named(component);
        control.unlabelled = true;
        control.scope = Scope::Itself(component);
        control
    }

    /// Only a control of accessible role `role` (a text field is [`AccessibleRole::TextInput`],
    /// which is not clickable and so has to be named).
    #[must_use]
    pub const fn role(mut self, role: AccessibleRole) -> Self {
        self.role = Some(role);
        self
    }

    /// Only a control of element type `kind`.
    #[must_use]
    pub const fn kind(mut self, kind: &'a str) -> Self {
        self.kind = Some(kind);
        self
    }

    /// Only a control whose element id ends in `id`.
    #[must_use]
    pub const fn id(mut self, id: &'a str) -> Self {
        self.id = Some(id);
        self
    }

    /// Only a control inside a component of type `component`.
    #[must_use]
    pub const fn inside_component(mut self, component: &'a str) -> Self {
        self.scope = Scope::Component(component);
        self
    }

    /// Only a control inside the element labelled `label` (a menu, a panel).
    #[must_use]
    pub const fn inside_labelled(mut self, label: &'a str) -> Self {
        self.scope = Scope::Labelled(label);
        self
    }

    /// A control of the secondary window `window` instead of the main window.
    #[must_use]
    pub const fn in_window(mut self, window: SecondaryWindow) -> Self {
        self.window = Some(window);
        self
    }

    /// The control in the window `window` (`None`: the main window).
    #[must_use]
    pub const fn in_window_of(mut self, window: Option<SecondaryWindow>) -> Self {
        self.window = window;
        self
    }

    /// The secondary window the control is in; `None` for the main window.
    #[must_use]
    pub const fn window(&self) -> Option<SecondaryWindow> {
        self.window
    }

    /// What an error calls the control.
    #[must_use]
    pub const fn label(&self) -> &'a str {
        self.label
    }

    /// Every visible, enabled element of `view` (the view of this control's window) that is this
    /// control, in drawing order. An operator takes the first it can reach on screen.
    #[must_use]
    pub fn find_all(&self, view: &WindowView) -> Vec<ElementHandle> {
        let scopes = match self.scope {
            Scope::Window => vec![view.root.clone()],
            Scope::Component(component) => view
                .root
                .query_descendants()
                .match_inherits(component)
                .find_all(),
            Scope::Labelled(label) => view.by_label(label),
            Scope::Itself(component) => {
                return view
                    .root
                    .query_descendants()
                    .match_inherits(component)
                    .find_all();
            }
        };
        scopes
            .iter()
            .flat_map(|scope| scope.query_descendants().find_all())
            .filter(|element| self.matches(element))
            .collect()
    }

    /// Whether `element` is this control and takes input.
    fn matches(&self, element: &ElementHandle) -> bool {
        let labelled = element.accessible_label().is_some_and(|label| {
            if self.prefix {
                label.starts_with(self.label)
            } else {
                label.as_str() == self.label
            }
        });
        let role = element.accessible_role();
        (self.unlabelled
            || labelled
                && self.role.map_or_else(
                    || role.is_some_and(uiprobe::view::is_clickable_role),
                    |wanted| role == Some(wanted),
                ))
            && self
                .kind
                .is_none_or(|kind| element.type_name().is_some_and(|t| t.as_str() == kind))
            && self
                .id
                .is_none_or(|id| element.id().is_some_and(|own| id_ends_in(&own, id)))
            && element.accessible_enabled() != Some(false)
    }
}

/// Whether the id `own` that Slint reports ends in `wanted`, written as in the `.slint` file:
/// Slint reports every underscore of a name as a dash.
fn id_ends_in(own: &str, wanted: &str) -> bool {
    own.ends_with(&wanted.replace('_', "-"))
}

#[cfg(test)]
mod tests {
    use super::id_ends_in;

    #[test]
    fn an_id_is_wanted_as_the_slint_file_writes_it() {
        assert!(id_ends_in(
            "EditorView::dock-scroll",
            "EditorView::dock_scroll"
        ));
        assert!(id_ends_in("PlanView::fit-view", "::fit_view"));
        assert!(id_ends_in("Slider::thumb", "Slider::thumb"));
        assert!(!id_ends_in(
            "EditorView::dock-scroll-bar",
            "EditorView::dock_scroll"
        ));
    }
}
