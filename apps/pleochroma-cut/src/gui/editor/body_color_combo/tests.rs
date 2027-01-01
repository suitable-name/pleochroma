use super::*;
use crate::gui::editor::state::{EditorState, parse_design_material_form};
use glam::Vec3;
use pleochroma::optics::{
    absorption::{AbsorptionBand, AbsorptionTensor},
    materials::AbsorptionUnit,
};
use pleochroma_cut_core::material::{CUSTOM_VARIANT_KEY, CUSTOM_VARIANT_LABEL, VariantChoice};
use pleochroma_editor::material::{body_color_from_index, body_color_options};

/// A triple no preset has.
const CUSTOM_RGB: [f32; 3] = [0.123, 0.456, 0.789];

fn preset_rgb(index: i32) -> [f32; 3] {
    body_color_from_index(index).expect("a preset index")
}

/// A design with `material` set, on the editor's fresh state.
fn design_with(material: MaterialSelection) -> Design {
    let mut design = EditorState::fresh().design.clone();
    design.material = material;
    design
}

fn sapphire() -> MaterialSelection {
    MaterialSelection {
        name: Some("Sapphire".to_owned()),
        ..MaterialSelection::none()
    }
}

/// The combo row of `entry` in the list just shown.
fn row_of(shown: &ShownColors, entry: &ColorEntry) -> i32 {
    let at = shown
        .items
        .iter()
        .position(|item| item.entry == *entry)
        .expect("the row is listed");
    i32::try_from(at).expect("a small index")
}

/// (builds, hits) of the list the slot holds.
fn counters(list: &ShownList) -> (u32, u32) {
    let slot = list.0.borrow();
    let shown = slot.as_ref().expect("a list was shown");
    (shown.builds, shown.hits)
}

/// The swatch key carries the host's absorption unit, so a change
/// of unit alone rebuilds the list, and an unchanged call reuses it in place (a hit builds
/// no owned key and copies no tensor).
#[test]
fn the_shown_list_rebuilds_on_a_unit_change_and_is_reused_otherwise() {
    let bands = |loss: f32| {
        AbsorptionTensor::uniaxial(
            vec![AbsorptionBand::new(450.0, 20.0, loss)],
            vec![AbsorptionBand::new(450.0, 20.0, loss * 0.25)],
        )
    };
    let mut host = GemMaterial::new_custom("Unit host", 1.77, 0.0, 0.0, [0.0; 3]);
    host.absorption = bands(0.04);
    host.absorption_unit = AbsorptionUnit::PerMm;
    let custom = vec![host.clone()];
    let design = design_with(MaterialSelection {
        name: Some("Unit host".to_owned()),
        ..MaterialSelection::none()
    });
    let list = ShownList::default();

    let first = shown_colors(&list, &design, &custom, &[]);
    assert_eq!(counters(&list), (1, 0));
    let again = shown_colors(&list, &design, &custom, &[]);
    assert_eq!(
        counters(&list),
        (1, 1),
        "the unchanged inputs reuse the list"
    );
    assert_eq!(first.across, again.across);
    assert!(
        Rc::ptr_eq(&first.items, &again.items),
        "a hit hands out the shared list, not a copy"
    );

    host.absorption_unit = AbsorptionUnit::ModelUnit;
    let custom = vec![host];
    let changed = shown_colors(&list, &design, &custom, &[]);
    assert_eq!(counters(&list), (2, 0), "a unit change alone rebuilds");
    assert_ne!(
        first.across, changed.across,
        "the swatch of the material's own row follows the unit"
    );
}

mod allocations;
mod swatch;

/// The material/RI parse of a whole material row with the color of row `color_index` on top.
fn material_for_apply(
    list: &ShownList,
    combo_index: i32,
    ri_override_text: &str,
    options: &[String],
    current: &MaterialSelection,
    color_index: i32,
) -> Result<MaterialSelection, String> {
    let material = parse_design_material_form(combo_index, ri_override_text, options, current)?;
    Ok(with_color_row(list, material, current, color_index))
}

#[test]
fn no_color_and_preset_colors_are_not_custom() {
    assert!(!is_custom(None));
    for index in 1..body_color_custom_index() {
        assert!(!is_custom(Some(preset_rgb(index))), "preset {index}");
    }
}

#[test]
fn a_non_preset_triple_is_custom() {
    assert!(is_custom(Some(CUSTOM_RGB)));
}

#[test]
fn the_custom_entry_is_always_the_last_option() {
    let options = body_color_options();
    assert_eq!(
        usize::try_from(body_color_custom_index()).unwrap(),
        options.len() - 1
    );
    assert_eq!(
        body_color_index_for(Some(CUSTOM_RGB)),
        body_color_custom_index()
    );
}

#[test]
fn apply_keeps_a_custom_triple_when_custom_is_selected() {
    let current = MaterialSelection::default().with_body_color(Some(CUSTOM_RGB));
    let applied = with_body_color_choice(
        MaterialSelection::default(),
        body_color_custom_index(),
        &current,
    );
    assert_eq!(applied.body_color_override, Some(CUSTOM_RGB));
}

#[test]
fn apply_resolves_presets_and_the_default_as_before() {
    let current = MaterialSelection::default().with_body_color(Some(CUSTOM_RGB));
    let none = MaterialSelection::default();
    assert_eq!(
        with_body_color_choice(MaterialSelection::default(), 0, &current).body_color_override,
        None
    );
    assert_eq!(
        with_body_color_choice(MaterialSelection::default(), 2, &current).body_color_override,
        Some(preset_rgb(2)),
        "choosing a preset replaces the custom triple"
    );
    assert_eq!(
        with_body_color_choice(MaterialSelection::default(), 2, &none).body_color_override,
        Some(preset_rgb(2))
    );
}

#[test]
fn apply_design_material_keeps_a_custom_triple() {
    let current = MaterialSelection::default().with_body_color(Some(CUSTOM_RGB));
    let options = vec!["(none)".to_owned(), "Diamond".to_owned()];
    let list = ShownList::default();
    // The material row is left on "(none)", no RI text, and the color combo sits
    // on its Custom entry: the triple stays.
    let applied = material_for_apply(&list, 0, "", &options, &current, body_color_custom_index())
        .expect("the form parses");
    assert_eq!(applied.body_color_override, Some(CUSTOM_RGB));
    // The plain material parse drops the color when the species changes ...
    let parsed = parse_design_material_form(1, "", &options, &current).expect("parses");
    assert_eq!(parsed.name.as_deref(), Some("Diamond"));
    assert_eq!(parsed.body_color_override, None);
    // ... but the combo is authoritative, so a Custom selection keeps the triple
    // through a species change too.
    let switched = material_for_apply(&list, 1, "", &options, &current, body_color_custom_index())
        .expect("the form parses");
    assert_eq!(switched.name.as_deref(), Some("Diamond"));
    assert_eq!(switched.body_color_override, Some(CUSTOM_RGB));
}

#[test]
fn apply_keeps_the_lch_bands_for_custom_and_drops_them_for_a_preset() {
    let rows = vec![[460.0f32, 45.0, 0.25]];
    let current = MaterialSelection::default().with_body_color_bands(
        Some(CUSTOM_RGB),
        Some(rows.clone()),
        Some(2.0),
    );
    let options = vec!["(none)".to_owned()];
    let list = ShownList::default();
    let kept = material_for_apply(&list, 0, "", &options, &current, body_color_custom_index())
        .expect("parses");
    assert_eq!(kept.body_color_bands_override, Some(rows));
    assert_eq!(kept.absorption_path_scale_override, Some(2.0));
    let preset = material_for_apply(&list, 0, "", &options, &current, 4).expect("parses");
    assert_eq!(preset.body_color_bands_override, None);
    assert_eq!(preset.absorption_path_scale_override, None);
    let cleared = material_for_apply(&list, 0, "", &options, &current, 0).expect("parses");
    assert_eq!(cleared.body_color_bands_override, None);
}

#[test]
fn apply_design_material_can_still_clear_or_replace_the_color() {
    let current = MaterialSelection::default().with_body_color(Some(CUSTOM_RGB));
    let options = vec!["(none)".to_owned()];
    let list = ShownList::default();
    let cleared = material_for_apply(&list, 0, "", &options, &current, 0).expect("parses");
    assert_eq!(cleared.body_color_override, None);
    let preset = material_for_apply(&list, 0, "", &options, &current, 4).expect("parses");
    assert_eq!(preset.body_color_override, Some(preset_rgb(4)));
}

/// The combo of a Sapphire lists its variants and no generic preset; picking a variant row
/// stores that variant, keeps the stone Sapphire, and the combo then shows that row.
#[test]
fn picking_a_variant_row_stores_it_and_the_combo_then_shows_it() {
    let design = design_with(sapphire());
    let list = ShownList::default();
    let shown = shown_colors(&list, &design, &[], &[]);
    assert_eq!(
        shown.items[shown.selected].entry,
        ColorEntry::MaterialDefault
    );
    assert!(!shown.legacy_note);
    assert!(
        !shown
            .items
            .iter()
            .any(|item| matches!(item.entry, ColorEntry::Preset(_)))
    );
    let first_variant = shown
        .items
        .iter()
        .find_map(|item| match &item.entry {
            ColorEntry::Variant { key } => Some(key.clone()),
            _ => None,
        })
        .expect("Sapphire ships variants");
    let row = row_of(
        &shown,
        &ColorEntry::Variant {
            key: first_variant.clone(),
        },
    );

    let options = vec!["(none)".to_owned(), "Sapphire".to_owned()];
    let applied =
        material_for_apply(&list, 1, "", &options, &design.material, row).expect("parses");
    assert_eq!(applied.name.as_deref(), Some("Sapphire"));
    assert_eq!(
        applied
            .color_variant_override
            .as_ref()
            .map(|c| c.key.as_str()),
        Some(first_variant.as_str())
    );
    assert_eq!(applied.body_color_override, None);

    let reshown = shown_colors(&list, &design_with(applied), &[], &[]);
    assert_eq!(
        reshown.items[reshown.selected].entry,
        ColorEntry::Variant { key: first_variant }
    );
}

/// An Apply of the material row on a design with a Custom Color keeps it, and the combo sits
/// on Custom (never on "Material Default").
#[test]
fn a_custom_color_survives_an_apply_of_the_material_row() {
    let choice = VariantChoice {
        key: CUSTOM_VARIANT_KEY.to_owned(),
        label: CUSTOM_VARIANT_LABEL.to_owned(),
        absorption: AbsorptionTensor::uniaxial(
            vec![AbsorptionBand::energy(540.0, 3000.0, 0.6)],
            vec![AbsorptionBand::energy(450.0, 3000.0, 0.3)],
        ),
        unit: AbsorptionUnit::PerMm,
        reference_path_mm: 5.0,
    };
    let current = sapphire().with_color_variant(Some(choice.clone()));
    let design = design_with(current.clone());
    let list = ShownList::default();
    let shown = shown_colors(&list, &design, &[], &[]);
    assert_eq!(shown.items[shown.selected].entry, ColorEntry::Custom);
    let options = vec![
        "(none)".to_owned(),
        "Sapphire".to_owned(),
        "Diamond".to_owned(),
    ];
    let kept = material_for_apply(
        &list,
        1,
        "",
        &options,
        &current,
        i32::try_from(shown.selected).unwrap(),
    )
    .expect("parses");
    assert_eq!(kept.color_variant_override, Some(choice));
    // Switching the species with the combo on Custom: the Sapphire color has no business on
    // Diamond, so the variant is dropped.
    let switched = material_for_apply(
        &list,
        2,
        "",
        &options,
        &current,
        i32::try_from(shown.selected).unwrap(),
    )
    .expect("parses");
    assert_eq!(switched.name.as_deref(), Some("Diamond"));
    assert_eq!(switched.color_variant_override, None);
}

/// The Stone tab keeps Material Default pickable on a physics material that carries a color
/// override (`physics_override_conflict`), so the Apply it triggers must clear both color
/// fields, `color_variant_override` and `body_color_override`.
#[test]
fn material_default_clears_a_variant_and_a_triple_override_together() {
    // A design file written elsewhere can hold both colors, so the fields are set one by one:
    // `with_color_variant` clears the single color.
    let mut current = sapphire().with_color_variant(Some(VariantChoice {
        key: CUSTOM_VARIANT_KEY.to_owned(),
        label: CUSTOM_VARIANT_LABEL.to_owned(),
        absorption: AbsorptionTensor::uniaxial(
            vec![AbsorptionBand::energy(540.0, 3000.0, 0.6)],
            vec![AbsorptionBand::energy(450.0, 3000.0, 0.3)],
        ),
        unit: AbsorptionUnit::PerMm,
        reference_path_mm: 5.0,
    }));
    current.body_color_override = Some(CUSTOM_RGB);
    assert_eq!(current.body_color_override, Some(CUSTOM_RGB));
    assert!(current.color_variant_override.is_some());
    let list = ShownList::default();
    let _ = shown_colors(&list, &design_with(current.clone()), &[], &[]);
    let options = vec!["(none)".to_owned(), "Sapphire".to_owned()];
    let cleared = material_for_apply(&list, 1, "", &options, &current, 0).expect("the form parses");
    assert_eq!(cleared.body_color_override, None);
    assert_eq!(cleared.color_variant_override, None);
    assert!(!cleared.has_body_color_override());
    assert_eq!(cleared.name.as_deref(), Some("Sapphire"));
}

/// An old file with a preset triple on Sapphire keeps rendering as saved: the combo shows it
/// as the Legacy row, the note is on, and an Apply keeps the triple.
#[test]
fn a_legacy_preset_on_a_pleochroic_stone_shows_the_legacy_row() {
    // Combo index 2 is the second preset (index 0 is the material's own color).
    let current = sapphire().with_body_color(Some(preset_rgb(2)));
    let design = design_with(current.clone());
    let list = ShownList::default();
    let shown = shown_colors(&list, &design, &[], &[]);
    assert!(shown.legacy_note);
    assert_eq!(
        shown.items[shown.selected].label,
        "Legacy: Blue (No Pleochroism)"
    );
    let options = vec!["(none)".to_owned(), "Sapphire".to_owned()];
    let kept = material_for_apply(
        &list,
        1,
        "",
        &options,
        &current,
        i32::try_from(shown.selected).unwrap(),
    )
    .expect("parses");
    assert_eq!(kept.body_color_override, Some(preset_rgb(2)));
}

/// A saved Sapphire variant with one band per ray of the given peaks.
fn saved(key: &str, label: &str, o_peak: f32, e_peak: f32) -> ColorVariant {
    ColorVariant {
        key: key.to_owned(),
        label: label.to_owned(),
        material: "Sapphire".to_owned(),
        absorption: AbsorptionTensor::uniaxial(
            vec![AbsorptionBand::energy(540.0, 3000.0, o_peak)],
            vec![AbsorptionBand::energy(450.0, 3000.0, e_peak)],
        ),
        unit: AbsorptionUnit::PerMm,
        reference_path_mm: 7.0,
        provenance: pleochroma::optics::materials::variants::VariantProvenance::User,
    }
}

/// A design whose snapshot is exactly `stored` is current; once the stored variant is edited
/// the snapshot is stale; a deleted variant, a built-in key and no color are never stale.
#[test]
fn a_snapshot_of_an_edited_saved_variant_is_stale() {
    let stored = saved("user.1", "Mine", 0.6, 0.3);
    let snapshot = VariantChoice::from_variant(&stored);
    let design = sapphire().with_color_variant(Some(snapshot));
    assert!(!variant_is_stale(&design, std::slice::from_ref(&stored)));
    let edited = saved("user.1", "Mine", 0.9, 0.3);
    assert!(variant_is_stale(&design, &[edited]));
    // The variant is gone from the vault: nothing to update from.
    assert!(!variant_is_stale(&design, &[]));
    assert!(!variant_is_stale(&sapphire(), &[stored]));
    // Another key is not this design's variant.
    let other = saved("user.2", "Other", 0.9, 0.9);
    assert!(!variant_is_stale(&design, &[other]));
}

/// A rename leaves the tensor alone but is still a change: "Update" refreshes the name the
/// design shows.
#[test]
fn a_renamed_saved_variant_makes_the_snapshot_stale() {
    let stored = saved("user.1", "Mine", 0.6, 0.3);
    let design = sapphire().with_color_variant(Some(VariantChoice::from_variant(&stored)));
    let mut renamed = stored;
    renamed.label = "Deeper".to_owned();
    assert!(variant_is_stale(&design, std::slice::from_ref(&renamed)));
    // "Update" copies the new name in: the snapshot is current afterwards.
    let updated = design.with_color_variant(Some(VariantChoice::from_variant(&renamed)));
    assert!(!variant_is_stale(&updated, &[renamed]));
}

/// A design with a color pattern keeps its color and pattern through an Apply of the
/// material row, whatever row the greyed combo holds.
#[test]
fn a_material_row_apply_keeps_the_pattern_and_the_variant() {
    use pleochroma_cut_core::material::pattern::{PatternAxis, TemplateId, template};
    let list = ShownList::default();
    let first_variant = {
        let shown = shown_colors(&list, &design_with(sapphire()), &[], &[]);
        shown
            .items
            .iter()
            .find_map(|item| match &item.entry {
                ColorEntry::Variant { key } => Some(key.clone()),
                _ => None,
            })
            .expect("Sapphire ships variants")
    };
    let options = vec!["(none)".to_owned(), "Sapphire".to_owned()];
    let picked = material_for_apply(
        &list,
        1,
        "",
        &options,
        &sapphire(),
        row_of(
            &shown_colors(&list, &design_with(sapphire()), &[], &[]),
            &ColorEntry::Variant { key: first_variant },
        ),
    )
    .expect("parses");
    let pattern = template(TemplateId::Bicolor, PatternAxis::TABLE_NORMAL);
    let current = picked.with_color_pattern(Some(pattern.clone()));
    let design = design_with(current.clone());
    let shown = shown_colors(&list, &design, &[], &[]);
    // The combo holds ANY row (here Material Default, row 0): the pattern design ignores it.
    for row in 0..shown.items.len() {
        let applied = material_for_apply(
            &list,
            1,
            "1.77",
            &options,
            &current,
            i32::try_from(row).expect("a small index"),
        )
        .expect("parses");
        assert_eq!(
            applied.color_pattern_override,
            Some(pattern.clone()),
            "{row}"
        );
        assert_eq!(
            applied.color_variant_override,
            current.color_variant_override
        );
        assert_eq!(applied.refractive_index_override, Some(1.77));
    }
}

/// A design with no material name lists no variants, since its traced material is only a
/// refractive-index guess, and it has no host for a Custom Color.
#[test]
fn a_nameless_design_has_no_host_and_lists_no_variants() {
    let mut design = design_with(MaterialSelection::none());
    // A refractive index that matches a pleochroic built-in.
    design.meta.refractive_index = 1.77;
    assert!(host_material(&design, &[]).is_none());
    // A blank name is no name, also when a custom material shadows the guessed built-in.
    let mut blank = design.clone();
    blank.material.name = Some("  ".to_owned());
    let mut shadow = GemMaterial::sapphire();
    shadow.absorption = AbsorptionTensor::uniaxial(Vec::new(), Vec::new());
    assert!(host_material(&blank, &[]).is_none());
    assert!(host_material(&blank, std::slice::from_ref(&shadow)).is_none());
    let shown = shown_colors(&ShownList::default(), &design, &[], &[]);
    assert!(
        shown
            .items
            .iter()
            .all(|item| !matches!(item.entry, ColorEntry::Variant { .. })),
        "no variant row for a nameless design"
    );
}

/// An in-place edit of a saved variant (same key, same count) rebuilds the list, so the combo
/// row and its swatch show the new color, and the design is then flagged stale.
#[test]
fn editing_a_saved_variant_in_place_refreshes_the_list() {
    let before = saved("user.1", "Mine", 0.6, 0.3);
    let design =
        design_with(sapphire().with_color_variant(Some(VariantChoice::from_variant(&before))));
    let list = ShownList::default();
    let first = shown_colors(&list, &design, &[], std::slice::from_ref(&before));
    let at = first
        .items
        .iter()
        .position(|item| item.label == "Mine")
        .expect("listed");
    assert!(!first.stale_variant);
    let after = saved("user.1", "Mine", 1.8, 0.1);
    let second = shown_colors(&list, &design, &[], &[after]);
    let again = second
        .items
        .iter()
        .position(|item| item.label == "Mine")
        .expect("still listed");
    assert_eq!(at, again);
    assert_ne!(
        first.items[at].swatch_hex, second.items[again].swatch_hex,
        "the swatch follows the edited tensor"
    );
    assert!(second.stale_variant);
    // A rename in place refreshes the label too.
    let renamed = saved("user.1", "Deeper", 1.8, 0.1);
    let third = shown_colors(&list, &design, &[], &[renamed]);
    assert!(third.items.iter().any(|item| item.label == "Deeper"));
}

/// A design on an isotropic material keeps the old contract: the presets are listed.
#[test]
fn an_isotropic_stone_lists_the_presets() {
    let design = design_with(MaterialSelection {
        name: Some("Diamond".to_owned()),
        ..MaterialSelection::none()
    });
    let shown = shown_colors(&ShownList::default(), &design, &[], &[]);
    let presets = shown
        .items
        .iter()
        .filter(|item| matches!(item.entry, ColorEntry::Preset(_)))
        .count();
    assert_eq!(presets, 9);
    assert!(!shown.legacy_note);
}

/// An Apply with a row past the shown list replaces nothing. It fails when
/// the row falls through to the preset contract, which drops the saved variant.
#[test]
fn a_row_past_the_shown_list_keeps_the_color() {
    let mine = saved("user.1", "Mine", 0.6, 0.3);
    let choice = VariantChoice::from_variant(&mine);
    let current = sapphire().with_color_variant(Some(choice.clone()));
    let list = ShownList::default();
    let shown = shown_colors(&list, &design_with(current.clone()), &[], &[mine]);
    let options = vec!["(none)".to_owned(), "Sapphire".to_owned()];
    let past = i32::try_from(shown.items.len()).expect("a short list");
    for row in [past, 999, -1] {
        let kept = material_for_apply(&list, 1, "", &options, &current, row).expect("parses");
        assert_eq!(kept.color_variant_override, Some(choice.clone()), "{row}");
    }
    // Control: a row the list has still replaces the color.
    let cleared = material_for_apply(&list, 1, "", &options, &current, 0).expect("parses");
    assert_eq!(cleared.color_variant_override, None);
}

/// The list an Apply resolves against belongs to the window that showed it. A second
/// window that has shown nothing finds no row, whatever the first one lists.
#[test]
fn two_windows_keep_separate_color_lists() {
    let first = ShownList::default();
    let second = ShownList::default();
    let shown = shown_colors(&first, &design_with(sapphire()), &[], &[]);
    assert!(shown.items.len() > 1);
    assert!(shown_entry(&first, 1).is_some());
    assert!(shown_entry(&second, 1).is_none());
    shown_colors(&second, &design_with(MaterialSelection::none()), &[], &[]);
    assert!(shown_entry(&second, 1).is_some());
}

/// A uniaxial host with one band per ray at different wavelengths, its crystal axis along
/// `c_axis`.
fn axis_host(c_axis: Vec3) -> GemMaterial {
    let mut host = GemMaterial::new_custom("Axis host", 1.77, 0.0, 0.01, [0.0; 3]);
    host.absorption = AbsorptionTensor::uniaxial(
        vec![AbsorptionBand::new(450.0, 20.0, 0.04)],
        vec![AbsorptionBand::new(600.0, 20.0, 0.04)],
    );
    host.absorption_unit = AbsorptionUnit::PerMm;
    host.c_axis = c_axis;
    host
}

/// A design whose material is named `name`.
fn design_named(name: &str) -> Design {
    design_with(MaterialSelection {
        name: Some(name.to_owned()),
        ..MaterialSelection::none()
    })
}

#[test]
fn the_tiles_are_the_ones_of_the_shared_rule() {
    let axis = axis_host(Vec3::X);
    let cases = [
        (design_with(sapphire()), Vec::new()),
        (design_named("Diamond"), Vec::new()),
        (design_named("Axis host"), vec![axis]),
    ];
    for (design, custom) in &cases {
        let host = host_material(design, custom).expect("the material resolves");
        let shown = shown_colors(&ShownList::default(), design, custom, &[]);
        assert_eq!(
            *shown.across,
            across_colors(&host, &shown.items, &listed_variants(&host, &[]))
        );
        assert_eq!(shown.across.len(), shown.items.len());
        for (item, across) in shown.items.iter().zip(shown.across.iter()) {
            if item.entry == ColorEntry::Custom {
                assert_eq!(*across, None);
            } else if custom.is_empty() {
                assert_eq!(*across, item.swatch_rgb(), "{}", item.label);
            }
        }
        if !custom.is_empty() {
            assert_ne!(shown.across[0], shown.items[0].swatch_rgb());
        }
    }
}

#[test]
fn turning_the_crystal_axis_of_the_material_redraws_the_tiles() {
    let mut host = axis_host(Vec3::Y);
    let design = design_named("Axis host");
    let list = ShownList::default();
    let first = shown_colors(&list, &design, std::slice::from_ref(&host), &[]);
    host.c_axis = Vec3::X;
    let second = shown_colors(&list, &design, std::slice::from_ref(&host), &[]);
    assert_eq!(counters(&list), (2, 0));
    assert_ne!(first.items[0].swatch_hex, second.items[0].swatch_hex);
}

/// What a list is built from, as one test row changes it.
#[derive(Clone)]
struct Inputs {
    design: Design,
    host: GemMaterial,
    saved: Vec<ColorVariant>,
}

/// (builds, hits) after a list built from `before` is asked again with `after`.
fn after_change(before: &Inputs, after: &Inputs) -> (u32, u32) {
    let list = ShownList::default();
    for inputs in [before, after] {
        let custom = std::slice::from_ref(&inputs.host);
        shown_colors(&list, &inputs.design, custom, &inputs.saved);
    }
    counters(&list)
}

#[test]
fn the_list_follows_each_input_and_nothing_else() {
    let base = Inputs {
        design: design_named("Axis host"),
        host: axis_host(Vec3::Y),
        saved: Vec::new(),
    };
    let changed = |change: &dyn Fn(&mut Inputs)| {
        let mut after = base.clone();
        change(&mut after);
        after_change(&base, &after)
    };
    let (hit, rebuilt) = ((1, 1), (2, 0));
    assert_eq!(changed(&|_| {}), hit);
    let renamed = changed(&|inputs| {
        inputs.host.name = "Other host".to_owned();
        inputs.design.material.name = Some("Other host".to_owned());
    });
    assert_eq!(renamed, rebuilt);
    let unit = changed(&|inputs| inputs.host.absorption_unit = AbsorptionUnit::ModelUnit);
    assert_eq!(unit, rebuilt);
    let birefringence = changed(&|inputs| {
        let mut host = GemMaterial::new_custom("Axis host", 1.77, 0.0, 0.02, [0.0; 3]);
        host.absorption = inputs.host.absorption.clone();
        host.absorption_unit = inputs.host.absorption_unit;
        host.c_axis = inputs.host.c_axis;
        inputs.host = host;
    });
    assert_eq!(birefringence, rebuilt);
    let triple = changed(&|inputs| {
        inputs.design.material.body_color_override = Some(preset_rgb(2));
    });
    assert_eq!(triple, rebuilt);
    let bands = changed(&|inputs| {
        inputs.design.material.body_color_bands_override = Some(vec![[460.0, 45.0, 0.25]]);
    });
    assert_eq!(bands, rebuilt);
    let no_bands = changed(&|inputs| {
        inputs.design.material.body_color_bands_override = Some(Vec::new());
    });
    assert_eq!(no_bands, hit);
    let width = changed(&|inputs| inputs.design.girdle_diameter_mm = Some(12.0));
    assert_eq!(width, hit);

    let mine = ColorVariant {
        material: "Axis host".to_owned(),
        ..saved("user.1", "Mine", 0.6, 0.3)
    };
    let added = changed(&|inputs| inputs.saved = vec![mine.clone()]);
    assert_eq!(added, rebuilt);
    let with_variant = Inputs {
        saved: vec![mine],
        ..base.clone()
    };
    let mut relabeled = with_variant.clone();
    relabeled.saved[0].label = "Deeper".to_owned();
    assert_eq!(after_change(&with_variant, &relabeled), rebuilt);
}

#[test]
fn the_listed_material_is_the_hosts_own_with_no_color_override() {
    let design = design_with(sapphire().with_color_variant(Some(VariantChoice {
        key: "sapphire.test".to_owned(),
        label: "Test".to_owned(),
        absorption: AbsorptionTensor::uniaxial(Vec::new(), Vec::new()),
        unit: AbsorptionUnit::PerMm,
        reference_path_mm: 7.0,
    })));
    let host = host_material(&design, &[]).expect("Sapphire resolves");
    assert_eq!(host.absorption, GemMaterial::sapphire().absorption);
    let unnamed = design_with(MaterialSelection::none());
    // No name and the fresh design's refractive index may or may not match a preset; either
    // way the stand-in list is the plain one.
    let shown = shown_colors(&ShownList::default(), &unnamed, &[], &[]);
    assert_eq!(
        shown.items.last().map(|item| &item.entry),
        Some(&ColorEntry::Custom)
    );
}
