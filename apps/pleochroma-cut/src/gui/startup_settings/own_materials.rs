//! What the start's read of the cutter's own materials found, and what is said about a saved
//! material that is not in the list.

use crate::settings::model::DEFAULT_MATERIAL;

/// What the read of the own materials at the start found.
#[derive(Debug, Clone, Default)]
pub(in crate::gui) struct OwnMaterialsAtStart {
    /// The materials could not be read at all.
    pub read_failed: bool,
    /// One entry per damaged row that was left out: its name, when it can be read.
    pub damaged: Vec<Option<String>>,
}

impl OwnMaterialsAtStart {
    /// Whether the material `name` may be in the library although the list does not hold it:
    /// the list is known to be incomplete there.
    #[must_use]
    pub(in crate::gui) fn may_hold(&self, name: &str) -> bool {
        self.read_failed
            || self.damaged.iter().any(|damaged| {
                damaged
                    .as_deref()
                    .is_none_or(|damaged| damaged.eq_ignore_ascii_case(name))
            })
    }
}

/// What the start says about the saved material `saved`, `found` in the list or not: `None`
/// when it is there, or when the library may hold it all the same.
#[must_use]
pub(super) fn missing_material_notice(
    saved: &str,
    found: bool,
    own: &OwnMaterialsAtStart,
) -> Option<String> {
    (!found && !own.may_hold(saved))
        .then(|| format!("Material '{saved}' no longer exists; using {DEFAULT_MATERIAL}."))
}
