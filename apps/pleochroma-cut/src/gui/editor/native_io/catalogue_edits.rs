//! Pending local edits that a prepared native Save must let land before publication.

use super::CatalogueSource;
use crate::gui::{vault_write::VaultIdentity, window_local::window_local};
use std::{
    rc::{Rc, Weak},
    sync::Arc,
};

struct Edit {
    entry_id: i64,
    vault: Arc<VaultIdentity>,
    reply: Weak<()>,
}

impl Edit {
    fn is_pending(&self) -> bool {
        self.reply.strong_count() != 0
    }
}

window_local! {
    static EDITS: Vec<Edit>, holds: |edits| edits.iter().any(Edit::is_pending);
}

/// Marks an edit from submission until its reply has updated the editor or is dropped.
#[must_use = "retain the guard in the write reply"]
pub(in crate::gui) fn pending_catalogue_edit(entry_id: i64, vault: &Arc<VaultIdentity>) -> Rc<()> {
    let reply = Rc::new(());
    EDITS.with_mut(|edits| {
        edits.retain(Edit::is_pending);
        edits.push(Edit {
            entry_id,
            vault: Arc::clone(vault),
            reply: Rc::downgrade(&reply),
        });
    });
    reply
}

pub(super) fn edits_pending(source: &CatalogueSource) -> bool {
    EDITS.with_mut(|edits| {
        edits.retain(Edit::is_pending);
        edits.iter().any(|edit| {
            let matching_entry = edit.entry_id == source.row.id;
            matching_entry && source.belongs_to(&edit.vault)
        })
    })
}
