//! The custom materials' specific gravities, for the carat estimate of a cutting sheet.

use super::Catalogue;
use pleochroma_cut_core::native::CustomMaterialSnapshot;
use pleochroma_editor::material_lookup::custom_specific_gravity;

impl Catalogue {
    /// The `(name, specific gravity)` pairs of the custom materials that record one: the
    /// library's, and that of `from_file` (the material the design file carries) where the
    /// library has no material of its name, as [`Catalogue::open`] takes the material itself.
    #[must_use]
    pub fn specific_gravity(
        &self,
        from_file: Option<(&str, &CustomMaterialSnapshot)>,
    ) -> Vec<(String, f64)> {
        let from_file = from_file.filter(|(name, _)| {
            !self
                .snapshots
                .iter()
                .any(|(known, _)| known.eq_ignore_ascii_case(name))
        });
        custom_specific_gravity(
            self.snapshots
                .iter()
                .map(|(name, snapshot)| (name.as_str(), snapshot))
                .chain(from_file),
        )
    }
}
