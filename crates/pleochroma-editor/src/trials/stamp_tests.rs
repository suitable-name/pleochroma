//! The optics stamp of a custom material, and the material a design file carries.

use super::{Mismatch, StoredSections, mismatch, optics_stamp, scored_key};
use crate::{material_editor::LibraryMaterialRecord, raw_text::view::saved_design};
use pleochroma_cut_core::{
    Design, MaterialSelection, StoneRenderEffects,
    native::{CustomMaterialSnapshot, DesignExtras, design_to_string},
};

fn record() -> LibraryMaterialRecord {
    LibraryMaterialRecord {
        name: "My Quartz".to_owned(),
        refractive_index: 1.54,
        dispersion: 0.013,
        birefringence: 0.009,
        absorption_rgb: [0.1, 0.2, 0.3],
        ..LibraryMaterialRecord::default()
    }
}

fn stamp(record: &LibraryMaterialRecord) -> String {
    optics_stamp(&record.as_library(), StoredSections::default())
}

#[test]
fn the_optics_stamp_is_the_written_byte_stream() {
    use pleochroma_solid::mesh_cache::fnv1a_64;

    let plain = record();
    assert_eq!(stamp(&plain), "b9cb7e0fccfd66b0");
    let with_zones = |relative| {
        optics_stamp(
            &plain.as_library(),
            StoredSections {
                zoned_json: Some("{}"),
                zoning_relative: relative,
                ..StoredSections::default()
            },
        )
    };
    assert_eq!(with_zones(false), "9ce14147796a162b");
    assert_eq!(with_zones(true), "9ce14047796a1478");

    let edited = LibraryMaterialRecord {
        c_axis_tilt_deg: Some(10.0),
        structure_json: Some("{}".to_owned()),
        ..plain
    };
    let mut bytes = Vec::new();
    for number in [1.54_f32, 0.013, 0.009, 0.1, 0.2, 0.3] {
        bytes.extend_from_slice(&number.to_bits().to_le_bytes());
    }
    bytes.extend_from_slice(&[0, 1]);
    bytes.extend_from_slice(&10.0_f32.to_bits().to_le_bytes());
    bytes.extend_from_slice(&[0; 9]);
    bytes.push(1);
    bytes.extend_from_slice(&2_u64.to_le_bytes());
    bytes.extend_from_slice(b"{}");
    assert_eq!(bytes.len(), 50);
    assert_eq!(stamp(&edited), "968ea41b03123eb9");
    assert_eq!(stamp(&edited), format!("{:016x}", fnv1a_64(bytes)));
}

/// The stamp follows the stored pattern, zones and zone scaling. Fails when one of them is left
/// out of the digest.
#[test]
fn the_optics_stamp_follows_the_stored_pattern_and_zones() {
    let record = record();
    let with = |pattern_json, zoned_json, zoning_relative| {
        optics_stamp(
            &record.as_library(),
            StoredSections {
                pattern_json,
                zoned_json,
                zoning_relative,
            },
        )
    };
    let plain = stamp(&record);
    assert_eq!(with(None, None, false), plain);
    let zoned = with(None, Some("{}"), false);
    assert_ne!(with(Some("{}"), None, false), plain);
    assert_ne!(zoned, plain);
    assert_ne!(with(None, Some("{}"), true), zoned);
    assert_ne!(with(None, Some("[]"), false), zoned);
}

/// One edit of a material record, applied to see whether the optics stamp moves.
type Edit = fn(&mut LibraryMaterialRecord);

/// The optics stamp hashes the optical fields explicitly. Every
/// optical edit moves it; the name, the specific gravity and the gem data do not.
#[test]
fn the_optics_stamp_follows_every_optical_field_and_nothing_else() {
    let base = stamp(&record());
    assert_eq!(base, stamp(&record()));
    let edits: [Edit; 16] = [
        |r| r.refractive_index = 1.55,
        |r| r.dispersion = 0.014,
        |r| r.birefringence = 0.0,
        |r| r.absorption_rgb[2] = 0.4,
        |r| r.crystal_system = Some("Trigonal".to_owned()),
        |r| r.optical_character = Some("UniaxialPositive".to_owned()),
        |r| r.biaxial_delta_beta_alpha = Some(0.01),
        |r| r.per_axis_dispersion_json = Some("{}".to_owned()),
        |r| r.color_recipe_json = Some("{}".to_owned()),
        |r| r.dispersion_model_json = Some("{}".to_owned()),
        |r| r.absorption_bands_json = Some("[]".to_owned()),
        |r| r.c_axis_tilt_deg = Some(10.0),
        |r| r.c_axis_azimuth_deg = Some(10.0),
        |r| r.c_axis_second_azimuth_deg = Some(10.0),
        |r| r.inclusion_families_json = Some("[]".to_owned()),
        |r| r.structure_json = Some("{}".to_owned()),
    ];
    for (at, edit) in edits.iter().enumerate() {
        let mut edited = record();
        edit(&mut edited);
        assert_ne!(stamp(&edited), base, "optical edit {at} left the stamp");
    }
    let mut other = record();
    other.name = "Renamed".to_owned();
    other.specific_gravity = Some(2.65);
    other.gem_data_json = Some("{}".to_owned());
    assert_eq!(stamp(&other), base);
}

/// A material edited in place under one name is another key, and the reason is its optics.
/// Fails when the stamp is left out of the key.
#[test]
fn an_edited_material_is_another_optics_key() {
    let selection = MaterialSelection {
        name: Some("My Quartz".to_owned()),
        ..MaterialSelection::none()
    };
    let effects = StoneRenderEffects::default();
    let key = |record: &LibraryMaterialRecord| {
        scored_key(&selection, &effects, 1.54, None, Some(&stamp(record)))
    };
    let mut edited = record();
    edited.refractive_index = 1.60;
    assert_eq!(
        mismatch(&key(&record()), &key(&edited)),
        Some(Mismatch::Optics)
    );
    assert_eq!(mismatch(&key(&record()), &key(&record())), None);
}

/// A design file gives the custom material it carries, with its own refractive index; a
/// built-in material gives none. Fails when the carried material is dropped.
#[test]
fn a_design_file_gives_the_material_it_carries() {
    let spec = &pleochroma_cut_core::templates::TEMPLATES[0];
    let fresh = spec.fresh_spec(spec.default_material_selection());
    let mut design = Design::try_fresh_from_spec(fresh).expect("the template's schedule");
    design.material.name = Some("Carried Stone".to_owned());
    let snapshot = CustomMaterialSnapshot::new(1.9, 0.01, 0.0, None, "Cubic", "Isotropic");
    let extras = DesignExtras {
        custom_material: Some(&snapshot),
        ..DesignExtras::default()
    };
    let text = design_to_string(&design, None, &extras).expect("the design saves");

    let (_, embedded) = saved_design(&text).expect("the file reads");
    let embedded = embedded.expect("the file carries its material");
    assert_eq!(embedded.name, "Carried Stone");
    let index = f64::from(embedded.dispersion.n_d());
    assert!((index - 1.9).abs() < 1e-3, "{index}");

    design.material.name = Some("Quartz".to_owned());
    let plain = design_to_string(&design, None, &DesignExtras::default()).expect("it saves");
    let (_, none) = saved_design(&plain).expect("the file reads");
    assert!(none.is_none());
}
