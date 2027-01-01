//! The desktop's read of the color variants a zone color can be: the cutter's saved ones from
//! the vault, with the shared rule (`pleochroma_editor::color_pattern::variants`) choosing which
//! of them and of the built-in ones fit the stone.

use pleochroma::optics::materials::{
    GemMaterial,
    variants::{ColorVariant, host_rank},
};
use pleochroma_vault::db::sqlite::Database;
use tracing::warn;

use crate::gui::optics::color_variant_store::user_color_variants;

/// The color variants of `host` that can be a zone color of a stone made of it: the built-in
/// variants of its material (the Material Default first), then the cutter's `saved` ones, by the
/// rank rule of the material itself.
///
/// `saved` is what [`saved_zone_variants`] read; an empty slice lists the built-in ones only.
#[must_use]
pub fn zone_variants(host: &GemMaterial, saved: &[ColorVariant]) -> Vec<ColorVariant> {
    pleochroma_editor::color_pattern::zone_variants(host, host_rank(host), saved)
}

/// The cutter's saved variants of the material called `material_name`, read from `db`. For a
/// worker: it reads the library. A vault that cannot be read lists none (logged): the zone picker
/// still offers the built-in ones.
#[must_use]
pub fn saved_zone_variants(db: &Database, material_name: &str) -> Vec<ColorVariant> {
    user_color_variants(db, material_name).unwrap_or_else(|error| {
        warn!("Saved colors of '{material_name}' could not be read: {error:#}");
        Vec::new()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::optics::color_variant_store::save_user_color_variant;
    use pleochroma::optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        materials::{AbsorptionUnit, variants::VariantProvenance},
    };

    #[test]
    fn the_cutters_saved_variants_follow_the_built_in_ones() {
        let db = Database::new(Some(":memory:")).expect("in-memory vault");
        assert_eq!(saved_zone_variants(&db, "Sapphire"), [] as [ColorVariant; 0]);
        let host = GemMaterial::sapphire();
        let mine = ColorVariant {
            key: String::new(),
            label: "Mine".to_owned(),
            material: "Sapphire".to_owned(),
            absorption: AbsorptionTensor::uniaxial(
                vec![AbsorptionBand::energy(540.0, 3000.0, 0.6)],
                vec![AbsorptionBand::energy(450.0, 3000.0, 0.3)],
            ),
            unit: AbsorptionUnit::PerMm,
            reference_path_mm: 7.0,
            provenance: VariantProvenance::User,
        };
        let key = save_user_color_variant(&db, &mine).expect("saved");
        let saved = saved_zone_variants(&db, "Sapphire");
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].label, "Mine");
        let list = zone_variants(&host, &saved);
        assert_eq!(list.last().map(|v| v.key.as_str()), Some(key.as_str()));
        assert_eq!(list.last().map(|v| v.label.as_str()), Some("Mine"));
        assert_eq!(list.len(), zone_variants(&host, &[]).len() + 1);
        assert_eq!(saved_zone_variants(&db, "Ruby"), [] as [ColorVariant; 0]);
    }

    #[test]
    fn an_unreadable_list_of_saved_colors_is_empty() {
        let folder = tempfile::tempdir().expect("temporary vault directory");
        let path = folder.path().join("vault.sqlite");
        let db = Database::new(path.to_str()).expect("file-backed vault");
        rusqlite::Connection::open(&path)
            .expect("a second connection")
            .execute_batch("DROP TABLE material_color_variants;")
            .expect("the table is dropped");
        assert_eq!(saved_zone_variants(&db, "Sapphire"), [] as [ColorVariant; 0]);
    }
}
