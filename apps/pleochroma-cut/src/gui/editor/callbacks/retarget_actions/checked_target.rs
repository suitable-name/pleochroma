//! The target material a Retarget check was made for.
//!
//! The check judges the proposal against one target: the selection the dialog's picker named
//! and, for a custom material, that catalogue entry's optics. The check keeps this value,
//! and Apply compares the live target with it and refuses on any difference, so reordering,
//! editing or removing a custom material between the check and Apply never commits a material
//! other than the one that was checked.

use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::MaterialSelection;

/// What Apply tells the cutter when the target moved after the check.
pub(super) const DRIFT_SENTENCE: &str = "The target material changed after this change was checked. \
     The check is being redone; apply again when it finishes.";

/// The selection and the catalogue entry it names, as the check saw them.
#[derive(Clone, PartialEq)]
pub(super) struct CheckedTarget {
    /// The material selection that would be stored on Apply.
    selection: MaterialSelection,
    /// The optics of the custom catalogue entry the selection names; `None` for a built-in
    /// material or none.
    catalogue_entry: Option<GemMaterial>,
}

impl CheckedTarget {
    /// The target `selection` stands for against `catalogue` (the custom materials).
    pub(super) fn of(selection: &MaterialSelection, catalogue: &[GemMaterial]) -> Self {
        let catalogue_entry = selection.name.as_deref().and_then(|name| {
            catalogue
                .iter()
                .find(|material| material.name.eq_ignore_ascii_case(name))
                .cloned()
        });
        Self {
            selection: selection.clone(),
            catalogue_entry,
        }
    }

    /// Whether `live` is another target than this one: another selection, or the same name
    /// with other optics (an edited custom material), or an entry that is gone.
    pub(super) fn drifted_from(&self, live: &Self) -> bool {
        self != live
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_checked_target_keeps_the_custom_material_under_another_case() {
        let selection = named("MY GARNET");
        let before = custom("My Garnet", 1.74);
        let after = custom("My Garnet", 1.6);
        let checked = CheckedTarget::of(&selection, std::slice::from_ref(&before));
        assert_eq!(checked.catalogue_entry, Some(before));
        assert!(checked.drifted_from(&CheckedTarget::of(&selection, &[after])));
    }

    fn named(name: &str) -> MaterialSelection {
        MaterialSelection {
            name: Some(name.to_string()),
            ..MaterialSelection::none()
        }
    }

    fn custom(name: &str, ri: f32) -> GemMaterial {
        let mut material = GemMaterial::diamond();
        material.name = name.to_string();
        material.dispersion = pleochroma::optics::dispersion::DispersionModel::Cauchy {
            a: ri,
            b: 0.0,
            c: 0.0,
        };
        material
    }

    /// The same picker position naming another material after a
    /// reorder is a different target.
    #[test]
    fn a_reordered_catalogue_is_a_different_target() {
        let (a, b) = (custom("A", 1.60), custom("B", 1.70));
        let checked = CheckedTarget::of(&named("A"), &[a.clone(), b.clone()]);
        // The picker's same combo index now names B.
        let live = CheckedTarget::of(&named("B"), &[b, a]);
        assert!(checked.drifted_from(&live));
    }

    /// An edit of the checked custom material (same name, other
    /// optics) and its removal are both drift; an unrelated entry is not.
    #[test]
    fn an_edited_or_removed_custom_material_is_drift_and_an_unrelated_one_is_not() {
        let selection = named("A");
        let checked = CheckedTarget::of(&selection, &[custom("A", 1.60)]);
        assert!(!checked.drifted_from(&CheckedTarget::of(&selection, &[custom("A", 1.60)])));
        assert!(checked.drifted_from(&CheckedTarget::of(&selection, &[custom("A", 1.65)])));
        assert!(checked.drifted_from(&CheckedTarget::of(&selection, &[])));
        let with_other = [custom("A", 1.60), custom("Other", 1.9)];
        assert!(!checked.drifted_from(&CheckedTarget::of(&selection, &with_other)));
    }

    #[test]
    fn a_built_in_target_does_not_drift_with_the_catalogue() {
        let selection = named("Diamond");
        let checked = CheckedTarget::of(&selection, &[]);
        let live = CheckedTarget::of(&selection, &[custom("A", 1.6)]);
        assert!(!checked.drifted_from(&live));
    }
}
