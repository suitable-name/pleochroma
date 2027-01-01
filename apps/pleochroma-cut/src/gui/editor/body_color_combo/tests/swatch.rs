//! The design's face-up color and the row of the list last shown.

use super::*;
use crate::gui::render::render_body_color::shown_swatch;

/// The design's face-up color, from a fresh list.
fn swatch_of(design: &Design) -> Option<[u8; 3]> {
    let shown = shown_colors(&ShownList::default(), design, &[], &[]);
    design_swatch(design, &[], &shown)
}

/// A Custom Color with a different color in each of the two directions.
fn two_direction_color() -> VariantChoice {
    VariantChoice {
        key: CUSTOM_VARIANT_KEY.to_owned(),
        label: CUSTOM_VARIANT_LABEL.to_owned(),
        absorption: AbsorptionTensor::uniaxial(
            vec![AbsorptionBand::energy(540.0, 3000.0, 0.6)],
            vec![AbsorptionBand::energy(450.0, 3000.0, 0.3)],
        ),
        unit: AbsorptionUnit::PerMm,
        reference_path_mm: 5.0,
    }
}

#[test]
fn a_custom_color_has_a_swatch_of_its_own() {
    let plain = design_with(sapphire());
    let shown = shown_colors(&ShownList::default(), &plain, &[], &[]);
    assert_eq!(swatch_of(&plain), shown.items[0].swatch_rgb());
    assert!(swatch_of(&plain).is_some());

    let mut custom = design_with(sapphire().with_color_variant(Some(two_direction_color())));
    custom.girdle_diameter_mm = Some(9.0);
    let host = host_material(&custom, &[]);
    let at_nine = shown_swatch(&custom.material, 9.0, host.as_deref());
    assert!(at_nine.is_some());
    assert_eq!(swatch_of(&custom), at_nine);
    assert_ne!(at_nine, shown_swatch(&custom.material, 5.0, host.as_deref()));

    let mut diamond = design_named("Diamond");
    diamond.material.body_color_override = Some([0.3, 0.1, 0.7]);
    for width_mm in [Some(9.0), None] {
        diamond.girdle_diameter_mm = width_mm;
        assert!(swatch_of(&diamond).is_some(), "{width_mm:?}");
    }

    let nameless = design_with(MaterialSelection::none());
    let shown = shown_colors(&ShownList::default(), &nameless, &[], &[]);
    assert_eq!(swatch_of(&nameless), shown.items[0].swatch_rgb());
}

#[test]
fn a_color_row_is_read_from_the_list_that_was_shown() {
    let list = ShownList::default();
    assert_eq!(own_row(&list, &sapphire()), 0);

    let shown = shown_colors(&list, &design_with(sapphire()), &[], &[]);
    assert_eq!(own_row(&list, &sapphire()), 0);

    let (at, key) = shown
        .items
        .iter()
        .enumerate()
        .find_map(|(at, item)| match &item.entry {
            ColorEntry::Variant { key } => Some((at, key.clone())),
            _ => None,
        })
        .expect("Sapphire ships variants");
    let row = i32::try_from(at).expect("a small index");
    let picked = with_color_row(&list, sapphire(), &sapphire(), row);
    assert_eq!(
        picked.color_variant_override.as_ref().map(|c| c.key.as_str()),
        Some(key.as_str())
    );
    shown_colors(&list, &design_with(picked.clone()), &[], &[]);
    assert_eq!(own_row(&list, &picked), row);

    let triple = sapphire().with_body_color(Some(CUSTOM_RGB));
    let shown = shown_colors(&list, &design_with(triple.clone()), &[], &[]);
    let last_row = i32::try_from(shown.items.len() - 1).expect("a short list");
    assert_eq!(own_row(&list, &triple), last_row);
}
