//! Lighting and the traced picture: the rig gallery, a design's own lighting, the Optical
//! Diagnostics panel and the view mode a command palette step waits for.

use super::{
    control::Control,
    cutting,
    operator::{Operator, Pause, Rect},
    preferences::choose_diagram_view,
    scroll::{self, Area},
    solving::show_editor,
    stone::panel::{self, LIGHTING, PANEL},
    table::{Route, Step, event, goal},
};
use crate::{
    DesignLightingModel, EditorModel, GuideModel, MainWindow, OpticalModel, SolidPreviewModel,
    ViewportModel, harness_support,
};
use pleochroma_editor::guide::viewing_events::{
    DESIGN_LIGHTING_FORGOTTEN, DESIGN_LIGHTING_SAVED, LIGHTING_PRESET_CHOSEN,
    OPTICAL_DIAGNOSTICS_ENABLED,
};
use slint::{
    ComponentHandle, Model,
    private_unstable_api::re_exports::{WindowInner, WindowKind},
};
use uiprobe::{AccessibleRole, view::{WindowView, geometry::Rect as ViewRect}};

/// The routes of this group.
pub const ROUTES: &[Route] = &[
    event(LIGHTING_PRESET_CHOSEN, choose_rig),
    event(DESIGN_LIGHTING_SAVED, save_lighting),
    event(DESIGN_LIGHTING_FORGOTTEN, forget_lighting),
    event(OPTICAL_DIAGNOSTICS_ENABLED, enable_diagnostics),
    goal("ViewMode", view_mode).for_steps(&[("app-command-palette", "Run a command")]),
];

/// The Lighting tab's "Change" button, then another rig of the gallery.
fn choose_rig(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    panel::show_tab(op, LIGHTING)?;
    let ui = op.ui();
    let viewport = ui.global::<ViewportModel>();
    let before = viewport.get_selected_lighting_index();
    let rigs = viewport.get_lighting_rigs();
    let next = if usize::try_from(before + 1).is_ok_and(|at| at < rigs.row_count()) {
        before + 1
    } else {
        before - 1
    };
    let name = usize::try_from(next)
        .ok()
        .and_then(|at| rigs.row_data(at))
        .map(|rig| rig.full_name)
        .ok_or("the Lighting tab has no other rig")?;
    panel::press_in_panel(
        op,
        Control::named("Lighting Rig")
            .role(AccessibleRole::Button)
            .inside_component("LightingTab"),
    )?;
    op.pause(Pause::Menu)?;
    let row = Control::named(&name)
        .role(AccessibleRole::RadioButton)
        .inside_component("RigGallery");
    scroll::reveal(op, row, Area::FirstIn("RigGallery"))?;
    op.press(row)?;
    if viewport.get_selected_lighting_index() == next {
        op.credit("ViewportModel.lighting_changed");
        Ok(())
    } else {
        Err("the rig gallery did not select another rig".into())
    }
}

/// Presses the design lighting button `label` and waits until the design's saved lighting is
/// there (`saved`) or gone.
fn design_lighting(op: &mut dyn Operator, label: &str, saved: bool) -> Result<(), String> {
    panel::show_tab(op, LIGHTING)?;
    let ui = op.ui();
    let model = ui.global::<DesignLightingModel>();
    if !ui.global::<EditorModel>().get_has_design() || !model.get_available() {
        return Err(format!("{label}: no design can keep a lighting here"));
    }
    if model.get_has_saved() == saved {
        return Err(format!(
            "{label}: the design's saved lighting is already as this step would leave it"
        ));
    }
    panel::press_in_panel(
        op,
        Control::named(label)
            .role(AccessibleRole::Button)
            .inside_component(PANEL),
    )?;
    let limit = op.timeout();
    if op.wait(limit, &mut || model.get_has_saved() == saved) {
        op.credit(if saved {
            "DesignLightingModel.use_for_design"
        } else {
            "DesignLightingModel.forget_for_design"
        });
        Ok(())
    } else {
        Err(format!(
            "{label} did not change the design's saved lighting"
        ))
    }
}

fn save_lighting(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    design_lighting(op, "Use This Lighting for This Design", true)
}

fn forget_lighting(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    design_lighting(op, "Forget for This Design", false)
}

/// The toolbar's Diagnostics button, then Enable Optical Diagnostics.
fn enable_diagnostics(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    op.design_place()?;
    let ui = op.ui();
    dismiss_anchor_explainer(op, &ui)?;
    if menu_open(&ui) {
        op.keys("Escape")?;
        op.wait_for("Escape did not close the menu covering the Design view", &mut || !menu_open(&ui))?;
    }
    let owner = ui.global::<ViewportModel>();
    if matches!(owner.get_view_owner(), 2 | 3) {
        show_editor(op)?;
    }
    op.wait_for("the editor did not recover its own picture", &mut || owner.get_view_owner() == 1)?;
    let viewport = ui.global::<SolidPreviewModel>();
    if !viewport.get_path_selected() {
        op.press(Control::named("Path-Traced").role(AccessibleRole::Button).inside_component("SolidViewportToolbar"))?;
        op.wait_for("the Path-Traced view did not open", &mut || viewport.get_path_selected())?;
    }
    let optical = ui.global::<OpticalModel>();
    if !optical.get_panel_open() {
        op.press(
            Control::named("Optical Diagnostics")
                .role(AccessibleRole::Button)
                .inside_component("GemViewportToolbarActions"),
        )?;
    }
    op.wait_for("the Diagnostics button did not open its panel", &mut || optical.get_panel_open())?;
    dismiss_anchor_explainer(op, &ui)?;
    let enable = Control::named("Enable Optical Diagnostics")
        .role(AccessibleRole::Checkbox)
        .inside_component("OpticalPanel");
    let controls = Area::Element("OpticalPanel::controls-scroll");
    let before = scroll::reveal(op, enable, controls)?;
    if before.checked != Some(optical.get_enabled()) {
        return Err("the visible Enable Optical Diagnostics checkbox does not match its setting".into());
    }
    if optical.get_enabled() {
        return Ok(());
    }
    let mark = harness_support::tutorial_event_count(OPTICAL_DIAGNOSTICS_ENABLED);
    let press = click_diagnostics_checkbox(op, enable)?;
    let limit = op.timeout();
    let reported = op.wait(limit, &mut || {
        owner.get_view_owner() == 1
            && viewport.get_path_selected()
            && optical.get_panel_open()
            && optical.get_enabled()
            && harness_support::tutorial_event_count(OPTICAL_DIAGNOSTICS_ENABLED) == mark + 1
    });
    if !reported {
        let now = diagnostics_observation(op, &ui, enable);
        return Err(format!("Enable Optical Diagnostics did not switch on and report it; {press}; settled {now}"));
    }
    let after = scroll::reveal(op, enable, controls)?;
    if after.checked != Some(true) {
        return Err("the visible Enable Optical Diagnostics checkbox did not show its new setting".into());
    }
    op.credit("OpticalModel.enabled_changed");
    Ok(())
}

/// The `GuidePanel` background takes pointer presses. Treat its real bounds as an
/// obstruction even where the checkbox still appears in the accessibility tree.
#[derive(Debug)]
struct DiagnosticsAim {
    visible: ViewRect,
    guide: Option<Rect>,
    gestures: Option<Rect>,
    figures_help: Option<Rect>,
}

impl DiagnosticsAim {
    fn point(&self) -> Option<(f32, f32)> {
        if self.visible.w < 12.0 || self.visible.h < 12.0 {
            return None;
        }
        let (x, y) = self.visible.center();
        let inset = self.visible.w / 4.0;
        [(x, y), (x - inset, y), (x + inset, y)]
            .into_iter()
            .find(|&point| {
                [self.guide, self.gestures, self.figures_help]
                    .into_iter()
                    .flatten()
                    .all(|bounds| !bounds.grown(2.0).contains(point))
            })
    }
}

/// The anchor explanation can land after the solve. Its modal shield takes all viewport input.
fn dismiss_anchor_explainer(op: &mut dyn Operator, ui: &MainWindow) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    if editor.get_anchor_explainer_open() {
        op.press(
            Control::named("Got It")
                .role(AccessibleRole::Button)
                .inside_component("AnchorExplainer"),
        )?;
        op.wait_for("Got It did not close the anchor explanation", &mut || {
            !editor.get_anchor_explainer_open()
        })?;
    }
    Ok(())
}

// Slint sends an outside press to an active menu before it considers the controls under it.
fn menu_open(ui: &MainWindow) -> bool {
    WindowInner::from_pub(ui.window()).active_popups()
        .iter()
        .any(|popup| matches!(popup.window_kind, WindowKind::Menu))
}

const OPTICAL_SCROLL: Control<'static> = Control::element("OpticalPanel::controls-scroll");
const GESTURES_CARD: Control<'static> = Control::named("Mouse gestures")
    .role(AccessibleRole::Groupbox)
    .inside_component("GesturesButton");
const FIGURES_HELP: Control<'static> = Control::component("FiguresHelp");

fn diagnostics_aim(
    op: &mut dyn Operator,
    ui: &MainWindow,
    control: Control<'_>,
) -> Result<DiagnosticsAim, String> {
    let view = WindowView::of("MainWindow", ui);
    let matches = control.find_all(&view);
    let [checkbox] = matches.as_slice() else {
        return Err(format!("expected one enabled OpticalPanel checkbox, got {}", matches.len()));
    };
    let touch = checkbox.query_descendants().match_id("CheckBox::touch-area").find_first()
        .ok_or("the enabled OpticalPanel checkbox lacks its Fluent pointer surface")?;
    let visible = view.spot(&touch).visible_rect()
        .ok_or("the OpticalPanel checkbox has no visible pointer surface")?;
    let clip = op.rect(OPTICAL_SCROLL).ok_or("the OpticalPanel controls scroller did not mount")?;
    let visible = visible
        .intersect(&ViewRect::new(clip.x, clip.y, clip.w, clip.h))
        .ok_or("the OpticalPanel checkbox lies outside its controls scroller")?;
    let guide = op.rect(Control::component("GuidePanel"));
    let gestures = op.rect(GESTURES_CARD);
    let figures_help = op.rect(FIGURES_HELP);
    Ok(DiagnosticsAim { visible, guide, gestures, figures_help })
}

fn diagnostics_observation(op: &mut dyn Operator, ui: &MainWindow, control: Control<'_>) -> String {
    let opt = ui.global::<OpticalModel>();
    let owner = ui.global::<ViewportModel>();
    let picture = ui.global::<SolidPreviewModel>();
    let checkbox = op.find(control);
    let scroller = op.rect(OPTICAL_SCROLL);
    let menu = menu_open(ui);
    let popup = harness_support::open_popup(ui.window());
    let focus = harness_support::focus_path(ui.window());
    let aim = diagnostics_aim(op, ui, control);
    let anchor = ui.global::<EditorModel>().get_anchor_explainer_open();
    format!(
        "checkbox {checkbox:?}, aim {aim:?}, scroller {scroller:?}, focus {focus:?}, \
         popup {popup:?}, menu {menu}, anchor {anchor}, mode {}, owner {}, traced frame {}, \
         panel {}, enabled {}, event count {}, status {:?}",
        picture.get_view_mode(), owner.get_view_owner(), owner.get_has_render(), opt.get_panel_open(),
        opt.get_enabled(), harness_support::tutorial_event_count(OPTICAL_DIAGNOSTICS_ENABLED), opt.get_status(),
    )
}

fn click_diagnostics_checkbox(op: &mut dyn Operator, control: Control<'_>) -> Result<String, String> {
    let ui = op.ui();
    let guide = ui.global::<GuideModel>();
    let initial = dismiss_picture_cards(op, &ui, control)?;
    let fold = !guide.get_collapsed()
        && initial.guide.is_some()
        && initial.point().is_none()
        && initial.visible.w >= 12.0
        && initial.visible.h >= 12.0;
    if fold {
        op.press(
            Control::starting("Collapse the guide to a small pill")
                .role(AccessibleRole::Button)
                .inside_component("GuidePanel"),
        )?;
        if !guide.get_collapsed() {
            return Err("the guide still covers Enable Optical Diagnostics after Collapse".into());
        }
    }

    let clicked = click_exposed_checkbox(op, &ui, control);
    if fold {
        op.press(
            Control::starting("Guide, step ")
                .role(AccessibleRole::Button)
                .inside_component("GuidePanel"),
        )?;
        if guide.get_collapsed() {
            return Err("the guide did not reopen after reaching Enable Optical Diagnostics".into());
        }
    }
    clicked
}

/// These cards sit above the viewport and take input on their backgrounds. Dismiss them with
/// their own controls only when they leave no reachable point on this checkbox.
fn dismiss_picture_cards(
    op: &mut dyn Operator,
    ui: &MainWindow,
    control: Control<'_>,
) -> Result<DiagnosticsAim, String> {
    let mut aim = diagnostics_aim(op, ui, control)?;
    let figures_close = Control::named("Close")
        .role(AccessibleRole::Button)
        .inside_component("FiguresHelp");
    let gestures_close = Control::named("Got It")
        .role(AccessibleRole::Button)
        .inside_labelled("Mouse gestures");
    for (card, close) in [(FIGURES_HELP, figures_close), (GESTURES_CARD, gestures_close)] {
        let Some(bounds) = op.rect(card) else { continue; };
        let bounds = ViewRect::new(bounds.x, bounds.y, bounds.w, bounds.h);
        if aim.point().is_none() && aim.visible.intersect(&bounds).is_some() {
            op.press(close)?;
            if op.shows(card) {
                return Err(format!("{:?} still covers the diagnostic checkbox", card.label()));
            }
            aim = diagnostics_aim(op, ui, control)?;
        }
    }
    Ok(aim)
}

fn click_exposed_checkbox(
    op: &mut dyn Operator,
    ui: &MainWindow,
    control: Control<'_>,
) -> Result<String, String> {
    let mut aim = diagnostics_aim(op, ui, control)?;
    // Moving off the picture can clear its hover hint and shift the overlay. Confirm the
    // point still reaches this same checkbox before sending the single press.
    for _ in 0..3 {
        let point = aim.point()
            .ok_or_else(|| format!("no exposed hit area for Enable Optical Diagnostics: {aim:?}"))?;
        op.pointer_move(None, point)?;
        aim = diagnostics_aim(op, ui, control)?;
        if aim.point().is_some_and(|(x, y)| {
            (x - point.0).abs() < 0.5 && (y - point.1).abs() < 0.5
        }) {
            let before = diagnostics_observation(op, ui, control);
            if menu_open(ui) || ui.global::<EditorModel>().get_anchor_explainer_open() {
                return Err(format!("a menu or dialog took the diagnostic hit area: {before}"));
            }
            op.click_at(None, point)?;
            let after = diagnostics_observation(op, ui, control);
            return Ok(format!("click {point:?}; before {before}; immediately after {after}"));
        }
    }
    Err(format!("the Optical Diagnostics checkbox kept moving on hover: {aim:?}"))
}

/// The view mode the command palette's step waits for: the Diagram.
fn view_mode(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    if cutting::is_diagram(&op.ui()) {
        return Ok(());
    }
    choose_diagram_view(op)
}

#[cfg(test)]
mod tests {
    use super::{DiagnosticsAim, Rect, ViewRect};

    #[test]
    fn the_diagnostics_press_uses_the_uncovered_part_of_the_checkbox() {
        let visible = ViewRect::new(700.0, 130.0, 240.0, 20.0);
        let guide = Rect { x: 780.0, y: 120.0, w: 340.0, h: 320.0 };
        let open = DiagnosticsAim { visible, guide: None, gestures: None, figures_help: None };
        assert_eq!(open.point(), Some((820.0, 140.0)));
        let behind_guide = DiagnosticsAim { guide: Some(guide), ..open };
        assert_eq!(behind_guide.point(), Some((760.0, 140.0)));

        let left_shield = Rect { x: 660.0, w: 118.0, ..guide };
        let behind_two_cards = DiagnosticsAim { gestures: Some(left_shield), ..behind_guide };
        assert!(behind_two_cards.point().is_none());
        let behind_help = DiagnosticsAim { figures_help: Some(left_shield), ..behind_guide };
        assert!(behind_help.point().is_none());

        let clipped_to_a_sliver = ViewRect::new(700.0, 130.0, 240.0, 2.0);
        assert!(DiagnosticsAim { visible: clipped_to_a_sliver, ..open }.point().is_none());
    }
}
