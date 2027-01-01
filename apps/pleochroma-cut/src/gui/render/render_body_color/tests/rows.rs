//! The rows of the control's list.

use super::*;

#[test]
fn a_pleochroic_host_lists_its_variants_and_no_generic_presets() {
    let none = MaterialSelection::none();
    let list = list_of(&sapphire(), &none);
    let view = list_view(&list, 0.0);
    assert!(view.presets.is_empty(), "no one-color presets for Sapphire");
    assert_eq!(view.legacy, None);
    assert_eq!(view.rows[0].label, "Material Default");
    assert!(
        view.rows.iter().any(|row| row.label == "Mine"),
        "the saved variant is listed after the built-in ones"
    );
    assert!(
        view.rows.iter().all(|row| row.swatch.is_some()),
        "every row has a dot"
    );
    let custom = view.custom.expect("Custom is always listed");
    assert_eq!(custom.index, list.items.len() - 1, "Custom is last");
    assert_eq!(custom.swatch, None);
    for row in &view.rows {
        assert!(!row.tip.is_empty(), "{} has a tooltip", row.label);
    }
}

#[test]
fn an_isotropic_host_lists_the_nine_presets_between_the_variants_and_custom() {
    let list = list_of(&diamond(), &MaterialSelection::none());
    let view = list_view(&list, 0.0);
    assert_eq!(view.presets.len(), BODY_COLOR_PRESETS.len());
    assert_eq!(view.legacy, None);
    assert!(
        view.rows.iter().all(|row| row.label != "Mine"),
        "a Sapphire variant is not listed for Diamond"
    );
    for (row, preset) in view.presets.iter().zip(&BODY_COLOR_PRESETS) {
        assert_eq!(row.label, preset.label);
        assert_eq!(
            row.swatch,
            Some(display_rgb_for_stone(preset.absorption_rgb, 0.0))
        );
    }
    // The presets are contiguous, so the popup can number them from the first.
    for (n, row) in view.presets.iter().enumerate() {
        assert_eq!(row.index, view.presets[0].index + n);
    }
    assert!(view.custom.expect("Custom").index > view.presets[8].index);
}

#[test]
fn the_dots_of_the_presets_and_variants_follow_the_stone_size() {
    let list = list_of(&diamond(), &MaterialSelection::none());
    let small = list_view(&list, 5.0);
    let large = list_view(&list, 14.0);
    assert_ne!(
        small.presets[1].swatch, large.presets[1].swatch,
        "a preset dot darkens with the stone"
    );
    let list = list_of(&sapphire(), &MaterialSelection::none());
    let mine = |view: &ListView| {
        view.rows
            .iter()
            .find(|row| row.label == "Mine")
            .and_then(|row| row.swatch)
    };
    assert_ne!(
        mine(&list_view(&list, 5.0)),
        mine(&list_view(&list, 14.0)),
        "so does a variant dot"
    );
    // The Material Default dot follows the Stone Size like the other rows.
    let default = |view: &ListView| view.rows[0].swatch;
    assert_eq!(view_label(&list_view(&list, 5.0)), "Material Default");
    assert_ne!(
        default(&list_view(&list, 5.0)),
        default(&list_view(&list, 14.0)),
        "so does the Material Default dot"
    );
    // At the 7 mm default (and with no size set) it is the swatch of the combo row.
    assert_eq!(
        default(&list_view(&list, 0.0)),
        default(&list_view(&list, 7.0))
    );
    assert_eq!(
        default(&list_view(&list, 7.0)),
        list.items[0].swatch_rgb(),
        "the 7 mm dot is the combo's swatch"
    );
}

/// The label of the first row of the popup (Material Default).
fn view_label(view: &ListView) -> &str {
    view.rows[0].label.as_str()
}

#[test]
fn an_old_single_color_on_a_pleochroic_host_gets_the_legacy_row_and_note() {
    let shown = with_triple(BODY_COLOR_PRESETS[1].absorption_rgb);
    let list = list_of(&sapphire(), &shown);
    let view = list_view(&list, 0.0);
    let legacy = view.legacy.expect("a legacy row");
    assert!(legacy.label.starts_with("Legacy:"), "{}", legacy.label);
    assert_eq!(view.presets, [] as [RowView; 0]);
    assert_eq!(legacy_note(&shown, Some(&sapphire())), LEGACY_NOTE);

    let control = control_view(&input(ColorTarget::View, &shown, &list));
    assert_eq!(control.choice, legacy.index);
    assert_eq!(control.summary, legacy.label);
    assert!(control.swatch.is_some(), "it keeps rendering as saved");

    // Neither an isotropic host, a variant, no color nor an unresolved host has the note.
    assert_eq!(legacy_note(&shown, Some(&diamond())), "");
    assert_eq!(
        legacy_note(&with_variant(named_choice()), Some(&sapphire())),
        ""
    );
    assert_eq!(
        legacy_note(&MaterialSelection::none(), Some(&sapphire())),
        ""
    );
    assert_eq!(legacy_note(&shown, None), "");
}

#[test]
fn a_view_with_no_resolvable_material_lists_the_one_color_choices() {
    let list = color_list(None, &[], &MaterialSelection::none());
    let view = list_view(&list, 0.0);
    assert_eq!(list.rank, TensorRank::Isotropic);
    assert_eq!(view.presets.len(), BODY_COLOR_PRESETS.len());
    assert!(view.custom.is_some());
}
