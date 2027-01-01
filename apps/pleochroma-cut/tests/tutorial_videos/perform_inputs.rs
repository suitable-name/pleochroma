//! Filmed low-level input primitives shared by the `Perform` routes: clicking a control, typing
//! into a field character-by-character, turning the mouse wheel, and finding an editable input
//! inside the (scrolling) Inspector.

use crate::{
    debug_log::{self, debug_check},
    director::Film,
    pacing,
    settle_rules::{Aim, aim_step, form_moved},
    support::app::pump,
    targets::{self, Spot},
};
use form_geometry::FormGeometry;
use pleochroma_cut::{EditorModel, GuideModel};
use slint::{
    ComponentHandle, LogicalPosition,
    platform::{PointerEventButton, WindowEvent},
};
use std::time::Duration;

mod form_geometry;

/// The most passes of one search for a control in the Inspector's form.
const MAX_FORM_TURNS: usize = 32;

impl Film<'_> {
    /// Focuses the control at `spot` with a real pointer press/release and types `text`
    /// character-by-character into it.
    pub(crate) fn click_and_type(&mut self, spot: &Spot, text: &str) -> Result<(), String> {
        if !spot.usable(self.view().size) {
            return Err("input is outside the visible window".into());
        }
        if let Some(handle) = &spot.handle
            && handle.accessible_enabled() == Some(false)
        {
            return Err(self.cfg.safe_text(
                &format!("input {:?} is disabled", handle.accessible_label()),
                "a disabled input",
            ));
        }
        let (cx, cy) = spot.center();
        self.uncover((cx, cy))?;
        let window = self.ui.window();
        debug_log::target(spot);
        self.rec.click_at(window, (cx, cy), (0.0, 0.0))?;
        self.cursor = (cx, cy);
        self.rec.press_keys(window, "Ctrl+A")?;
        self.rec.press_keys(window, "Backspace")?;
        pump(20);
        self.rec.type_text(window, text, pacing::KEY_HOLD)?;
        pump(20);
        let handle = spot
            .handle
            .as_ref()
            .ok_or("typed input has no accessible readback handle")?;
        let mut actual = handle.accessible_value().ok_or_else(|| {
            self.cfg.safe_text(
                &format!(
                    "typed input {:?} has no accessible value readback",
                    handle.accessible_label()
                ),
                "a typed input",
            )
        })?;
        if actual != text {
            // The model write after the last key can land a pump later; give it a moment
            // before calling it a mismatch.
            pacing::wait_real(Duration::from_millis(400), || {
                handle.accessible_value().is_some_and(|value| value == text)
            });
            actual = handle.accessible_value().unwrap_or_default();
        }
        debug_check("typed input value", &text, &actual);
        if actual != text {
            // The observed value, the labels and the other elements are screen text: the whole
            // message is cleared of private text before it is returned.
            return Err(self.cfg.safe_text(
                &format!(
                    "typed input {:?} readback mismatch: expected {text:?}, observed {actual:?}; \
                     clicked ({cx:.0}, {cy:.0}), element at [{:.0}, {:.0}, {:.0} x {:.0}] type={:?} \
                     role={:?} enabled={:?}; other inputs holding the text: [{}]; elements at the \
                     click point: [{}]",
                    handle.accessible_label(),
                    spot.x,
                    spot.y,
                    spot.w,
                    spot.h,
                    handle.type_name(),
                    handle.accessible_role(),
                    handle.accessible_enabled(),
                    self.inputs_holding(text),
                    self.describe_at((cx, cy)),
                ),
                "the typed input readback",
            ));
        }
        self.rec.hold(pacing::FIELD_PAUSE)
    }

    /// The labels and places of the visible text inputs whose value is exactly `text`: where
    /// typed text went when the field it was meant for stayed empty.
    fn inputs_holding(&self, text: &str) -> String {
        let held = self
            .view()
            .root
            .query_descendants()
            .match_accessible_role(uiprobe::AccessibleRole::TextInput)
            .find_all()
            .into_iter()
            .filter(|element| {
                element
                    .accessible_value()
                    .is_some_and(|value| value == text)
            })
            .take(5)
            .map(|element| {
                let at = Spot::of(&element);
                format!(
                    "{:?} at [{:.0}, {:.0}, {:.0} x {:.0}]",
                    element.accessible_label(),
                    at.x,
                    at.y,
                    at.w,
                    at.h
                )
            })
            .collect::<Vec<_>>()
            .join("; ");
        self.cfg.safe_text(&held, "the text inputs")
    }

    /// The smallest few elements whose rectangle holds `point`, with type, role and label: what a
    /// click there can have landed on.
    pub(crate) fn describe_at(&self, point: (f32, f32)) -> String {
        let mut hits: Vec<(f32, String)> = self
            .view()
            .root
            .query_descendants()
            .find_all()
            .into_iter()
            .filter_map(|element| {
                let at = Spot::of(&element);
                (at.w > 0.0
                    && at.h > 0.0
                    && point.0 >= at.x
                    && point.0 <= at.x + at.w
                    && point.1 >= at.y
                    && point.1 <= at.y + at.h)
                    .then(|| {
                        (
                            at.w * at.h,
                            format!(
                                "{:?}/{:?}/{:?}",
                                element.type_name(),
                                element.accessible_role(),
                                element.accessible_label()
                            ),
                        )
                    })
            })
            .collect();
        hits.sort_by(|a, b| a.0.total_cmp(&b.0));
        let described = hits
            .into_iter()
            .take(6)
            .map(|(_, text)| text)
            .collect::<Vec<_>>()
            .join(" | ");
        self.cfg.safe_text(&described, "the elements at a point")
    }

    /// Role, label and enabled state of the Inspector's controls, for error messages.
    pub(crate) fn inspector_dump(&self) -> String {
        let Some(inspector) = self
            .view()
            .root
            .query_descendants()
            .match_inherits("EditorInspector")
            .find_first()
        else {
            return "the Inspector is not on screen".into();
        };
        let dump = inspector
            .query_descendants()
            .find_all()
            .into_iter()
            .filter(|element| {
                matches!(
                    element.accessible_role(),
                    Some(
                        uiprobe::AccessibleRole::Combobox
                            | uiprobe::AccessibleRole::TextInput
                            | uiprobe::AccessibleRole::Button
                            | uiprobe::AccessibleRole::Checkbox
                    )
                )
            })
            .take(40)
            .map(|element| {
                format!(
                    "{:?} {:?}{}",
                    element.accessible_role(),
                    element.accessible_label(),
                    if element.accessible_enabled() == Some(false) {
                        " (disabled)"
                    } else {
                        ""
                    }
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        self.cfg.safe_text(&dump, "the Inspector")
    }

    /// Whether the Inspector holds an element labelled exactly `label`: `None` when it does not,
    /// otherwise whether that element is enabled.
    pub(crate) fn inspector_label_state(&self, label: &str) -> Option<bool> {
        let inspector = self
            .view()
            .root
            .query_descendants()
            .match_inherits("EditorInspector")
            .find_first()?;
        inspector
            .query_descendants()
            .find_all()
            .into_iter()
            .find(|element| element.accessible_label().is_some_and(|name| name == label))
            .map(|element| element.accessible_enabled() != Some(false))
    }

    /// One activation per control: the pointer press/release is the activation. The
    /// accessible handle supplies bounds and disabled-state readback only.
    pub(crate) fn click_and_invoke(&mut self, spot: &Spot) -> Result<(), String> {
        if !spot.usable(self.view().size) {
            return Err("control is outside the visible window".into());
        }
        if let Some(handle) = &spot.handle
            && handle.accessible_enabled() == Some(false)
        {
            let guide = self.ui.global::<GuideModel>();
            return Err(self.cfg.safe_text(
                &format!(
                    "control {:?} is disabled; guide hint={:?}, tier table allowed={}, waiting={:?}",
                    handle.accessible_label(),
                    guide.get_locked_hint(),
                    guide.invoke_allows_tier_table(),
                    guide.get_current().waiting
                ),
                "a disabled control",
            ));
        }
        let (x, y) = spot.center();
        self.uncover((x, y))?;
        let window = self.ui.window();
        debug_log::target(spot);
        self.rec.click_at(window, (x, y), (0.0, 0.0))?;
        self.cursor = (x, y);
        pump(60);
        Ok(())
    }

    /// Glides to the point `look` gives, looks again on arrival and follows a control that moved
    /// meanwhile, then presses and releases there once.
    ///
    /// # Errors
    ///
    /// `look` gives nothing, or `what` still moves after the third glide.
    pub(crate) fn click_aimed(
        &mut self,
        what: &str,
        look: impl Fn(&Self) -> Option<(f32, f32)>,
    ) -> Result<(), String> {
        let mut point = look(self).ok_or_else(|| format!("{what} is not on screen"))?;
        let mut glides = 0_u8;
        let at = loop {
            glides += 1;
            self.uncover(point)?;
            self.glide_to(point)?;
            self.rec.hold(pacing::BEFORE_CLICK)?;
            let now = look(self);
            match aim_step(point, now, glides) {
                Aim::Press => break now.unwrap_or(point),
                Aim::Follow(next) => point = next,
                Aim::Lost => return Err(format!("{what} is not on screen any more")),
                Aim::Restless => return Err(format!("{what} still moves after three glides")),
            }
        };
        let window = self.ui.window();
        debug_log::pointer("click", window, at, (0.0, 0.0), what);
        let position = LogicalPosition::new(at.0, at.1);
        let button = PointerEventButton::Left;
        window.dispatch_event(WindowEvent::PointerMoved { position });
        window.dispatch_event(WindowEvent::PointerPressed { position, button });
        window.dispatch_event(WindowEvent::PointerReleased { position, button });
        self.cursor = at;
        self.rec.click()?;
        pump(60);
        Ok(())
    }

    /// Turns the mouse wheel over `spot` the way a learner would: the cursor glides to the centre
    /// of `spot`, then the recorder films the wheel ticks with a short hold after each so
    /// the content visibly scrolls.
    /// `delta_y` is in Slint's wheel convention (positive scrolls the content down towards its
    /// top). Routes use this instead of a direct accessible scroll, which jumps the content
    /// without a visible turn.
    pub(crate) fn wheel_over(&mut self, spot: &Spot, delta_y: f32) -> Result<(), String> {
        let (cx, cy) = spot.center();
        self.uncover((cx, cy))?;
        let window = self.ui.window();
        debug_log::target(spot);
        self.rec.scroll_at(window, (cx, cy), delta_y)?;
        self.cursor = (cx, cy);
        pump(20);
        Ok(())
    }

    /// Checks that the Inspector's form can be reached: an error when the Inspector's header
    /// peeks over the lower edge of the side panel and its form lies below it, where nothing of
    /// it can be seen or reached (the form's `ScrollView` is not on screen at all). The Design
    /// section above it is a one-line bar that cannot fold, so no click makes room; the route
    /// says so instead of working on a form nobody can see. Fine while the form is on screen.
    pub(crate) fn require_inspector_form(&self) -> Result<(), String> {
        let view = self.view();
        let Some(inspector) = view
            .root
            .query_descendants()
            .match_inherits("EditorInspector")
            .find_first()
        else {
            return Ok(());
        };
        if inspector
            .query_descendants()
            .match_inherits("ScrollView")
            .find_first()
            .is_some()
        {
            return Ok(());
        }
        let Some(dock) = targets::run(&view, &targets::Query::Id("EditorView::dock_scroll")) else {
            return Ok(());
        };
        let inspector = Spot::of(&inspector);
        if inspector.y + inspector.h <= dock.y + dock.h + 1.0 {
            return Ok(());
        }
        // The Design section is a one-line bar: it has no header to click and cannot fold, so
        // there is nothing a learner could do here either.
        Err(format!(
            "the Inspector's form is below the lower edge of the side panel (the Inspector ends at y {:.0}, the panel at y {:.0}) and the Design bar cannot be folded to make room",
            inspector.y + inspector.h,
            dock.y + dock.h
        ))
    }

    pub(crate) fn scroll_inspector(&mut self, delta: f32) -> Result<(), String> {
        self.require_inspector_form()?;
        let view = self.view();
        let inspector = view
            .root
            .query_descendants()
            .match_inherits("EditorInspector")
            .find_first()
            .ok_or("Inspector is missing while scrolling its form")?;
        let scroll = inspector
            .query_descendants()
            .match_inherits("ScrollView")
            .find_first()
            .ok_or_else(|| {
                let at = Spot::of(&inspector);
                format!(
                    "Inspector form ScrollView is missing (inspector at [{:.0}, {:.0}, {:.0} x {:.0}], tab {})",
                    at.x,
                    at.y,
                    at.w,
                    at.h,
                    self.ui.global::<EditorModel>().get_inspector_tab()
                )
            })?;
        let dock = targets::run(&view, &targets::Query::Id("EditorView::dock_scroll"))
            .ok_or("editor dock scroll area is missing")?;
        let viewport = Spot::of(&scroll)
            .clipped_to(&dock, view.size)
            .ok_or("inspector scroll area is outside the editor dock")?;
        let scrollbar = scroll
            .query_descendants()
            .match_inherits("ScrollBar")
            .find_all()
            .into_iter()
            .map(|element| Spot::of(&element))
            .filter(|bar| bar.h > bar.w && bar.h >= 2.0)
            .filter_map(|bar| bar.clipped_to(&viewport, view.size))
            .filter(|bar| {
                let edge = (bar.x + bar.w - (viewport.x + viewport.w)).abs();
                edge <= 18.0 && bar.h >= viewport.h * 0.65
            })
            .max_by(|left, right| left.x.total_cmp(&right.x));
        // The Optimize tab grows the inspector by what its content needs, so the inner view is
        // as tall as its content and has nothing to scroll: the editor dock carries the whole
        // tab, and the wheel goes to the dock's own scroll bar.
        let inner_full = Spot::of(&scroll);
        let target = if inner_full.h > viewport.h + 1.0 {
            dock_wheel_target(&dock, view.size)
        } else if let Some(scrollbar) = scrollbar {
            scrollbar
        } else {
            // FormRow's 88 px label column is a safe wheel target when the style
            // omits a visible scrollbar. Never wheel over a focused input or slider.
            let label_width = viewport.w.min(88.0);
            if label_width < 4.0 {
                return Err(
                    "Inspector has no visible vertical scrollbar or safe label gutter".into(),
                );
            }
            Spot {
                x: viewport.x + label_width / 2.0 - 1.0,
                y: viewport.y,
                w: 2.0,
                h: viewport.h,
                handle: None,
            }
        };
        self.wheel_over(&target, delta)?;
        pump(100);
        self.rec.hold(std::time::Duration::from_millis(180))?;
        Ok(())
    }

    /// The labelled elements of the Inspector's scrolling form (not the tab pills above it), each
    /// as role and label with its top edge. Empty without an Inspector or a form.
    fn form_landmarks(&self) -> Vec<(String, f32)> {
        let Some(scroll) = self
            .view()
            .root
            .query_descendants()
            .match_inherits("EditorInspector")
            .find_first()
            .and_then(|inspector| {
                inspector
                    .query_descendants()
                    .match_inherits("ScrollView")
                    .find_first()
            })
        else {
            return Vec::new();
        };
        scroll
            .query_descendants()
            .find_all()
            .into_iter()
            .filter_map(|element| {
                let label = element.accessible_label().filter(|label| !label.is_empty())?;
                let role = element.accessible_role();
                Some((format!("{role:?} {label}"), Spot::of(&element).y))
            })
            .collect()
    }

    /// Turns the wheel over the Inspector's form and says whether anything in the form moved.
    fn turn_form(&mut self, delta: f32) -> Result<bool, String> {
        let before = self.form_landmarks();
        self.scroll_inspector(delta)?;
        Ok(form_moved(&before, &self.form_landmarks()))
    }

    pub(crate) fn input_spot(&mut self, label: &str) -> Result<Option<Spot>, String> {
        self.inspector_form_control(label, uiprobe::AccessibleRole::TextInput)
    }

    /// Reveals a control inside the Inspector's scrolling form, wheeling only when it is not
    /// fully in view. Pinned commit buttons are outside this area and must be targeted
    /// separately. Both scroll boundaries matter: an accessible child can have window
    /// coordinates while clipped by either.
    pub(crate) fn inspector_form_control(
        &mut self,
        label: &str,
        role: uiprobe::AccessibleRole,
    ) -> Result<Option<Spot>, String> {
        self.require_inspector_form()?;
        let Some(inspector) = self
            .view()
            .root
            .query_descendants()
            .match_inherits("EditorInspector")
            .find_first()
        else {
            return Ok(None);
        };
        if inspector
            .query_descendants()
            .match_inherits("ScrollView")
            .find_first()
            .is_none()
        {
            return Ok(None);
        }
        // The control is looked for where the form stands first: the cursor goes to the scroll
        // bar only when the control is not in view, as a learner reaches for it only then. A
        // control the form does not list at all yet is searched from the top down, once.
        // A downward turn that moves nothing is the end of the form: the control is not in it.
        let mut from_top = false;
        let mut saw_control = false;
        let mut last_y: Option<f32> = None;
        for _ in 0..MAX_FORM_TURNS {
            let view = self.view();
            let form = FormGeometry::measure(&view)?;
            let (safe_top, safe_bottom) = (form.top, form.bottom);
            // Form controls must use exact labels: a prefix such as "Facet Name" also matches
            // the Meets value field "Facet Names This Facet Meets".
            if let Some(control) = targets::role_label(&view, label, role, Some("EditorInspector"))
            {
                saw_control = true;
                if !form.horizontal_center_is_safe(&control) {
                    return Err(format!(
                        "Inspector control {label:?} has no safe center point beside its scrollbar"
                    ));
                }
                // A control taller than the visible form (the inspector can shrink to a sliver
                // while the table's Steps/Mirror bar is open) can never fit: its centre in view
                // is then what a user clicks.
                let taller_than_view = control.h >= safe_bottom - safe_top;
                let fits_vertically = (control.y >= safe_top
                    && control.y + control.h <= safe_bottom)
                    || taller_than_view;
                let center_is_safe = form.safe_click(&control);
                if fits_vertically && center_is_safe {
                    return Ok(Some(control));
                }
                let unmoved = last_y.is_some_and(|y| (y - control.y).abs() <= 0.5);
                let visible_h = (control.y + control.h).min(safe_bottom) - control.y.max(safe_top);
                if unmoved && center_is_safe && visible_h >= control.h * 0.7 {
                    crate::debug_log::lookup(
                        "inspector control at scroll end",
                        &(label, safe_top, safe_bottom),
                        Some(&control),
                    );
                    return Ok(Some(control));
                }
                last_y = Some(control.y);
                let control_center = control.center().1;
                let viewport_center = f32::midpoint(safe_top, safe_bottom);
                let delta = (control_center - viewport_center).clamp(-180.0, 180.0);
                if delta.abs() >= 1.0 {
                    // Slint's wheel convention is opposite the content's motion.
                    self.turn_form(-delta)?;
                    continue;
                }
            } else if !from_top {
                from_top = true;
                // The form may stand at its top already, so this turn may move nothing.
                self.turn_form(3000.0)?;
                continue;
            }
            // The control may not enter the accessibility tree until it approaches the
            // viewport. Advance by a bounded fraction of the freshly measured viewport.
            let delta = (form.viewport.h * 0.65).clamp(24.0, 120.0);
            if !self.turn_form(-delta)? && !saw_control {
                return Ok(None);
            }
        }
        if saw_control {
            Err(format!(
                "Inspector control {label:?} never fit fully inside the form viewport"
            ))
        } else {
            Ok(None)
        }
    }
}

/// Where the wheel goes to scroll the editor dock itself: its own vertical scroll bar (the
/// rightmost tall one inside it), or a thin strip at its right edge when the style draws none.
pub fn dock_wheel_target(dock: &Spot, window: (f32, f32)) -> Spot {
    dock.handle
        .as_ref()
        .and_then(|handle| {
            handle
                .query_descendants()
                .match_inherits("ScrollBar")
                .find_all()
                .into_iter()
                .map(|element| Spot::of(&element))
                .filter(|bar| bar.h > bar.w && bar.h >= dock.h * 0.5)
                .filter_map(|bar| bar.clipped_to(dock, window))
                .max_by(|left, right| (left.x + left.w).total_cmp(&(right.x + right.w)))
        })
        .unwrap_or_else(|| Spot {
            x: dock.x + dock.w - 8.0,
            y: dock.y,
            w: 2.0,
            h: dock.h,
            handle: None,
        })
}
