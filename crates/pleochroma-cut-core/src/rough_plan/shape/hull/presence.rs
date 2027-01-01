//! Whether a registered hull has a mesh, answered from the registry's table alone.

use super::{Entry, Registry, registry};

/// Whether hull `id` has a mesh beside its outline. Only the registry's table is read: a scaled
/// or edited copy that nobody holds is not built, so a window may ask this in a click.
#[must_use]
pub fn has_mesh(id: u64) -> bool {
    entry_has_mesh(&registry(), id)
}

/// [`has_mesh`] in a registry the caller has locked (the lock is not reentrant).
fn entry_has_mesh(reg: &Registry, id: u64) -> bool {
    match reg.entries.get(&id) {
        Some(Entry::Root(shape)) => shape.mesh.is_some(),
        Some(Entry::Edited(_)) => true,
        Some(Entry::Scaled(copy)) => entry_has_mesh(reg, copy.root),
        None => false,
    }
}
