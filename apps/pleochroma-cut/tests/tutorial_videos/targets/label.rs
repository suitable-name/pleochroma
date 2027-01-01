//! Lookups by accessible label below an element, and their forms scoped to a component (a
//! dialog's own element tree).

use super::{Spot, WindowView, first_usable};
use crate::{debug_log, support::ElementHandle};

/// The first visible element below `root` whose accessible label starts with `prefix`.
#[must_use]
pub(super) fn label_starting(
    root: &ElementHandle,
    prefix: &str,
    window: (f32, f32),
) -> Option<Spot> {
    let wanted = prefix.to_owned();
    first_usable(
        &root
            .query_descendants()
            .match_predicate(move |e| {
                e.accessible_label()
                    .is_some_and(|l| l.starts_with(wanted.as_str()))
            })
            .find_all(),
        window,
    )
}

/// The first visible element below `root` with exactly this accessible label.
#[must_use]
pub(super) fn label_below(
    root: &ElementHandle,
    label: &str,
    window: (f32, f32),
) -> Option<Spot> {
    let wanted = label.to_owned();
    first_usable(
        &root
            .query_descendants()
            .match_predicate(move |e| e.accessible_label().is_some_and(|l| l == wanted))
            .find_all(),
        window,
    )
}

/// The first visible element under `component` whose accessible label starts with `prefix`.
#[must_use]
pub fn run_label_start_in(view: &WindowView, component: &str, prefix: &str) -> Option<Spot> {
    let root = view
        .root
        .query_descendants()
        .match_inherits(component)
        .find_first()?;
    let found = label_starting(&root, prefix, view.size);
    debug_log::lookup(
        "label start in component",
        &(component, prefix),
        found.as_ref(),
    );
    found
}

/// The first visible element under `component` with exactly this accessible label.
#[must_use]
pub fn run_label_in(view: &WindowView, component: &str, label: &str) -> Option<Spot> {
    let root = view
        .root
        .query_descendants()
        .match_inherits(component)
        .find_first()?;
    let found = label_below(&root, label, view.size);
    debug_log::lookup("label in component", &(component, label), found.as_ref());
    found
}
