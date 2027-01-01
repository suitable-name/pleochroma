//! A list of the windows and presenters that follow a preference, and the way to tell them.

use crate::gui::window_local::WindowLocal;

/// Who is told when a preference changes. A sink answers `false` once its window is gone.
pub(super) struct Sinks<T>(Vec<Box<dyn FnMut(T) -> bool>>);

impl<T> Default for Sinks<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

/// Tells `sink` the value in force and keeps it, unless its window is gone already.
pub(super) fn register<T: Copy + 'static>(
    sinks: &'static WindowLocal<Sinks<T>>,
    now: T,
    mut sink: impl FnMut(T) -> bool + 'static,
) {
    if sink(now) {
        sinks.with_mut(|list| list.0.push(Box::new(sink)));
    }
}

/// Tells every sink. The list is out of its holder meanwhile, so a sink may register another one.
pub(super) fn notify<T: Copy + 'static>(sinks: &'static WindowLocal<Sinks<T>>, value: T) {
    let mut list = sinks.take();
    list.0.retain_mut(|sink| sink(value));
    sinks.with_mut(|current| {
        list.0.append(&mut current.0);
        *current = list;
    });
}
