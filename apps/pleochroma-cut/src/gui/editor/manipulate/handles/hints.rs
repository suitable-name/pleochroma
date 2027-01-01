//! Selection hint updates shared by frame refresh and hover exit.

use super::{SESSION, selection_key};
use crate::{MainWindow, PreferencesModel};
use pleochroma_editor::manipulate::selection_hint::{HintChange, SelectionContext, hint_change};
use slint::ComponentHandle as _;

/// Updates a changed selection-hint context when hover, drag and Slice leave the line free.
///
/// Called after handle placement and on hover exit, so a deferred context does not need a later
/// preview frame to become visible. `driven_by` is the relation the angle of the target's tier
/// follows, if any.
pub(super) fn refresh(ui: &MainWindow, driven_by: Option<String>) {
    if !super::hint_line_is_free(ui) {
        return;
    }
    let Some((key, label, shown)) = SESSION.with(|cell| {
        cell.target.as_ref().map(|target| {
            let shown = super::drawn_handles(target, driven_by.is_none(), None);
            (selection_key(target), target.label.clone(), shown)
        })
    }) else {
        return;
    };
    let context = SelectionContext {
        key,
        label,
        driven_by,
        large_handles: ui.global::<PreferencesModel>().get_large_handles(),
        shown,
    };
    let change =
        SESSION.with(|cell| hint_change(cell.selection_hint_context.as_ref(), &context));
    if change == HintChange::Keep {
        return;
    }
    SESSION.with_mut(|cell| cell.selection_hint_context = Some(context));
    if let HintChange::Show(hint) = change {
        super::show_selection_hint(ui, &hint);
    } else if SESSION.with_mut(|cell| std::mem::take(&mut cell.hover_hint_active)) {
        super::slice::resting_hint(ui);
    }
}
