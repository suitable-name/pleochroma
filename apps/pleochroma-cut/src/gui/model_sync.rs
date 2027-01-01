//! A Slint `for` over another model object builds every row again.
//!
//! - [`sync_rows`] keeps rows with the same key that stay in order.
//! - [`push_rows`] updates rows whose position is their identity.
//! - [`patch_rows`] updates particular fields in each row.
//! - [`change_row`] changes one row in place.
//! - [`set_options`] replaces a drop-down or segment list when its entries change.
//! - [`tracked_rows`] reads a list as a dependency of a pure callback's binding.
//! - [`kept_id`] clears an open row's id when that row is gone.

pub(in crate::gui) use pleochroma_ui_kit::rows::{
    RowSync, change_row, kept_id, patch_rows, push_rows, set_options, sync_rows, tracked_rows,
};
#[cfg(test)]
pub(in crate::gui) use pleochroma_ui_kit::rows::watch;
