//! The end of a mirror sync without a coordinator: a scenario writes designs into the library
//! itself and then ends a sync that names them.

use super::{library_source::registered_source, survivors::REGISTERED};

/// Ends a sync in `ui` that wrote the entries `new` and `updated`.
///
/// Returns `false` when no window's library or library source is registered. UI thread only.
#[must_use]
pub fn finish_mirror(ui: &crate::MainWindow, new: &[i64], updated: &[i64]) -> bool {
    let database = REGISTERED.with(|cell| {
        cell.borrow()
            .as_ref()
            .and_then(|registered| registered.database.upgrade())
    });
    let (Some(db), Some(source)) = (database, registered_source()) else {
        return false;
    };
    crate::gui::harness_finish_mirror(ui, &db, &source, new, updated);
    true
}
