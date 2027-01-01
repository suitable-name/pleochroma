//! The color variants a zone color can be: those of the stone's material that fit it.

use crate::material::estimated_note;
use pleochroma::optics::materials::{
    GemMaterial,
    variants::{ColorVariant, TensorRank, VariantProblem, built_in_variants, tensor_rank},
};
use pleochroma_cut_core::material::pattern::{EXACT_COLOR_KEY, PatternColor};

/// The suffix the list adds to the label of a variant the pattern holds but the material no longer
/// lists (a saved variant that was deleted, or a pattern opened on another material).
const KEPT_SUFFIX: &str = "(Kept In Pattern)";

/// Whether `variant` can be a zone color on `material` when a zone color may have at most rank
/// `rank` (`allowed_rank` of the stone's material).
///
/// A variant that passes `ColorVariant::validate_for` fits. Otherwise it fits only when its one
/// problem is the rank rule and the variant has exactly the rank `rank`: a material the model
/// calls isotropic while the cutter's stone may show two colors (`two_colors_allowed`) takes
/// colors of its allowed uniaxial rank.
fn fits(variant: &ColorVariant, material: &GemMaterial, rank: TensorRank) -> bool {
    match variant.validate_for(material) {
        Ok(()) => true,
        Err(VariantProblem::RankMismatch { .. }) => tensor_rank(&variant.absorption) == rank,
        Err(_) => false,
    }
}

/// The color variants of `material` that can be a zone color of a stone made of it.
///
/// The built-in variants of its material (the Material Default first), then `user`, the
/// cutter's saved ones that belong to `material`, each only if it fits the stone (`fits`, so
/// `rank` is the highest rank a zone color may have on the stone).
///
/// A custom material has no built-in variants; its list is the cutter's saved ones. `user` is the
/// caller's stored list: an empty slice lists the built-in ones only.
#[must_use]
pub fn zone_variants(
    material: &GemMaterial,
    rank: TensorRank,
    user: &[ColorVariant],
) -> Vec<ColorVariant> {
    let mut variants = built_in_variants(&material.name);
    variants.extend(
        user.iter()
            .filter(|variant| variant.material.eq_ignore_ascii_case(&material.name))
            .cloned(),
    );
    variants.retain(|variant| fits(variant, material, rank));
    variants
}

/// The sentence under the Variant menu for an estimated built-in variant (`"Estimated: <first
/// source line>"`), or `None` for any other variant.
#[must_use]
pub fn estimated_line(variant: &ColorVariant) -> Option<String> {
    estimated_note(&variant.provenance)
}

/// The labels of the variant menu for a zone holding `color`, and the entry the zone has (`-1`
/// when it holds no variant).
///
/// A variant the pattern holds that `variants` does not list is added at the end, so the menu
/// never shows a variant the zone does not have.
#[must_use]
pub fn variant_menu(variants: &[ColorVariant], color: &PatternColor) -> (Vec<String>, i32) {
    let mut labels: Vec<String> = variants
        .iter()
        .map(|variant| {
            if estimated_line(variant).is_some() {
                format!("{} (Estimated)", variant.label)
            } else {
                variant.label.clone()
            }
        })
        .collect();
    let at = match color {
        PatternColor::Variant { key, label, .. } => {
            let found = variants.iter().position(|variant| variant.key == *key);
            Some(found.unwrap_or_else(|| {
                // The stone's own exact color needs no note: it is what the stone looks like.
                if key == EXACT_COLOR_KEY {
                    labels.push(label.clone());
                } else {
                    labels.push(format!("{label} {KEPT_SUFFIX}"));
                }
                labels.len() - 1
            }))
        }
        _ => None,
    };
    let index = at.and_then(|at| i32::try_from(at).ok()).unwrap_or(-1);
    (labels, index)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma::optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        materials::{
            AbsorptionUnit,
            variants::{VariantProvenance, host_rank},
        },
    };
    use pleochroma_cut_core::material::pattern::ZoneColor;

    fn variant(key: &str, label: &str) -> ColorVariant {
        ColorVariant {
            key: key.to_owned(),
            label: label.to_owned(),
            material: "Sapphire".to_owned(),
            absorption: AbsorptionTensor::uniaxial(Vec::new(), Vec::new()),
            unit: AbsorptionUnit::PerMm,
            reference_path_mm: 7.0,
            provenance: VariantProvenance::User,
        }
    }

    /// A colored uniaxial variant of `material`: one energy band per ray, inside the limits a
    /// saved variant is checked against.
    fn colored_variant(key: &str, label: &str, material: &str) -> ColorVariant {
        let mut variant = variant(key, label);
        variant.material = material.to_owned();
        variant.absorption = AbsorptionTensor::uniaxial(
            vec![AbsorptionBand::energy(540.0, 3000.0, 0.6)],
            vec![AbsorptionBand::energy(450.0, 3000.0, 0.3)],
        );
        variant
    }

    #[test]
    fn a_sapphire_lists_its_default_first_and_only_variants_that_fit_it() {
        let host = GemMaterial::sapphire();
        let list = zone_variants(&host, host_rank(&host), &[]);
        assert_eq!(list[0].key, "sapphire.default");
        assert!(list.iter().any(|variant| variant.key == "sapphire.yellow"));
        for variant in &list {
            assert_eq!(variant.validate_for(&host), Ok(()), "{}", variant.key);
        }
        assert_eq!(host_rank(&host), TensorRank::Uniaxial);
    }

    #[test]
    fn a_custom_material_has_no_built_in_variants() {
        let mut host = GemMaterial::sapphire();
        host.name = "My Own Corundum".to_owned();
        assert_eq!(
            zone_variants(&host, host_rank(&host), &[]),
            [] as [ColorVariant; 0]
        );
    }

    #[test]
    fn zone_variants_take_the_user_variants_as_given() {
        let host = GemMaterial::sapphire();
        let built_ins = zone_variants(&host, host_rank(&host), &[]);
        let mine = colored_variant("user.mine", "Mine", "Sapphire");
        let list = zone_variants(&host, host_rank(&host), &[mine]);
        assert_eq!(list.len(), built_ins.len() + 1);
        assert_eq!(list[..built_ins.len()], built_ins[..]);
        let added = list.last().expect("the user variant is listed");
        assert_eq!(added.key, "user.mine");
        assert_eq!(added.label, "Mine");
    }

    #[test]
    fn zone_variants_keep_only_the_user_variants_that_fit_the_host() {
        let sapphire = GemMaterial::sapphire();
        let built_ins = zone_variants(&sapphire, host_rank(&sapphire), &[]).len();
        // A saved variant of another material is not listed on this stone.
        let other = colored_variant("user.other", "Other", "Ruby");
        assert_eq!(
            zone_variants(&sapphire, host_rank(&sapphire), &[other]).len(),
            built_ins
        );
        // A material the model calls isotropic takes a uniaxial color only when the stone's
        // allowed rank says two colors may show.
        let diamond = GemMaterial::by_name("Diamond").expect("built in");
        assert_eq!(host_rank(&diamond), TensorRank::Isotropic);
        let clear = colored_variant("user.clear", "Clear", "Diamond");
        let diamond_built_ins = zone_variants(&diamond, TensorRank::Isotropic, &[]);
        assert_eq!(
            zone_variants(
                &diamond,
                TensorRank::Isotropic,
                std::slice::from_ref(&clear)
            ),
            diamond_built_ins
        );
        let two_colors = zone_variants(&diamond, TensorRank::Uniaxial, &[clear]);
        assert_eq!(two_colors.len(), diamond_built_ins.len() + 1);
        assert_eq!(
            two_colors.last().map(|variant| variant.key.as_str()),
            Some("user.clear")
        );
    }

    #[test]
    fn the_menu_marks_an_estimated_built_in_variant() {
        let mut estimated = variant("sapphire.x", "Pink");
        estimated.provenance = VariantProvenance::BuiltIn {
            sources: vec!["Cr3+ bands; estimated".to_owned()],
            fit_record: None,
            estimated: true,
        };
        let none = PatternColor::Single(ZoneColor::unsolved([50.0, 20.0, 80.0]));
        let (labels, _) = variant_menu(&[estimated, variant("user.a", "Mine")], &none);
        assert_eq!(labels, ["Pink (Estimated)", "Mine"]);
    }

    #[test]
    fn only_an_estimated_built_in_has_an_estimated_line() {
        let mut estimated = variant("sapphire.x", "X");
        estimated.provenance = VariantProvenance::BuiltIn {
            sources: vec!["Fe3+ bands; estimated".to_owned()],
            fit_record: None,
            estimated: true,
        };
        assert_eq!(
            estimated_line(&estimated).as_deref(),
            Some("Estimated: Fe3+ bands; estimated")
        );
        assert_eq!(estimated_line(&variant("user.a", "A")), None);
        estimated.provenance = VariantProvenance::BuiltIn {
            sources: vec!["Rossman".to_owned()],
            fit_record: None,
            estimated: false,
        };
        assert_eq!(estimated_line(&estimated), None);
    }

    #[test]
    fn the_menu_marks_the_variant_the_zone_has_and_keeps_one_the_list_lacks() {
        let list = [variant("a.one", "One"), variant("a.two", "Two")];
        let two = PatternColor::from_variant(&list[1]);
        assert_eq!(
            variant_menu(&list, &two),
            (vec!["One".to_owned(), "Two".to_owned()], 1)
        );
        let custom = PatternColor::Single(ZoneColor::unsolved([50.0, 20.0, 80.0]));
        assert_eq!(variant_menu(&list, &custom).1, -1);
        let gone = PatternColor::from_variant(&variant("user.gone", "Mine"));
        let (labels, index) = variant_menu(&list, &gone);
        assert_eq!(labels.len(), 3);
        assert_eq!(index, 2);
        assert_eq!(labels[2], "Mine (Kept In Pattern)");
    }
}
