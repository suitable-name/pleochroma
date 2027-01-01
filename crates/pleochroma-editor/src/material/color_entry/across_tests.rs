//! The across color of a pleochroic row: the ordinary ray at its swatch's path.

use super::*;

/// The across color is the ordinary-ray color of a pleochroic row at its swatch's path; a
/// one-color row and a preset give their own swatch, and Custom gives none.
#[test]
fn across_colors_gives_the_ordinary_ray_color_of_a_pleochroic_row() {
    let sapphire = GemMaterial::sapphire();
    let items = color_entries(&sapphire, &[]);
    let variants = listed_variants(&sapphire, &[]);
    let across = across_colors(&sapphire, &items, &variants);
    assert_eq!(across.len(), items.len());
    assert_eq!(across.last(), Some(&None), "Custom has no second color");
    let yellow = items
        .iter()
        .position(|item| item.label == "Yellow")
        .expect("Sapphire lists its Yellow variant");
    let rgb = across[yellow].expect("a pleochroic variant has an across color");
    let variant = variants
        .iter()
        .find(|variant| variant.key == "sapphire.yellow")
        .expect("Sapphire lists its Yellow variant");
    let colors = body_colors(
        &variant.absorption,
        face_up_swatch_path(variant.unit, variant.reference_path_mm),
        Illuminant::D65,
    );
    assert_eq!(
        Some(rgb),
        Some(colors.o_ray.srgb),
        "across the axis is the ordinary ray"
    );
    assert_ne!(
        Some(rgb),
        Some(colors.e_ray.srgb),
        "not the extraordinary ray"
    );
    assert_eq!(
        items[yellow].swatch_rgb(),
        Some(rgb),
        "face-up shows the ordinary ray too"
    );
    assert_eq!(
        across[0],
        Some(
            body_colors(
                &sapphire.absorption,
                face_up_swatch_path(sapphire.absorption_unit, MATERIAL_DEFAULT_REFERENCE_PATH_MM,),
                Illuminant::D65,
            )
            .o_ray
            .srgb
        ),
        "the material's own tile shows the ordinary ray across the axis"
    );
    // A one-color host's rows and the generic presets give their own swatch.
    let diamond = GemMaterial::diamond();
    let diamond_items = color_entries(&diamond, &[]);
    let diamond_variants = listed_variants(&diamond, &[]);
    let diamond_across = across_colors(&diamond, &diamond_items, &diamond_variants);
    for (item, second) in diamond_items.iter().zip(&diamond_across) {
        assert_eq!(*second, item.swatch_rgb(), "{}", item.label);
    }
}
