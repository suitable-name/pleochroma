//! The drop-down lists as the routes work them: the list is opened and its entry clicked.

use super::{
    control::Control,
    operator::{Operator, Pause, Rect},
    scroll::intersect,
};
use crate::{
    harness_effects::scroll_search::{Search, in_view},
    harness_support::SecondaryWindow,
};
use slint::{
    ComponentHandle, Window,
    private_unstable_api::re_exports::{AccessibleStringProperty, Flickable, ItemRc, ItemWeak, WindowInner, WindowKind},
};
use std::ops::ControlFlow;
use uiprobe::AccessibleRole;

/// Opens the drop-down `combo` and presses its entry `entry`, turning the wheel over the list
/// first when the entry is below or above the part it shows.
///
/// # Errors
///
/// The press does not open a distinct list, the list does not offer a reachable entry, or the
/// selected row did not close the list.
pub fn pick_entry(op: &mut dyn Operator, combo: Control<'_>, entry: &str) -> Result<(), String> {
    let owner = combo.window();
    let before = on_surface(op, owner, |window| Ok(popup_roots(window)))?;
    op.press(combo)?;
    op.pause(Pause::Menu)?;
    let opened = on_surface(op, owner, |window| opened_list(window, &before))
        .map_err(|why| format!("the list of {:?}: {why}", combo.label()))?;
    let mut search = Search::default();
    loop {
        let step = on_surface(op, owner, |window| {
            let frame = observe_list(window, &opened, entry)?;
            frame.next(&mut search)
        }).map_err(|why| format!("entry {entry:?} of {:?}: {why}", combo.label()))?;
        match step {
            PickStep::Turn(at, delta) => op.wheel_at(owner, at, 0.0, delta)?,
            PickStep::Press(at) => {
                op.click_at(owner, at)?;
                return on_surface(op, owner, |window| {
                    if popup_roots(window).contains(&opened) {
                        Err(format!("pressing entry {entry:?} did not close the list"))
                    } else {
                        Ok(())
                    }
                });
            }
        }
    }
}

fn on_surface<T>(
    op: &dyn Operator,
    owner: Option<SecondaryWindow>,
    inspect: impl FnOnce(&Window) -> Result<T, String>,
) -> Result<T, String> {
    if let Some(owner) = owner {
        let shown = owner.shown_window().ok_or_else(|| format!("the {} window is not shown", owner.label()))?;
        inspect(shown.window())
    } else {
        inspect(op.ui().window())
    }
}

fn popup_roots(window: &Window) -> Vec<ItemWeak> {
    WindowInner::from_pub(window).active_popups().iter()
        .filter(|popup| !matches!(popup.window_kind, WindowKind::ToolTip))
        .map(|popup| ItemRc::new_root(popup.component.clone()).downgrade())
        .collect()
}

fn opened_list(window: &Window, before: &[ItemWeak]) -> Result<ItemWeak, String> {
    let current = popup_roots(window);
    let mut opened = current.iter().filter(|root| !before.contains(root));
    let Some(top) = opened.next().filter(|root| Some(*root) == current.last()) else {
        return Err("the press did not open a new top popup".into());
    };
    if opened.next().is_some() {
        return Err("the press opened more than one popup".into());
    }
    Ok(top.clone())
}

fn native_bounds(item: &ItemRc) -> Rect {
    let geometry = item.geometry();
    let at = item.map_to_native_window(geometry.origin);
    Rect { x: at.x, y: at.y, w: geometry.size.width, h: geometry.size.height }
}

struct Listed {
    rect: Rect,
    visible: bool,
}

struct ListFrame {
    clip: Rect,
    target: Option<Listed>,
    in_scroll_view: bool,
}

enum PickStep {
    Press((f32, f32)),
    Turn((f32, f32), f32),
}

impl ListFrame {
    fn next(&self, search: &mut Search) -> Result<PickStep, String> {
        if let Some(row) = &self.target
            && row.visible && self.clip.covers(&row.rect) && in_view(self.clip, row.rect)
        {
            return Ok(PickStep::Press(row.rect.center()));
        }
        let bounds = self.target.as_ref().map(|row| row.rect);
        if self.in_scroll_view
            && let Some(delta) = search.turn(self.clip, bounds)
        {
            return Ok(PickStep::Turn(self.clip.center(), delta));
        }
        Err(format!("the row did not come into view; row {bounds:?}, popup list {:?}", self.clip))
    }
}

fn observe_list(window: &Window, expected: &ItemWeak, entry: &str) -> Result<ListFrame, String> {
    let mounted = popup_roots(window);
    if mounted.last() != Some(expected) {
        return Err("the chosen combo's popup is no longer on top".into());
    }
    let root = expected.upgrade().ok_or("the choice popup disappeared")?;
    let inner = WindowInner::from_pub(window);
    let adapter = root.window_adapter().ok_or("the choice popup has no window adapter")?;
    if !std::rc::Rc::ptr_eq(&adapter, &inner.window_adapter()) {
        return Err("the choice popup belongs to a different native window".into());
    }
    let size = window.size().to_logical(window.scale_factor());
    let surface = Rect { x: 0.0, y: 0.0, w: size.width, h: size.height };
    let clip = intersect(native_bounds(&root), surface).ok_or("the popup is outside its window")?;
    list_frame(&root, clip, entry)
}

fn list_frame(root: &ItemRc, clip: Rect, entry: &str) -> Result<ListFrame, String> {
    let mut rows = 0;
    let mut matching = Vec::new();
    let mut scroll = Vec::new();
    let _ = root.visit_descendants(|item| {
        if item.downcast::<Flickable>().is_some() && item.is_visible() {
            scroll.push(native_bounds(&item));
        }
        if item.accessible_role() == AccessibleRole::ListItem {
            rows += 1;
            if item.accessible_string_property(AccessibleStringProperty::Label).as_deref() == Some(entry) {
                // Even a clipped row has a known position. Mapping it does not depend on its
                // centre being visible, so a partially revealed row cannot jump to the other
                // side of the list in the next wheel step.
                matching.push(Listed { rect: native_bounds(&item), visible: item.is_visible() });
            }
        }
        ControlFlow::<()>::Continue(())
    });
    if rows == 0 || matching.len() > 1 || scroll.len() > 1 {
        return Err(format!("ambiguous choice popup: {rows} rows, {} matches, {} scroll areas",
            matching.len(), scroll.len()));
    }
    let in_scroll_view = !scroll.is_empty();
    let clip = match scroll.as_slice() {
        [viewport] => intersect(clip, *viewport).ok_or("the choices' scroll area is clipped out")?,
        _ => clip,
    };
    Ok(ListFrame { clip, target: matching.pop(), in_scroll_view })
}

#[cfg(test)]
mod tests {
    use super::{PickStep, Search, native_bounds, observe_list, opened_list, popup_roots};
    use pleochroma_cut_ui_units::{
        AccessibleRole, Calls, MaterialRulesModel, MaterialTemplateView, PhysicscolorModel,
        TemplateSelectorUnit, click, click_at, find, on_ui_thread, pump,
    };
    use pleochroma_editor::material_editor::{TEMPLATES, template_labels};
    use slint::{
        ComponentHandle, LogicalPosition, ModelRc, SharedString, VecModel, Window,
        platform::WindowEvent,
    };

    fn wheel(window: &Window, (x, y): (f32, f32), delta_y: f32) {
        let position = LogicalPosition::new(x, y);
        window.dispatch_event(WindowEvent::PointerMoved { position });
        window.dispatch_event(WindowEvent::PointerScrolled { position, delta_x: 0.0, delta_y });
        pump(60);
    }

    #[test]
    fn sapphire_at_the_first_popup_boundary_scrolls_and_fills_the_form() {
        on_ui_thread(|| {
            const ENTRY: &str = "Sapphire";
            let ui = TemplateSelectorUnit::new().expect("the real picker is built");
            let window = ui.window();
            let labels = template_labels();
            assert_eq!(labels.get(5..8), Some(["Ruby", ENTRY, "Spinel"].as_slice()));
            let names: Vec<_> = labels.into_iter().map(SharedString::from).collect();
            let rules = ui.global::<MaterialRulesModel>();
            rules.set_template_labels(ModelRc::new(VecModel::from(names)));
            rules.on_template(|name| {
                TEMPLATES.iter().find(|template| template.label == name.as_str())
                    .map_or_else(MaterialTemplateView::default, |template| MaterialTemplateView {
                        found: true,
                        name: template.name.into(),
                        ri: template.refractive_index,
                        disp: template.dispersion,
                        biref: template.birefringence,
                        color_idx: template.color_index,
                        crystal_system_idx: template.crystal_system_index,
                        optical_character_idx: template.optical_character_index,
                        biaxial_delta: template.biaxial_delta.unwrap_or(0.0),
                    })
            });
            let loaded = Calls::<()>::default();
            let sink = loaded.sink();
            ui.on_loaded(move || sink(()));
            let combo = || find(&ui, AccessibleRole::Combobox, "Preset Template");
            assert_eq!(combo().accessible_value().as_deref(), Some("Custom"));

            let before = popup_roots(window);
            click(&combo());
            pump(60);
            let opened = opened_list(window, &before).expect("one new preset picker");
            let frame = observe_list(window, &opened, ENTRY).expect("Sapphire is in the list");
            let row = &frame.target.as_ref().expect("Sapphire is mounted").rect;
            let clip_bottom = frame.clip.y + frame.clip.h;
            assert!((row.y - clip_bottom).abs() <= row.h / 2.0 && !frame.clip.covers(row),
                "Sapphire must straddle or start at the initial list boundary: {row:?}, {:?}", frame.clip);
            assert_eq!(loaded.take(), [] as [(); 0]);

            let mut search = Search::default();
            let mut turned = false;
            let at = loop {
                let frame = observe_list(window, &opened, ENTRY).expect("the preset picker remains open");
                match frame.next(&mut search).expect("Sapphire can be reached") {
                    PickStep::Turn(at, delta) => {
                        assert!(frame.clip.contains(at) && delta < 0.0);
                        wheel(window, at, delta);
                        turned = true;
                    }
                    PickStep::Press(at) => break at,
                }
            };
            assert!(turned, "Sapphire must be reached with the wheel");
            click_at(&ui, at.0, at.1);
            pump(60);
            assert!(!popup_roots(window).contains(&opened));
            assert_eq!(combo().accessible_value().as_deref(), Some(ENTRY));
            assert_eq!(loaded.take(), [()]);
            assert_eq!(ui.get_mat_name(), "Custom Sapphire");
            assert_eq!(ui.get_ri_val().to_bits(), 1.768_f32.to_bits());
        });
    }

    #[test]
    fn clipped_late_row_uses_the_mounted_popup_without_reversing() {
        on_ui_thread(|| {
            const ENTRY: &str = "Tutorial glass";
            let ui = TemplateSelectorUnit::new().expect("the real picker is built");
            let window = ui.window();
            let labels: Vec<SharedString> = (0..43).map(|row| match row {
                41 => ENTRY.into(),
                _ => format!("Material {row:02}").into(),
            }).collect();
            ui.global::<MaterialRulesModel>()
                .set_template_labels(ModelRc::new(VecModel::from(labels)));
            let selected = Calls::default();
            ui.global::<PhysicscolorModel>()
                .on_template_selected(selected.sink());
            let combo = || find(&ui, AccessibleRole::Combobox, "Preset Template");

            let before = popup_roots(window);
            assert!(opened_list(window, &before).is_err());
            click(&combo());
            pump(60);
            let opened = opened_list(window, &before).expect("one new popup from the click");
            let root = opened.upgrade().expect("the popup is mounted");
            let place = crate::harness_support::popups::placement(&root);
            assert!(place.dx.abs() > 0.5 || place.dy.abs() > 0.5,
                "the native popup requires a coordinate offset: {place:?}");
            let frame = observe_list(window, &opened, ENTRY).expect("the list reports its rows");
            let early = frame.target.expect("the distant row is mounted");
            assert!(!early.visible);
            assert!(early.rect.y > native_bounds(&root).y + frame.clip.h);
            assert_eq!(selected.take(), [] as [SharedString; 0]);

            let mut search = Search::default();
            let mut turns = 0;
            let at = loop {
                let frame = observe_list(window, &opened, ENTRY).expect("the same popup remains open");
                match frame.next(&mut search).expect("the later row can be reached") {
                    PickStep::Turn(at, delta) => {
                        assert!(frame.clip.contains(at) && delta < 0.0, "direction reversed");
                        wheel(window, at, delta);
                        turns += 1;
                    }
                    PickStep::Press(at) => {
                        assert!(frame.clip.contains(at));
                        break at;
                    }
                }
            };
            assert!(turns > 1);
            click_at(&ui, at.0, at.1);
            pump(60);
            assert!(!popup_roots(window).contains(&opened));
            assert_eq!(selected.take(), [SharedString::from(ENTRY)]);
            assert_eq!(combo().accessible_value().as_deref(), Some(ENTRY));
        });
    }
}
