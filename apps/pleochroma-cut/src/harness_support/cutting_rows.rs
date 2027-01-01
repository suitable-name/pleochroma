//! Rows of the cutting table for staged scenarios.

/// The value of `AngleItem::index_list` for these indices, for a staged row.
#[must_use]
pub fn index_list(texts: &[&str]) -> slint::SharedString {
    crate::gui::index_list::join(texts)
}
