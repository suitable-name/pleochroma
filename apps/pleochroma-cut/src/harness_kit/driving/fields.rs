//! Edits and reads visible, enabled text fields, and touches fields, sliders, number boxes and
//! combo boxes.

use super::{
    Hit,
    keys::{stroke_for, type_text},
    locate_where,
    pointer::click,
    scroll::field_point,
};
use crate::{
    KeyboardHolder,
    harness_effects::judges::field_step::{Step, step_and_restore, step_combo},
    harness_kit::{HarnessApp, WindowView, effects::Credit, pump, reach},
    harness_routes::control::Control,
    harness_support::{focus_is_in, keyboard_holder},
};
use slint::{
    platform::Key,
    private_unstable_api::re_exports::{
        AccessibleStringProperty, ItemRc, ItemWeak, ScrollBehavior, WindowInner, WindowKind,
        builtin_functions,
    },
};
use std::{cell::RefCell, ops::ControlFlow, time::Duration};
use uiprobe::{AccessibleRole, ElementHandle};

/// Touches one enabled field: a text field gets the text it holds, a slider or number box is
/// stepped and put back.
///
/// Recorded as covered only when that worked.
///
/// # Errors
///
/// The text did not read back, or the value did not move or did not come back. The message
/// starts with the role and the key of the control.
pub fn touch(root: &ElementHandle, control: &uiprobe::view::Control) -> Result<(), String> {
    let handle = &control.handle;
    let credit = Credit::touched(root, handle);
    record_enclosing_sites(root, handle);
    let worked = touch_value(control.role, &|| Ok(handle.clone()));
    credit.judge(worked.is_ok());
    worked.map_err(|why| format!("{}: {why}", control.key()))
}

/// Picks another entry of an enabled combo box and puts the shown one back.
///
/// A click opens the list and Escape closes it; the arrow keys then step the box and step it back.
/// Recorded as covered only when that worked. `whole` is the view of the whole window: the open
/// list is a popup and lies outside the component a state looks at.
///
/// # Errors
///
/// The list did not open, shows no entry, or the box did not change and come back. The message
/// starts with the role and the key of the control.
pub fn touch_combo(
    whole: &WindowView,
    window: &slint::Window,
    control: &uiprobe::view::Control,
) -> Result<(), String> {
    let trees = scope_trees(window, whole)
        .map_err(|why| format!("{}: capture field scope: {why}", control.key()))?;
    let field = FieldIdentity::new(&trees, control)?;
    drop(trees);
    touch_current(whole, window, &|| Some(whole.clone()), &field)
}

/// Touches the enabled fields belonging to the current panel or popup.
///
/// Each field is addressed inside a freshly resolved owner before it is read, changed, or
/// restored. The first view provides the set of fields the state has to exercise.
/// A state can defer one field whose selection replaces the rest of the form.
pub fn touch_scoped_fields(
    whole: &WindowView,
    window: &slint::Window,
    scope: &dyn Fn() -> Option<WindowView>,
    admits: &dyn Fn(&uiprobe::view::Control) -> bool,
    deferred_key: Option<&str>,
) -> (usize, Vec<String>) {
    let Some(initial) = scope() else {
        return (0, vec!["the intended field owner is not mounted".to_owned()]);
    };
    let trees = match scope_trees(window, &initial) {
        Ok(trees) => trees,
        Err(why) => return (0, vec![why]),
    };
    let mut problems = Vec::new();
    let mut fields: Vec<_> = initial.controls().into_iter()
        .filter(|control| {
            control.enabled && control.opacity > 0.0
                && control.width > 0.0 && control.height > 0.0
                && matches!(control.role, AccessibleRole::TextInput | AccessibleRole::Slider
                    | AccessibleRole::Spinbox | AccessibleRole::Combobox)
                && admits(control)
        })
        .filter_map(|control| match FieldIdentity::new(&trees, &control) {
            Ok(field) => Some(field),
            Err(why) => {
                problems.push(why);
                None
            }
        }).collect();
    // Retain weak field identities only while controls are touched.
    drop(trees);
    // A pick can rebuild the other fields. Touch combo boxes last, ending with
    // the field the caller identified as replacing the form.
    fields.sort_by_key(|field| {
        (deferred_key == Some(field.key.as_str()), field.site.role == AccessibleRole::Combobox)
    });
    let mut touched = 0;
    for field in &fields {
        match touch_current(whole, window, scope, field) {
            Ok(()) => touched += 1,
            Err(why) => problems.push(why),
        }
    }
    (touched, problems)
}

struct FieldIdentity {
    key: String,
    site: FieldSite,
    home: ItemWeak,
    live: RefCell<ItemWeak>,
    named_row: Option<FieldOwner>,
    owner: Option<FieldOwner>,
}

struct FieldSite {
    kind: String,
    id: String,
    label: String,
    role: AccessibleRole,
}

#[derive(Clone, PartialEq, Eq)]
struct FieldOwner {
    id: String,
    kind: String,
    label: String,
    role: AccessibleRole,
}

impl FieldIdentity {
    fn new(trees: &[ItemRc], control: &uiprobe::view::Control) -> Result<Self, String> {
        let item = item_for_handle(trees, &control.handle).map_err(|why| {
            format!("{}: cannot identify the mounted field: {why}", control.key())
        })?;
        let site = FieldSite {
            kind: control.type_name.clone(),
            id: control.id.clone(),
            label: control.label.clone(),
            role: control.role,
        };
        let mut ancestors = Vec::new();
        let home = trees.iter().find(|root| ancestry(root, &item, &mut ancestors))
            .ok_or_else(|| format!("{}: cannot capture the mounted field's home tree", control.key()))?;
        let named_row = named_row(&ancestors);
        let owner = unique_owner(std::slice::from_ref(home), ancestors, &site);
        Ok(Self {
            key: control.key(),
            site,
            home: home.downgrade(),
            live: RefCell::new(item.downgrade()),
            named_row,
            owner,
        })
    }

    fn resolve(&self, window: &slint::Window, scope: &WindowView) -> Result<ElementHandle, String> {
        let trees = scope_trees(window, scope)?;
        let home = self.home.upgrade().filter(|root| trees.contains(root))
            .ok_or("the field's original home tree is no longer in scope")?;
        let home = std::slice::from_ref(&home);
        let item = self.mounted_item(home)?;
        // A clipped item is dropped from Slint's public element queries. Reveal this
        // exact item through its enclosing Flickables before looking up its control.
        item.try_scroll_into_visible(ScrollBehavior::Instant);
        let control = one_field(scope.elements().into_iter()
            .filter_map(uiprobe::view::Control::from_handle)
            .filter(|control| control.enabled && control.opacity > 0.0 && control.width > 0.0 && control.height > 0.0)
            .filter(|control| same_item_site(&item, &control.handle))
            .filter(|control| self.site.matches_control(control)))
            .map_err(|why| format!("reveal live, enabled control: {why}"))?;
        // Cross-check the exposed handle against the live tree. A coincident clone
        // must never stand in for the item we asked Slint to reveal.
        let current = item_for_handle(home, &control.handle)
            .map_err(|why| format!("verify revealed control's native identity: {why}"))?;
        if current != item {
            return Err("the visible control is another mounted item".to_owned());
        }
        Ok(control.handle)
    }

    fn mounted_item(&self, trees: &[ItemRc]) -> Result<ItemRc, String> {
        let live = self.live.borrow().upgrade();
        let owner = self.owner.as_ref().map(|expected| {
            one_field(items_matching(trees, |item| expected.matches(item)).into_iter())
                .map_err(|why| format!("cannot identify the field's owner: {why}"))
        }).transpose()?;
        if let Some(item) = live {
            if !trees.iter().any(|root| contains_item(root, &item)) || !self.site.matches_item(&item) {
                return Err("the original item is outside its mounted scope or changed site".to_owned());
            }
            if self.matches_named_row(trees, &item)
                && owner.as_ref().is_none_or(|root| contains_item(root, &item)) {
                return Ok(item);
            }
            // A repeater can retain its native item while changing the row that owns it.
            // Find the original logical row again before reading or writing.
        }
        let (Some(root), Some(expected)) = (owner, &self.owner) else {
            return Err("the field was recreated or reused without a unique named owner".to_owned());
        };
        let candidates = items_matching(&[root], |item| self.site.matches_item(item));
        let at_site = candidates.len();
        let same_row = candidates.into_iter().filter(|item| self.matches_named_row(trees, item))
            .collect::<Vec<_>>();
        let in_row = same_row.len();
        let rebuilt = one_field(same_row.into_iter()).map_err(|why| {
            format!(
                "rebind exact field at {:?} {} {:?}: {why}; {at_site} exact sites, {in_row} in the original row",
                expected.role, expected.kind, expected.id,
            )
        })?;
        *self.live.borrow_mut() = rebuilt.downgrade();
        Ok(rebuilt)
    }

    fn matches_named_row(&self, trees: &[ItemRc], item: &ItemRc) -> bool {
        self.named_row.as_ref().is_none_or(|expected| {
            let mut ancestors = Vec::new();
            trees.iter().any(|root| ancestry(root, item, &mut ancestors))
                && named_row(&ancestors).as_ref() == Some(expected)
        })
    }
}

impl FieldSite {
    fn matches_control(&self, control: &uiprobe::view::Control) -> bool {
        (control.role, &control.type_name, &control.id, &control.label)
            == (self.role, &self.kind, &self.id, &self.label)
    }

    fn matches_item(&self, item: &ItemRc) -> bool {
        item.accessible_role() == self.role
            && has_debug_site(item, &self.kind, &self.id)
            && item_label(item).as_deref().unwrap_or_default() == self.label
    }
}

impl FieldOwner {
    fn of(item: &ItemRc) -> Option<Self> {
        let (kind, id) = item.element_type_names_and_ids(0)?.into_iter().next()?;
        let role = item.accessible_role();
        let label = if matches!(role, AccessibleRole::ListItem | AccessibleRole::Groupbox) {
            item.accessible_string_property(AccessibleStringProperty::Label).unwrap_or_default()
        } else {
            slint::SharedString::default()
        };
        (!id.is_empty() || !label.is_empty()).then(|| Self {
            id: id.to_string(),
            kind: kind.to_string(),
            label: label.to_string(),
            role,
        })
    }

    fn matches(&self, item: &ItemRc) -> bool {
        Self::of(item).as_ref() == Some(self)
    }
}

/// Finds the deepest unique named owner. Repeated rows are identified by their
/// accessible name before falling back to an enclosing qualified site.
fn unique_owner(trees: &[ItemRc], ancestors: Vec<ItemRc>, site: &FieldSite) -> Option<FieldOwner> {
    let owners = ancestors.into_iter().filter_map(|root| {
        let owner = FieldOwner::of(&root)?;
        (items_matching(trees, |candidate| owner.matches(candidate)).len() == 1
            && items_matching(&[root], |candidate| site.matches_item(candidate)).len() == 1)
            .then_some(owner)
    }).collect::<Vec<_>>();
    owners.iter().find(|owner| !owner.label.is_empty()).or_else(|| owners.first()).cloned()
}

fn named_row(ancestors: &[ItemRc]) -> Option<FieldOwner> {
    ancestors.iter().filter_map(FieldOwner::of).find(|owner| !owner.label.is_empty())
}

/// Builds the current ancestor chain, nearest first.
fn ancestry(root: &ItemRc, item: &ItemRc, path: &mut Vec<ItemRc>) -> bool {
    if root == item {
        return true;
    }
    let mut child = root.first_child();
    while let Some(next) = child {
        if ancestry(&next, item, path) {
            path.push(root.clone());
            return true;
        }
        child = next.next_sibling();
    }
    false
}

fn one_field<T>(mut matches: impl Iterator<Item = T>) -> Result<T, String> {
    let found = matches.next().ok_or("the field's original site is no longer mounted")?;
    if matches.next().is_some() {
        return Err("more than one field has this site and owner".to_owned());
    }
    Ok(found)
}

fn item_label(item: &ItemRc) -> Option<slint::SharedString> {
    item.accessible_string_property(AccessibleStringProperty::Label)
        .filter(|label| !label.trim().is_empty())
        .or_else(|| item.accessible_string_property(AccessibleStringProperty::PlaceholderText))
        .filter(|label| !label.trim().is_empty())
}

/// Bridges the public test handle to Slint's native item without accessing the
/// handle's private weak pointer. The rectangle is only a same-frame corroborator.
fn same_item_site(item: &ItemRc, handle: &ElementHandle) -> bool {
    let (Some(kind), Some(id), Some(role)) = (handle.type_name(), handle.id(), handle.accessible_role()) else {
        return false;
    };
    let extent = handle.size();
    let geometry = item.geometry();
    item.accessible_role() == role
        && builtin_functions::item_absolute_position(item.clone()) == handle.absolute_position()
        && slint::LogicalSize::new(geometry.size.width, geometry.size.height) == extent
        && has_debug_site(item, &kind, &id)
        && handle.accessible_label().is_none_or(|label| {
            item.accessible_string_property(AccessibleStringProperty::Label).as_ref() == Some(&label)
        })
}

fn has_debug_site(item: &ItemRc, kind: &str, id: &str) -> bool {
    (0..item.element_count().unwrap_or_default()).any(|index| {
        item.element_type_names_and_ids(index)
            .and_then(|names| names.into_iter().next())
            .is_some_and(|(native_kind, native_id)| native_kind.as_str() == kind && native_id.as_str() == id)
    })
}

fn item_for_handle(trees: &[ItemRc], handle: &ElementHandle) -> Result<ItemRc, String> {
    one_field(items_matching(trees, |item| item.is_visible() && same_item_site(item, handle)).into_iter())
}

fn contains_item(root: &ItemRc, target: &ItemRc) -> bool {
    root == target || root.visit_descendants(|item| {
        if item == target { ControlFlow::Break(()) } else { ControlFlow::Continue(()) }
    }).is_some()
}

fn items_matching(roots: &[ItemRc], matches: impl Fn(&ItemRc) -> bool) -> Vec<ItemRc> {
    let mut found = Vec::new();
    for root in roots {
        if matches(root) {
            found.push(root.clone());
        }
        let _ = root.visit_descendants(|item| {
            if matches(item) {
                found.push(item.clone());
            }
            ControlFlow::<()>::Continue(())
        });
    }
    found
}

/// The accessible list of the expected menu in the top mounted popup. A menu
/// with the same title in the background or in a lower popup cannot own this pass.
///
/// # Errors
///
/// The expected menu is absent, belongs to another item tree, or is ambiguous.
pub fn top_menu_scope(
    whole: &WindowView,
    window: &slint::Window,
    title: &str,
) -> Result<WindowView, String> {
    let inner = WindowInner::from_pub(window);
    let primary = ItemRc::new_root(inner.component());
    let popups = inner.active_popups();
    let top = popups.iter().rev()
        .find(|popup| !matches!(popup.window_kind, WindowKind::ToolTip))
        .map(|popup| ItemRc::new_root(popup.component.clone()))
        .ok_or_else(|| format!("expected native menu {title:?}, but no popup is mounted"))?;
    let trees: Vec<_> = std::iter::once(primary)
        .chain(popups.iter().map(|popup| ItemRc::new_root(popup.component.clone())))
        .collect();
    let controls = whole.root.query_descendants()
        .match_accessible_role(AccessibleRole::List)
        .match_accessible_label(title)
        .find_all();
    let mut owned = controls.into_iter().filter(|handle| {
        item_for_handle(&trees, handle).is_ok_and(|item| contains_item(&top, &item))
    });
    let root = owned.next()
        .ok_or_else(|| format!("the top mounted popup does not own native menu {title:?}"))?;
    if owned.next().is_some() {
        return Err(format!("the top mounted popup owns more than one native menu {title:?}"));
    }
    Ok(WindowView::subtree(&format!("{}/{title}", whole.name), root, whole.size))
}

fn scope_trees(window: &slint::Window, scope: &WindowView) -> Result<Vec<ItemRc>, String> {
    let inner = WindowInner::from_pub(window);
    let primary = ItemRc::new_root(inner.component());
    let popups = inner.active_popups().iter()
        .filter_map(|popup| Some((popup.parent_item.upgrade()?, ItemRc::new_root(popup.component.clone()))))
        .collect::<Vec<_>>();
    let all = std::iter::once(primary).chain(popups.iter().map(|(_, root)| root.clone())).collect::<Vec<_>>();
    let root = item_for_handle(&all, &scope.root)
        .map_err(|why| format!("cannot identify the mounted field scope: {why}"))?;
    let mut mounted = vec![root];
    for (parent, popup) in popups {
        if !mounted.contains(&popup) && mounted.iter().any(|root| contains_item(root, &parent)) {
            mounted.push(popup);
        }
    }
    Ok(mounted)
}

fn touch_current(
    whole: &WindowView,
    window: &slint::Window,
    scope: &dyn Fn() -> Option<WindowView>,
    field: &FieldIdentity,
) -> Result<(), String> {
    let attempt = || {
        let locate = || {
            let view = scope().ok_or("the field owner is no longer mounted")?;
            field.resolve(window, &view)
        };
        let (handle, _) = field_point(whole, window, &locate)
            .map_err(|why| format!("reach current field: {why}"))?;
        let owner = scope().ok_or("the field owner is no longer mounted")?;
        let credit = Credit::touched(&owner.root, &handle);
        record_enclosing_sites(&owner.root, &handle);
        let worked = if field.site.role == AccessibleRole::Combobox {
            pick_and_put_back(whole, window, field, &locate)
        } else {
            touch_value(field.site.role, &|| field_point(whole, window, &locate).map(|(handle, _)| handle))
        };
        credit.judge(worked.is_ok());
        worked
    };
    attempt().map_err(|why| format!("{}: {why}", field.key))
}

fn field_value(field: &ElementHandle) -> Result<String, String> {
    field.accessible_value().map(|value| value.to_string())
        .ok_or_else(|| "the field has no readable value".to_owned())
}

fn touch_value(
    role: AccessibleRole,
    field: &dyn Fn() -> Result<ElementHandle, String>,
) -> Result<(), String> {
    let mut read = || field_value(&field()?);
    if role == AccessibleRole::TextInput {
        let held = read()?;
        field()?.set_accessible_value(held.clone());
        pump(20);
        return if read()? == held {
            Ok(())
        } else {
            Err(format!("did not keep the text {held:?}"))
        };
    }
    step_and_restore(&mut read, &mut |step| {
        let live = field()?;
        match step {
            Step::Up => live.invoke_accessible_increment_action(),
            Step::Down => live.invoke_accessible_decrement_action(),
        }
        pump(20);
        Ok(())
    })
}

fn pick_and_put_back(
    whole: &WindowView,
    window: &slint::Window,
    identity: &FieldIdentity,
    field: &dyn Fn() -> Result<ElementHandle, String>,
) -> Result<(), String> {
    let mut read = || {
        let handle = field().map_err(|why| format!("read current combo: {why}"))?;
        field_value(&handle)
    };
    let entries = open_and_close_list(whole, window, identity, field)?;
    step_combo(entries, &mut read, &mut |step| {
        let handle = field().map_err(|why| format!("reach combo for keyboard step: {why}"))?;
        if !focus_is_in(window, &handle) {
            // A selection may have mounted a fresh field. Reopen its list to regain focus.
            open_and_close_list(whole, window, identity, field)
                .map_err(|why| format!("restore combo keyboard focus: {why}"))?;
        }
        let key = match step {
            Step::Up => Key::DownArrow,
            Step::Down => Key::UpArrow,
        };
        stroke_for(window, key, 20);
        Ok(())
    }).map_err(|why| format!("step and restore combo selection: {why}"))
}

fn open_and_close_list(
    whole: &WindowView,
    window: &slint::Window,
    identity: &FieldIdentity,
    field: &dyn Fn() -> Result<ElementHandle, String>,
) -> Result<usize, String> {
    let (handle, at) = field_point(whole, window, field)
        .map_err(|why| format!("reach combo before opening list: {why}"))?;
    if handle.accessible_expanded() == Some(true) {
        return Err("the combo list was already open before the press".to_owned());
    }
    let combo = identity.live.borrow().clone();
    let before = open_popup_roots(window);
    click(window, at);
    pump(20);

    // The dropdown can occlude its own anchor and extend the public element query.
    // Inspect only the new native popup attached to the exact combo while it is open.
    let popup = opened_combo_list(window, &combo, &before)?;
    let entries = items_matching(std::slice::from_ref(&popup), |item| {
        item.accessible_role() == AccessibleRole::ListItem
    }).len();
    let popup = popup.downgrade();
    stroke_for(window, Key::Escape, 20);
    if open_popup_roots(window).contains(&popup) {
        return Err("Escape did not dismiss the pressed combo's popup".to_owned());
    }
    let handle = field().map_err(|why| format!("resolve combo after Escape: {why}"))?;
    if handle.accessible_expanded() == Some(true) || !focus_is_in(window, &handle) {
        return Err("closing the list did not return the keyboard to the field".to_owned());
    }
    Ok(entries)
}

fn open_popup_roots(window: &slint::Window) -> Vec<ItemWeak> {
    WindowInner::from_pub(window).active_popups().iter()
        .map(|popup| ItemRc::new_root(popup.component.clone()).downgrade()).collect()
}

fn opened_combo_list(
    window: &slint::Window,
    combo: &ItemWeak,
    before: &[ItemWeak],
) -> Result<ItemRc, String> {
    let anchor = combo.upgrade().ok_or("the pressed combo was unmounted when its list opened")?;
    let inner = WindowInner::from_pub(window);
    let popups = inner.active_popups();
    let mut new_popups = 0;
    let mut owned = popups.iter().filter_map(|popup| {
        let root = ItemRc::new_root(popup.component.clone());
        if before.contains(&root.downgrade()) {
            return None;
        }
        new_popups += 1;
        popup.parent_item.upgrade()
            .filter(|parent| contains_item(&anchor, parent)).map(|_| root)
    });
    let focus = inner.focus_item.borrow().upgrade();
    let popup = owned.next();
    if owned.next().is_some() {
        return Err("the press opened multiple lists owned by this combo".to_owned());
    }
    let popup = popup.ok_or_else(|| {
        format!("the press opened {new_popups} new popups, none attached to this combo")
    })?;
    if !focus.is_some_and(|item| contains_item(&popup, &item)) {
        return Err("the combo opened its list but the list did not take keyboard focus".to_owned());
    }
    Ok(popup)
}

/// Records the ids of the enclosing elements of `field` that have an id and no interactive role.
///
/// These are the sites of field wrappers whose root is larger than the field (a caption or a
/// label beside it, as in `RoughField` or `SavedPlanCard`), which `record_wrappers` of the
/// coverage recorder misses because it only looks inside the field's own rectangle. A wrapper
/// holds one interactive element, so containing the field marks it as used. Plain containers on
/// the way are recorded too; they match no inventory entry.
fn record_enclosing_sites(root: &ElementHandle, field: &ElementHandle) {
    let at = field.absolute_position();
    let size = field.size();
    if size.width <= 0.0 || size.height <= 0.0 || !root.is_valid() {
        return;
    }
    let role = field.accessible_role();
    let is_field = |element: &ElementHandle| {
        let p = element.absolute_position();
        let s = element.size();
        element.accessible_role() == role
            && (p.x - at.x).abs() < 0.6
            && (p.y - at.y).abs() < 0.6
            && (s.width - size.width).abs() < 0.6
            && (s.height - size.height).abs() < 0.6
    };
    let mut ids: Vec<String> = Vec::new();
    let _: Option<()> = root.visit_descendants(|element| {
        let p = element.absolute_position();
        let s = element.size();
        let encloses = p.x <= at.x + 0.6
            && p.y <= at.y + 0.6
            && p.x + s.width + 0.6 >= at.x + size.width
            && p.y + s.height + 0.6 >= at.y + size.height;
        let plain = element
            .accessible_role()
            .is_none_or(|r| r == AccessibleRole::None);
        if encloses
            && plain
            && let Some(id) = element.id().filter(|id| !id.is_empty())
            && element
                .visit_descendants(|inner| {
                    if is_field(&inner) {
                        ControlFlow::Break(())
                    } else {
                        ControlFlow::Continue(())
                    }
                })
                .is_some()
        {
            ids.push(id.to_string());
        }
        ControlFlow::Continue(())
    });
    for id in ids {
        uiprobe::coverage::record_site_id(&id);
    }
}

/// Replaces a field's text and checks that it reads back.
///
/// # Errors
///
/// The field is unavailable, the input could not be sent, or the field did not keep the text.
pub fn type_into(app: &HarnessApp, control: Control<'_>, text: &str) -> Result<Credit, String> {
    let found = locate_field(app, control)?;
    let credit = Credit::touched(&found.target.view.root, &found.element);
    let window = found.target.window(app);
    click(window, found.at);
    let written = uiprobe::view::press(window, "Ctrl+A")
        .and_then(|()| uiprobe::view::press(window, "Backspace"));
    if let Err(why) = written {
        credit.failed();
        return Err(format!("cannot replace the text of {:?}: {why:?}", control.label()));
    }
    type_text(window, text);
    if field_text(app, control).as_deref() == Some(text) {
        Ok(credit)
    } else {
        credit.failed();
        Err(format!("the text of {:?} did not read back", control.label()))
    }
}

/// Clicks a visible, enabled text field and waits for it to have the keyboard.
///
/// # Errors
///
/// The field is unavailable or its text input does not receive focus.
pub fn focus_field(app: &HarnessApp, control: Control<'_>) -> Result<(), String> {
    let found = locate_field(app, control)?;
    let window = found.target.window(app);
    click(window, found.at);
    let label = control.label();
    reach(&format!("keyboard focus in {label:?}"), Duration::from_secs(2), || {
        matches!(keyboard_holder(window), KeyboardHolder::Line | KeyboardHolder::Text)
            && focus_is_in(window, &found.element)
    })
    .map_err(|why| format!("{why}; keyboard holder: {:?}", keyboard_holder(window)))
}

/// The text of a visible, enabled field.
#[must_use]
pub fn field_text(app: &HarnessApp, control: Control<'_>) -> Option<String> {
    locate_field(app, control).ok()?.element.accessible_value().map(|value| value.to_string())
}

fn locate_field(app: &HarnessApp, control: Control<'_>) -> Result<Hit, String> {
    locate_where(app, control.role(AccessibleRole::TextInput), |element| {
        element.accessible_role() == Some(AccessibleRole::TextInput)
    })
}

#[cfg(test)]
mod tests;
