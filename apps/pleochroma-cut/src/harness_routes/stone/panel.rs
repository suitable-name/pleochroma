//! The side panel's look tabs as the routes work them: open a tab, scroll a control into view,
//! open a fold card, drag a slider.

use crate::{
    ParametersModel,
    harness_routes::{
        control::Control,
        operator::Operator,
        scroll::{self, Area},
        slider::drag_by,
    },
};
use slint::ComponentHandle;
use uiprobe::AccessibleRole;

/// The component that holds the look tabs.
pub(in crate::harness_routes) const PANEL: &str = "ParametersPanel";

/// A look tab of the side panel.
#[derive(Clone, Copy, Debug)]
pub(in crate::harness_routes) struct Tab {
    /// `ParametersModel.panel_tab` while it is open.
    index: i32,
    /// The tab cell's label in the open panel.
    cell: &'static str,
    /// The rail button's label while the panel is folded.
    rail: &'static str,
}

/// The Stone tab.
pub(in crate::harness_routes) const STONE: Tab = Tab {
    index: 1,
    cell: "Stone",
    rail: "Show the stone properties",
};

/// The Lighting tab.
pub(in crate::harness_routes) const LIGHTING: Tab = Tab {
    index: 2,
    cell: "Lighting",
    rail: "Show the lighting and environment",
};

/// Opens the side panel's `tab` with its rail button or its tab cell.
pub(in crate::harness_routes) fn show_tab(op: &mut dyn Operator, tab: Tab) -> Result<(), String> {
    op.design_place()?;
    let ui = op.ui();
    let panel = ui.global::<ParametersModel>();
    if !panel.get_open() {
        op.press(Control::named(tab.rail).role(AccessibleRole::Button))?;
    }
    if panel.get_panel_tab() != tab.index {
        op.press(
            Control::named(tab.cell)
                .role(AccessibleRole::RadioButton)
                .inside_component("DesignPanel"),
        )?;
    }
    if panel.get_open() && panel.get_panel_tab() == tab.index {
        Ok(())
    } else {
        Err(format!("the {} tab did not open", tab.cell))
    }
}

/// Scrolls the side panel's tab until `control` is in view, then presses it.
pub(in crate::harness_routes) fn press_in_panel(
    op: &mut dyn Operator,
    control: Control<'_>,
) -> Result<(), String> {
    scroll::press(op, control, Area::FirstIn(PANEL))
}

/// Opens the Stone tab's fold card `label` (bit `bit` of `ParametersModel.stone_folds`) when it
/// is folded: the controls of a folded card are not on screen.
pub(in crate::harness_routes) fn open_fold(
    op: &mut dyn Operator,
    label: &str,
    bit: i32,
) -> Result<(), String> {
    let ui = op.ui();
    let panel = ui.global::<ParametersModel>();
    if panel.get_stone_folds() & bit != 0 {
        return Ok(());
    }
    press_in_panel(
        op,
        Control::named(label)
            .role(AccessibleRole::Button)
            .inside_component(PANEL),
    )?;
    let limit = op.timeout();
    if op.wait(limit, &mut || panel.get_stone_folds() & bit != 0) {
        Ok(())
    } else {
        Err(format!("the {label} card did not open"))
    }
}

/// The slider labelled `label` in the side panel.
const fn slider(label: &str) -> Control<'_> {
    Control::named(label)
        .role(AccessibleRole::Slider)
        .inside_component(PANEL)
}

/// Presses on the thumb of the slider `label` and drags it by `fraction` of the slider's width
/// (negative: to the left).
pub(in crate::harness_routes) fn drag_slider_by(
    op: &mut dyn Operator,
    label: &str,
    fraction: f32,
) -> Result<(), String> {
    scroll::reveal(op, slider(label), Area::FirstIn(PANEL))?;
    drag_by(op, slider(label), fraction)
}

/// Sets the slider `label`, which runs from 0 to `maximum` in steps of one, to `target`: a press
/// near the value and then the arrow keys, one step at a time. `read` is the value the app holds.
pub(in crate::harness_routes) fn set_slider(
    op: &mut dyn Operator,
    label: &str,
    maximum: f32,
    target: f32,
    read: &dyn Fn() -> f32,
) -> Result<(), String> {
    let rect = scroll::reveal(op, slider(label), Area::FirstIn(PANEL))?.rect;
    let at = (
        rect.w.mul_add(target / maximum, rect.x),
        rect.h.mul_add(0.5, rect.y),
    );
    op.drag(None, at, at)?;
    for _ in 0..90 {
        let now = read().round();
        if (now - target).abs() < 0.25 {
            return Ok(());
        }
        op.keys(if now > target { "Left" } else { "Right" })?;
    }
    Err(format!(
        "the {label} slider reads {} instead of {target}",
        read()
    ))
}
