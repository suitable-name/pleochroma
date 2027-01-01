//! The design-library UI.
//!
//! It covers browsing and searching ([`diagram_list`], [`search`]), a design's metadata
//! ([`detail`]), copying detail fields ([`clipboard`]), local import, organize and export
//! ([`local`]), and switching between the local database and a remote worker's library with
//! a pull-mirror sync ([`remote`]). `repairs` mends stored rows once after the start.

pub mod clipboard;
pub mod detail;
pub mod diagram_list;
mod list_cursor;
pub mod local;
pub(in crate::gui) mod own_writes;
mod read_access;
pub mod remote;
pub(in crate::gui) mod repairs;
pub(in crate::gui) mod row_write;
pub mod search;
pub(in crate::gui) mod status;
pub mod tutorial_state;
