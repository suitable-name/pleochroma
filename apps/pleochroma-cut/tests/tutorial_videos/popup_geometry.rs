//! Geometry and identity for controls in embedded popup windows on the tutorial testing backend.
//!
//! The harness keeps Slint's native popup mode disabled, so this helper rejects a popup whose
//! adapter differs from the main window instead of guessing a screen coordinate.

use crate::{support::ElementHandle, targets::Spot};
use pleochroma_cut::{
    MainWindow,
    harness_support::popups::{Placement, placement, popup_offset},
};
use slint::{
    ComponentHandle, Window,
    private_unstable_api::re_exports::{ItemRc, WindowInner},
};
use std::{collections::HashSet, ops::ControlFlow, rc::Rc};
use uiprobe::{AccessibleRole, view::WindowView};

pub struct PopupGeometry {
    component: &'static str,
    local_x: f32,
    local_y: f32,
    width: f32,
    height: f32,
    offset_x: f32,
    offset_y: f32,
    types_and_ids: HashSet<(String, String)>,
}

/// Shifts `spot` from an active popup window's own coordinates into the main window's logical
/// coordinates when the element behind it belongs to that popup.
pub fn map_to_window(ui: &MainWindow, spot: Spot) -> Spot {
    map_to_surface(ui.window(), spot)
}

/// Maps popup-local bounds into the coordinates of their owning window.
pub fn map_to_surface(window: &Window, mut spot: Spot) -> Spot {
    let Some(element) = spot.handle.as_ref() else {
        return spot;
    };
    let Some(type_name) = element.type_name() else {
        return spot;
    };
    let id = element.id().unwrap_or_default();
    let (dx, dy) = popup_offset(window, &type_name, &id, spot.center());
    spot.x += dx;
    spot.y += dy;
    spot
}

type PopupTypes = HashSet<(String, String)>;

fn popup_types(root: &ItemRc) -> PopupTypes {
    let mut keys = HashSet::new();
    let mut collect = |item: &ItemRc| {
        for index in 0..item.element_count().unwrap_or_default() {
            for (name, id) in item.element_type_names_and_ids(index).unwrap_or_default() {
                keys.insert((name.to_string(), id.to_string()));
            }
        }
        ControlFlow::<()>::Continue(())
    };
    let _ = collect(root);
    let _ = root.visit_descendants(&mut collect);
    keys
}

/// A geometry snapshot reused for the journal's hit test of all window elements.
pub struct PopupSpots(Vec<(Placement, PopupTypes)>);

impl PopupSpots {
    pub fn of(window: &Window) -> Self {
        let inner = WindowInner::from_pub(window);
        Self(inner.active_popups().iter().map(|popup| {
            let root = ItemRc::new_root(popup.component.clone());
            (placement(&root), popup_types(&root))
        }).collect())
    }

    pub fn map(&self, mut spot: Spot) -> Spot {
        if self.0.is_empty() {
            return spot;
        }
        let Some(element) = spot.handle.as_ref() else {
            return spot;
        };
        let Some(name) = element.type_name() else {
            return spot;
        };
        let key = (name.to_string(), element.id().unwrap_or_default().to_string());
        let (x, y) = spot.center();
        if let Some((place, _)) = self.0.iter().rev().find(|(place, keys)| {
            (place.left..=place.left + place.width).contains(&x)
                && (place.top..=place.top + place.height).contains(&y)
                && keys.contains(&key)
        }) {
            spot.x += place.dx;
            spot.y += place.dy;
        }
        spot
    }
}

impl PopupGeometry {
    pub(crate) fn find(ui: &MainWindow, component: &'static str) -> Result<Self, String> {
        let inner = WindowInner::from_pub(ui.window());
        let main_adapter = inner.window_adapter();
        let popups = inner.active_popups();
        let mut candidates = Vec::new();
        let mut observed = Vec::new();
        for popup in popups.iter() {
            let root = ItemRc::new_root(popup.component.clone());
            let types_and_ids = popup_types(&root);
            let mut names: Vec<_> = types_and_ids.iter().map(|(name, _)| name.clone()).collect();
            names.sort();
            names.dedup();
            let contains_component = names.iter().any(|name| name == component);
            observed.push(names);
            if !contains_component {
                continue;
            }
            let popup_adapter = root
                .window_adapter()
                .ok_or_else(|| format!("{component} popup has no window adapter"))?;
            if !Rc::ptr_eq(&main_adapter, &popup_adapter) {
                return Err(format!(
                    "{component} popup belongs to a different native window"
                ));
            }
            let place = placement(&root);
            let (width, height) = (place.width, place.height);
            let (offset_x, offset_y) = (place.dx, place.dy);
            if !width.is_finite()
                || !height.is_finite()
                || width <= 0.0
                || height <= 0.0
                || !offset_x.is_finite()
                || !offset_y.is_finite()
            {
                return Err(format!(
                    "{component} popup has invalid mapped geometry: {width}x{height} at ({offset_x}, {offset_y})"
                ));
            }
            candidates.push(Self {
                component,
                local_x: place.left,
                local_y: place.top,
                width,
                height,
                offset_x,
                offset_y,
                types_and_ids,
            });
        }
        match candidates.len() {
            1 => Ok(candidates.remove(0)),
            count => Err(format!(
                "expected exactly one active {component} popup, found {count}; active popup element types: {observed:?}"
            )),
        }
    }

    fn owns(&self, element: &ElementHandle, spot: &Spot) -> bool {
        let type_name = element.type_name().map(|name| name.to_string());
        let id = element.id().map_or_default(|id| id.to_string());
        let belongs = type_name.is_some_and(|name| self.types_and_ids.contains(&(name, id)));
        belongs
            && spot.x + spot.w / 2.0 >= self.local_x
            && spot.x + spot.w / 2.0 <= self.local_x + self.width
            && spot.y + spot.h / 2.0 >= self.local_y
            && spot.y + spot.h / 2.0 <= self.local_y + self.height
    }

    pub(crate) fn map_spot(&self, mut spot: Spot) -> Spot {
        spot.x += self.offset_x;
        spot.y += self.offset_y;
        spot
    }

    pub(crate) fn control(
        &self,
        ui: &MainWindow,
        label: &str,
        role: AccessibleRole,
    ) -> Result<Spot, String> {
        self.control_where(ui, label, role, |text| text == label)
    }

    /// The one control of the popup whose label starts with `prefix`, for a label that ends in a
    /// shortcut or a sentence ("Duplicate this tier, inserted right after it (Ctrl+D).").
    pub(crate) fn control_start(
        &self,
        ui: &MainWindow,
        prefix: &str,
        role: AccessibleRole,
    ) -> Result<Spot, String> {
        self.control_where(ui, prefix, role, |text| text.starts_with(prefix))
    }

    fn control_where(
        &self,
        ui: &MainWindow,
        label: &str,
        role: AccessibleRole,
        wanted: impl Fn(&str) -> bool,
    ) -> Result<Spot, String> {
        let view = WindowView::of("MainWindow", ui);
        let matches: Vec<_> = view
            .root
            .query_descendants()
            .match_accessible_role(role)
            .find_all()
            .into_iter()
            .filter(|element| {
                element
                    .accessible_label()
                    .is_some_and(|text| wanted(text.as_str()))
            })
            .map(|element| {
                let spot = Spot::of(&element);
                (element, spot)
            })
            .filter(|(element, spot)| self.owns(element, spot))
            .collect();
        match matches.len() {
            1 => {
                let (_, spot) = matches
                    .into_iter()
                    .next()
                    .ok_or("popup control disappeared")?;
                let spot = self.map_spot(spot);
                if spot.usable(view.size) {
                    Ok(spot)
                } else {
                    Err(format!(
                        "{label:?} in {} popup is outside the main window after mapping",
                        self.component
                    ))
                }
            }
            count => Err(format!(
                "expected one {role:?} labelled {label:?} in {} popup, found {count}",
                self.component
            )),
        }
    }
}
