//! Tests of the Stone tab's material card, Crystal Axis card, Clarity card and Play-of-Color
//! card.

use glam::Vec3;
use pleochroma::optics::inclusions::{
    CrystalFrame,
    bragg::{StructureKind, StructureSpec},
    catalogue,
    spec::DEFAULT_DENSITY,
};
use pleochroma_cut_core::{
    AxisPreset, FreshDesignSpec, MaterialSelection, PreformSpec, StoneRenderEffects,
    critical_angle_deg, crystal_axis::ColorPresetMemo,
};
use pleochroma_editor::{
    EditorSession,
    crystal_axis::{self, PresetChoice, with_geometry_preset},
    inclusions::{
        self, InclusionControls, NEEDS_SECOND_AXIS_NOTE, NO_PRESET_NOTE, choose_preset,
        with_controls,
    },
    material_reference::material_identity,
    templates::template_spec,
};

use super::*;
use crate::material_pick::pick_edit_for;

/// The card as one refresh with a memo of its own builds it.
fn axis_card(design: &Design, custom: &[GemMaterial], width_azimuth: Option<f64>) -> AxisCard {
    axis_card_with(design, custom, width_azimuth, &ColorPresetMemo::default())
}

#[test]
fn the_material_card_reads_the_design() {
    let mut design = EditorSession::fresh().design;
    design.material.name = Some("Sapphire".to_owned());
    let n_d = 1.77;
    let card = material_card(&design, &[], n_d);
    assert_eq!(card.name, "Sapphire");
    let identity = material_identity(&design, &[]);
    assert_eq!(card.family, identity.family);
    assert_ne!(card.family, "");
    assert_eq!(card.dispersion, identity.dispersion);
    assert_eq!(card.dispersion_tip, identity.dispersion_tip);
    assert_eq!(card.effective_ri, format!("{n_d:.4}"));
    assert_eq!(card.effective_ri, "1.7700");
    assert_eq!(
        card.critical,
        format!("{:.2}\u{b0}", critical_angle_deg(n_d))
    );
    assert!(card.critical.ends_with('\u{b0}'), "{}", card.critical);
}

#[test]
fn the_browser_shows_only_a_matching_stored_system_after_save_and_reload() {
    use crate::{
        custom_material_store::{
            catalogue_of,
            commit::{register_stored, stored_for_save},
            decode, encode,
        },
        material_reference::{detail_with_records, reference_table_with_records},
    };
    use pleochroma_editor::material_editor::{prefill, resolve_material_save};

    let mut design = EditorSession::fresh().design;
    design.material.name = Some("my stone".to_owned());
    let mut records: Vec<StoredCustomMaterial> = Vec::new();
    let mut custom = Vec::new();
    for (index, expected) in [
        (7, "Not recorded"),
        (4, "Orthorhombic"),
        (7, "Not recorded"),
    ] {
        let stored = records.first().map(|stored| &stored.record);
        let mut form = prefill(stored).form;
        form.name = "My Stone".to_owned();
        form.birefringence = 0.01;
        form.optical_character_index = 1;
        form.crystal_system_index = index;
        let resolved = resolve_material_save(&form, stored).expect("valid form");
        let kept = records.first().cloned();
        let saved = stored_for_save(resolved.record, kept.as_ref(), None);
        let problems = register_stored(&mut custom, &mut records, "My Stone", Some(&saved));
        assert_eq!(problems, [] as [String; 0]);
        let family = format!("{expected} \u{b7} uniaxial (+) \u{b7} custom");
        assert_eq!(
            material_card_with_records(&design, &custom, &records, 1.62).family,
            family
        );

        let reloaded = [decode(&encode(&records[0])).expect("library record")];
        let (catalogue, errors) = catalogue_of(&reloaded);
        assert!(errors.is_empty(), "{errors:?}");
        let card = material_card_with_records(&design, &catalogue, &reloaded, 1.62);
        assert_eq!(card.family, family);
        let rows = reference_table_with_records(&catalogue, &reloaded);
        let row = rows
            .iter()
            .find(|row| row.name == "My Stone")
            .expect("custom material row");
        assert_eq!(row.crystal_system, expected);
        let page = detail_with_records("My Stone", &catalogue, &reloaded, 7.0, "")
            .expect("custom material page");
        assert_eq!(page.header.family_line, family);
        assert_eq!(page.optics.rows[0].value, expected);

        let mut unrelated = reloaded;
        unrelated[0].record.name = "Sapphire".to_owned();
        let card = material_card_with_records(&design, &catalogue, &unrelated, 1.62);
        assert!(card.family.starts_with("Not recorded"));
        let mut builtin = design.clone();
        builtin.material.name = Some("Sapphire".to_owned());
        let card = material_card_with_records(&builtin, &catalogue, &unrelated, 1.77);
        assert_eq!(
            card.family,
            "Trigonal \u{b7} uniaxial (\u{2212}) \u{b7} built-in"
        );
    }
}

#[test]
fn a_design_without_a_material_reads_no_material() {
    let mut design = EditorSession::fresh().design;
    design.material.name = None;
    let card = material_card(&design, &[], 1.77);
    assert_eq!(card.name, "No material");
    assert_eq!(card.family, "");
    assert_eq!(card.dispersion, "");
    assert_eq!(card.dispersion_tip, "");
    design.material.name = Some("(none)".to_owned());
    assert_eq!(material_card(&design, &[], 1.77).name, "No material");
}

/// The card names the material, or the typed index that stands for one. A card that reads
/// "No material" for an index without a name fails.
#[test]
fn the_card_names_an_index_without_a_material() {
    let mut design = EditorSession::fresh().design;
    let cases = [
        (Some("Sapphire"), None, "Sapphire"),
        (None, Some(1.66), "Custom RI"),
        (None, None, "No material"),
        (Some("(none)"), None, "No material"),
        (Some(""), None, "No material"),
    ];
    for (name, index, expected) in cases {
        design.material.name = name.map(str::to_owned);
        design.material.refractive_index_override = index;
        let card = material_card(&design, &[], 1.77);
        assert_eq!(card.name, expected, "{name:?} {index:?}");
    }
}

/// The Crystal Axis card follows the design: the solved stone offers Along the Width and the
/// unsolved stone does not, a preset in the design lights, a biaxial material adds its
/// color-named presets, an isotropic material offers no axis, and a design whose material
/// resolves to nothing has no material name.
#[test]
fn the_axis_card_follows_the_design() {
    let spec = template_spec(8).expect("the emerald step cut template");
    let selection = MaterialSelection {
        name: Some("Sapphire".to_owned()),
        ..MaterialSelection::none()
    };
    let mut design = EditorSession::from_template(spec.fresh_spec(selection), 8).design;
    let solved = design.solve().expect("the emerald step cut solves");
    let planes = design_to_gpu_planes_from_solved(&design, &solved);
    let width = width_azimuth_deg_of_planes(&planes);
    assert!(width.is_some(), "a solved stone has a width direction");

    let solved_card = axis_card(&design, &[], width);
    assert_eq!(solved_card.material_name, "Sapphire");
    assert!(solved_card.section.offers.available);
    assert!(!solved_card.section.offers.biaxial);
    assert!(solved_card.section.offers.width_preset_available);
    assert_eq!(solved_card.geometry_labels.len(), 3);
    assert_eq!(solved_card.geometry_hints.len(), 3);
    assert!(solved_card.section.active.is_none());
    assert!(
        solved_card.angle_text.ends_with('\u{b0}'),
        "{}",
        solved_card.angle_text
    );
    assert_eq!(solved_card.color_labels.len(), 0);

    let unsolved_card = axis_card(&design, &[], None);
    assert_eq!(unsolved_card.geometry_labels.len(), 2);
    assert_eq!(unsolved_card.geometry_hints.len(), 2);
    assert!(!unsolved_card.section.offers.width_preset_available);

    let sapphire = GemMaterial::by_name("Sapphire").expect("a built-in material");
    design.render_effects = with_geometry_preset(
        &design.render_effects,
        &sapphire,
        AxisPreset::ThroughTheTable,
        width,
    )
    .expect("the preset applies");
    let preset_card = axis_card(&design, &[], width);
    assert_eq!(
        preset_card.section.active.map(PresetChoice::model_index),
        Some(0)
    );
    assert_eq!(preset_card.section.tilt_deg, 0.0);

    let mut tanzanite = EditorSession::fresh().design;
    tanzanite.material = MaterialSelection {
        name: Some("Tanzanite".to_owned()),
        ..MaterialSelection::none()
    };
    let tanzanite_card = axis_card(&tanzanite, &[], None);
    assert!(tanzanite_card.section.offers.available);
    assert!(tanzanite_card.section.offers.biaxial);
    assert_ne!(tanzanite_card.section.biaxial_text.len(), 0);
    assert!(tanzanite_card.color_labels.contains(&"Best Blue Face-Up"));
    assert!(tanzanite_card.color_labels.contains(&"Violet Face-Up"));
    assert_eq!(
        tanzanite_card.color_labels.len(),
        tanzanite_card.color_swatches.len()
    );

    let mut diamond = design;
    diamond.material = MaterialSelection {
        name: Some("Diamond".to_owned()),
        ..MaterialSelection::none()
    };
    let diamond_card = axis_card(&diamond, &[], width);
    assert_eq!(diamond_card.material_name, "Diamond");
    assert!(!diamond_card.section.offers.available);
    assert!(diamond_card.section.active.is_none());
    assert_eq!(diamond_card.color_labels.len(), 0);

    let mut bare = EditorSession::fresh().design;
    bare.material = MaterialSelection::none();
    bare.meta.refractive_index = f64::NAN;
    let bare_card = axis_card(&bare, &[], None);
    assert_eq!(bare_card.material_name, "");
    assert!(!bare_card.section.offers.available);
}

/// The width cache keeps one answer per design generation: an unsolved ask leaves the width a
/// later solve gives for the same generation, another design under the same generation gets
/// the answer already measured, and a new generation measures its own stone.
#[test]
fn the_width_cache_measures_once_per_generation() {
    let mut cache = WidthCache::default();
    let emerald_spec = template_spec(8).expect("the emerald step cut template");
    let emerald =
        EditorSession::from_template(emerald_spec.fresh_spec(MaterialSelection::none()), 8).design;
    assert_eq!(cache.width_azimuth(1, &emerald, None), None);
    let emerald_solved = emerald.solve().expect("the emerald step cut solves");
    let emerald_planes = design_to_gpu_planes_from_solved(&emerald, &emerald_solved);
    let measured = width_azimuth_deg_of_planes(&emerald_planes);
    assert!(measured.is_some(), "the solved stone has a width direction");
    assert_eq!(
        cache.width_azimuth(1, &emerald, Some(&emerald_solved)),
        measured
    );
    assert_eq!(
        cache.width_azimuth(1, &emerald, Some(&emerald_solved)),
        measured
    );

    let flat = EditorSession::from_template(
        FreshDesignSpec {
            gear_teeth: 96,
            symmetry_order: 8,
            mirror: true,
            material: MaterialSelection::none(),
            preform: PreformSpec::cylinder(96, 1.5, 0.5, 2.2),
        },
        0,
    )
    .design;
    let flat_solved = flat.solve().expect("the fresh preform solves");
    let flat_planes = design_to_gpu_planes_from_solved(&flat, &flat_solved);
    let flat_width = width_azimuth_deg_of_planes(&flat_planes);
    assert!(
        flat_width.is_some(),
        "the solved stone has a width direction"
    );
    assert_ne!(
        flat_width, measured,
        "the two stones' width directions differ"
    );
    assert_eq!(
        cache.width_azimuth(1, &flat, Some(&flat_solved)),
        measured,
        "the cache answers for the design it measured, not another under the same generation"
    );
    assert_eq!(
        cache.width_azimuth(2, &flat, Some(&flat_solved)),
        flat_width,
        "a new generation measures its own stone"
    );
    assert_eq!(
        cache.width_azimuth(2, &emerald, Some(&emerald_solved)),
        flat_width,
        "the generation's measured answer is kept for its other designs too"
    );
    assert_eq!(cache.width_azimuth(2, &flat, None), None);
}

/// The Stone tab's card and the Rough Planner, which holds a clone of the
/// page's memo, work the presets of one material out once between them. A second kind of
/// cache behind the card leaves the memo's count at 0 after the card.
#[test]
fn the_stone_tab_and_the_planner_share_one_calculation() {
    let mut design = EditorSession::fresh().design;
    design.material = material_named("Tanzanite");
    let page = ColorPresetMemo::default();
    let planner = page.clone();
    let card = axis_card_with(&design, &[], None, &page);
    assert_eq!(page.computes(), 1);
    let material = stone_material(&design, &[]).expect("Tanzanite resolves");
    let listed = planner.presets(&material);
    assert_eq!(page.computes(), 1);
    assert_eq!(listed.to_vec(), card.section.color_presets);
}

/// The card built from a memo that already holds the presets is the card a fresh memo
/// builds, for a material with color presets, a material without and a design with an axis
/// preset set.
#[test]
fn the_cached_axis_card_equals_the_direct_one() {
    let memo = ColorPresetMemo::default();
    let spec = template_spec(8).expect("the emerald step cut template");
    let selection = MaterialSelection {
        name: Some("Tanzanite".to_owned()),
        ..MaterialSelection::none()
    };
    let design = EditorSession::from_template(spec.fresh_spec(selection), 8).design;
    let solved = design.solve().expect("the emerald step cut solves");
    let planes = design_to_gpu_planes_from_solved(&design, &solved);
    let width = width_azimuth_deg_of_planes(&planes);
    let tanzanite = axis_card_with(&design, &[], width, &memo);
    assert_eq!(tanzanite, axis_card(&design, &[], width));
    assert!(tanzanite.color_labels.contains(&"Best Blue Face-Up"));
    assert_eq!(axis_card_with(&design, &[], width, &memo), tanzanite);

    let mut sapphire = design;
    sapphire.material = MaterialSelection {
        name: Some("Sapphire".to_owned()),
        ..MaterialSelection::none()
    };
    let gem = GemMaterial::by_name("Sapphire").expect("a built-in material");
    sapphire.render_effects = with_geometry_preset(
        &sapphire.render_effects,
        &gem,
        AxisPreset::InTheTablePlane,
        width,
    )
    .expect("the preset applies");
    let card = axis_card_with(&sapphire, &[], width, &memo);
    assert_eq!(card, axis_card(&sapphire, &[], width));
    assert_eq!(
        card.section.active.map(PresetChoice::model_index),
        Some(1),
        "the preset in the design lights in the cached card too"
    );
}

/// A material selection of `name` with no other overrides.
fn material_named(name: &str) -> MaterialSelection {
    MaterialSelection {
        name: Some(name.to_owned()),
        ..MaterialSelection::none()
    }
}

/// An opal picked through the browser's material pick, as a material list pick does it,
/// shows the Play-of-Color card switched on.
#[test]
fn an_opal_picked_through_the_material_pick_shows_the_play_of_color_card() {
    let mut session = EditorSession::fresh();
    session
        .apply(pick_edit_for(
            &session.design,
            material_named("Precious Opal (White)"),
        ))
        .expect("the material pick applies");
    let state = structure_card_state(&session.design);
    assert!(state.shown, "the card is drawn for an opal");
    assert_eq!(state.title, "Play-of-Color");
    assert!(state.on, "the pick switches the play-of-color on");
    let card = structure_card(&session.design, &[]);
    assert!(card.controls_available);
    assert!(!card.own_structure);
    assert!(card.controls.on);
    assert_eq!(card.pattern_labels, PATTERN_LABELS);
    assert_eq!(card.own_text, OWN_STRUCTURE_TEXT);
}

/// A labradorite picked through the browser's material pick shows the card titled Schiller,
/// switched on.
#[test]
fn a_labradorite_shows_the_schiller_card() {
    let mut session = EditorSession::fresh();
    session
        .apply(pick_edit_for(
            &session.design,
            material_named("Labradorite"),
        ))
        .expect("the material pick applies");
    let state = structure_card_state(&session.design);
    assert!(state.shown, "the card is drawn for labradorite");
    assert_eq!(state.title, "Schiller");
    assert!(state.on, "the pick switches the schiller on");
}

/// A diamond without a structure shows no card.
#[test]
fn a_diamond_without_a_structure_shows_no_card() {
    let mut session = EditorSession::fresh();
    session
        .apply(pick_edit_for(&session.design, material_named("Diamond")))
        .expect("the material pick applies");
    let state = structure_card_state(&session.design);
    assert!(!state.shown, "Diamond has no play-of-color structure");
    assert!(!state.on);
    let card = structure_card(&session.design, &[]);
    assert!(!card.shown);
    assert!(!card.controls_available);
    assert!(!card.controls.on);
}

/// An opal whose play-of-color is switched off still shows the card, with the switch off.
#[test]
fn an_opal_with_its_play_of_color_switched_off_still_shows_the_card() {
    let mut design = EditorSession::fresh().design;
    design.material.name = Some("Precious Opal (Black)".to_owned());
    let state = structure_card_state(&design);
    assert!(state.shown, "the card is drawn for an opal");
    assert_eq!(state.title, "Play-of-Color");
    assert!(!state.on);
    let card = structure_card(&design, &[]);
    assert!(card.controls_available);
    assert!(!card.controls.on);
}

/// A custom material that carries its own structure shows the card with the read-only caption
/// and no design controls.
#[test]
fn a_custom_materials_own_structure_shows_only_the_read_only_caption() {
    let spec = StructureSpec::default_for("Labradorite").expect("labradorite's spec");
    let plain = GemMaterial::new_custom("My Schiller", 1.56, 0.012, 0.008, [0.0; 3]);
    let own = plain.with_structure_spec_as(StructureKind::Labradorite, &spec);
    let mut design = EditorSession::fresh().design;
    design.material.name = Some("My Schiller".to_owned());
    let card = structure_card(&design, std::slice::from_ref(&own));
    assert!(
        card.shown,
        "the card is drawn for the material's own structure"
    );
    assert!(card.own_structure);
    assert!(!card.controls_available);
    assert!(!card.controls.on);
    assert_eq!(card.title, "Play-of-Color");
    assert_eq!(card.own_text, "Material's Own Play-of-Color");
}

mod cards;
