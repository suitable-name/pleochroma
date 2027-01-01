//! All-or-nothing file writes.
//!
//! The implementation and its tests live in
//! [`pleochroma_net::atomic_write`] (the lowest crate the worker and the key-file code of
//! `pleochroma-net` both build on); this module keeps the worker's `crate::blocks::atomic_write`
//! path for its callers.

pub use pleochroma_net::atomic_write::{
    FileSet, StagedFolder, check_file_set, existing_ancestor, recover_file_set,
    recover_replaced_dir, replace_dir_atomic, replace_dir_atomic_then, replace_file_set, sync_dir,
    write_atomic, write_atomic_with, write_private_key_atomic,
};
