//! Tests for the render-physics columns and the gem data text of a library row.

use super::*;

// --- render-physics columns: per-axis curves, inclusion families, structure ---

fn uniaxial(name: &str) -> LibraryMaterial<'_> {
    LibraryMaterial {
        refractive_index: 1.77,
        birefringence: -0.008,
        crystal_system: Some("Trigonal"),
        optical_character: Some("UniaxialNegative"),
        ..plain(name)
    }
}

#[test]
fn stored_per_axis_curves_reach_only_the_character_that_reads_them() {
    let e_curve = cauchy(1.762, 0.006);
    let e_json = per_axis_dispersion_to_json(&PerAxisDispersion::Uniaxial(e_curve)).unwrap();
    let row = LibraryMaterial {
        per_axis_dispersion_json: Some(&e_json),
        ..uniaxial("Corundum-like")
    };
    let material = row.gem_material();
    assert_eq!(material.uniaxial_extraordinary_dispersion, Some(e_curve));
    assert_eq!(material.biaxial_principal_dispersion, None);

    // The same text on an isotropic row (a leftover of a material switched back) is ignored.
    let isotropic = LibraryMaterial {
        per_axis_dispersion_json: Some(&e_json),
        ..plain("Glass-like")
    };
    assert_eq!(isotropic.gem_material(), plain("Glass-like").gem_material());

    // The row's base curve (nd 1.745, dispersion 0.02) is Cauchy a = 1.714855, b = 0.010468:
    // 1.7423 at 380 nm and 1.7320 at 780 nm. The pair sits a constant 0.0099 below and 0.0201
    // above it (b differs by only 3e-5), so alpha < beta < gamma holds at every sample of
    // 380-780 nm.
    let pair = [cauchy(1.705, 0.0105), cauchy(1.735, 0.0105)];
    let pair_json = per_axis_dispersion_to_json(&PerAxisDispersion::Biaxial(pair)).unwrap();
    let biaxial = LibraryMaterial {
        refractive_index: 1.745,
        birefringence: 0.01,
        crystal_system: Some("Orthorhombic"),
        optical_character: Some("BiaxialPositive"),
        biaxial_delta_beta_alpha: Some(0.004),
        per_axis_dispersion_json: Some(&pair_json),
        ..plain("Alexandrite-like")
    };
    let material = biaxial.gem_material();
    assert_eq!(material.biaxial_principal_dispersion, Some(pair));
    assert_eq!(material.uniaxial_extraordinary_dispersion, None);

    // A biaxial pair on a uniaxial row, and an e curve on a biaxial one, are ignored too.
    let mismatched = LibraryMaterial {
        per_axis_dispersion_json: Some(&pair_json),
        ..uniaxial("Mismatch")
    };
    assert_eq!(
        mismatched.gem_material(),
        uniaxial("Mismatch").gem_material()
    );
}

#[test]
fn a_row_with_no_usable_physics_text_builds_the_plain_material() {
    let plain_material = uniaxial("Plain").gem_material();
    for text in ["", "not json", "{}", "[]"] {
        let row = LibraryMaterial {
            per_axis_dispersion_json: Some(text),
            inclusion_families_json: Some(text),
            structure_json: Some(text),
            ..uniaxial("Plain")
        };
        assert_eq!(row.gem_material(), plain_material, "{text:?}");
    }
}

#[test]
fn stored_inclusion_families_follow_the_default_crystal_axis() {
    let families = [Family {
        kind: FamilyKind::Needle,
        dir: CrystalDir::AlongC,
        sigma: 0.2,
        p: 2,
        lobe: 0.05,
        rho: 0.0,
    }];
    let json = inclusion_families_to_json(&families).unwrap();
    let row = LibraryMaterial {
        inclusion_families_json: Some(&json),
        c_axis_tilt_deg: Some(30.0),
        c_axis_azimuth_deg: Some(45.0),
        ..uniaxial("Silky")
    };
    let material = row.gem_material();
    let set = material
        .oriented_inclusions()
        .expect("the families resolve");
    assert_eq!(set.families().len(), 1);
    let dir = set.families()[0].dir;
    assert!(
        (dir - material.c_axis.normalize()).length() < 1e-5,
        "{dir:?}"
    );
    assert!(material.scatters());

    // Without the text the same row has none.
    assert!(
        uniaxial("Clean")
            .gem_material()
            .oriented_inclusions()
            .is_none()
    );
}

#[test]
fn the_physics_columns_ride_in_the_snapshot_and_a_plain_row_writes_none() {
    let e_json =
        per_axis_dispersion_to_json(&PerAxisDispersion::Uniaxial(cauchy(1.762, 0.006))).unwrap();
    let families = [Family {
        kind: FamilyKind::Platelet,
        dir: CrystalDir::AlongC,
        sigma: 0.5,
        p: 1,
        lobe: 0.25,
        rho: 0.0,
    }];
    let families_json = inclusion_families_to_json(&families).unwrap();
    let structure = StructureSpec {
        pattern: StructurePattern::Harlequin,
        seed: 12345,
        size: None,
        color_low_nm: 440.0,
        color_high_nm: 680.0,
        purity: 0.05,
        coverage: 0.8,
    };
    let structure_json = structure_spec_to_json(&structure).unwrap();
    let row = LibraryMaterial {
        per_axis_dispersion_json: Some(&e_json),
        inclusion_families_json: Some(&families_json),
        structure_json: Some(&structure_json),
        ..uniaxial("Full")
    };
    let snapshot = row.snapshot();
    assert!(snapshot.dispersion_model_e.is_some());
    assert!(snapshot.dispersion_model_alpha.is_none() && snapshot.dispersion_model_gamma.is_none());
    assert_eq!(snapshot.inclusions.as_deref(), Some(families_json.as_str()));
    assert_eq!(snapshot.structure.as_deref(), Some(structure_json.as_str()));

    let bare = uniaxial("Bare").snapshot();
    assert!(bare.dispersion_model_e.is_none());
    assert!(bare.inclusions.is_none() && bare.structure.is_none());
    assert_eq!(row.structure_spec(), Some(structure));
}

#[test]
fn a_stored_structure_that_names_a_kind_is_applied_and_survives_the_snapshot() {
    let spec = StructureSpec::default_for("Precious Opal (White)").unwrap();
    let kindless = structure_spec_to_json(&spec).unwrap();
    let named = custom_structure_to_json(&CustomStructure {
        kind: Some(StructureKind::Opal),
        spec,
    })
    .unwrap();

    let without = LibraryMaterial {
        structure_json: Some(&kindless),
        ..uniaxial("Opalish")
    };
    assert_eq!(without.gem_material(), uniaxial("Opalish").gem_material());

    let row = LibraryMaterial {
        structure_json: Some(&named),
        ..uniaxial("Opalish")
    };
    assert_ne!(row.gem_material(), uniaxial("Opalish").gem_material());
    assert_eq!(row.snapshot().structure.as_deref(), Some(named.as_str()));
    let opened = gem_material_from_custom_snapshot("Opalish", &row.snapshot());
    assert_ne!(
        opened,
        gem_material_from_custom_snapshot("Opalish", &uniaxial("Opalish").snapshot())
    );
}

#[test]
fn absorption_bands_from_json_rejects_non_positive_centres() {
    for centre in ["0.0", "-10.0"] {
        let text = format!("[[{centre},2000.0,0.25]]");
        assert_eq!(absorption_bands_from_json(&text), None, "center {centre}");
    }
    // One bad centre refuses the whole set, like any other unusable row.
    assert_eq!(
        absorption_bands_from_json("[[460.0,45.0,0.25],[0.0,2000.0,0.1]]"),
        None
    );
    // `null` is how serde_json writes a non-finite number; it does not parse as a row either.
    assert_eq!(absorption_bands_from_json("[[null,45.0,0.25]]"), None);
    assert_eq!(
        absorption_bands_from_json("[[460.0,45.0,0.25]]"),
        Some(vec![[460.0, 45.0, 0.25]])
    );
}

const GEM_DATA_JSON: &str = r#"{"mohs":[7.5,8.0],"toughness":["good","very_poor"],"cleavage":"Imperfect basal","source":"My notes"}"#;

/// T-C1: the library row's gem data text reaches the snapshot, and a row without it writes none.
#[test]
fn a_rows_gem_data_travels_in_the_snapshot() {
    let row = LibraryMaterial {
        gem_data_json: Some(GEM_DATA_JSON),
        ..plain("Gemmy")
    };
    let table = row.snapshot().gem_data.expect("gem data in the snapshot");
    assert_eq!(table.mohs_range(), Some((7.5, 8.0)));
    assert_eq!(table.toughness_ranks(), Some((3, 0)));
    assert_eq!(table.cleavage.as_deref(), Some("Imperfect basal"));
    assert_eq!(table.source.as_deref(), Some("My notes"));
    assert_eq!(table.fracture, None);
    assert_eq!(plain("Bare").snapshot().gem_data, None);
}

/// Text that is not a gem-data table, and a table with no value, are "not recorded".
#[test]
fn unusable_stored_gem_data_reads_as_not_recorded() {
    for text in ["", "not json", "[1, 2]", "{}"] {
        let row = LibraryMaterial {
            gem_data_json: Some(text),
            ..plain("Gemmy")
        };
        assert_eq!(row.gem_data(), None, "{text:?}");
        assert_eq!(row.snapshot().gem_data, None, "{text:?}");
    }
}

/// A value of the wrong type reads as a table with no readable figure: it stays in `unknown`
/// under its key, so the next save writes it back.
#[test]
fn a_gem_data_value_of_the_wrong_type_is_kept_unread() {
    let row = LibraryMaterial {
        gem_data_json: Some(r#"{"mohs":"hard"}"#),
        ..plain("Gemmy")
    };
    let from_row = row.gem_data().expect("a table that holds the value");
    let from_snapshot = row.snapshot().gem_data.expect("the table in the snapshot");
    assert_eq!(from_row, from_snapshot);
    for table in [&from_row, &from_snapshot] {
        assert_eq!(table.mohs_range(), None);
        assert_eq!(table.toughness_ranks(), None);
        assert_eq!(table.cleavage, None);
        assert_eq!(table.fracture, None);
        assert_eq!(table.care, None);
        assert_eq!(table.source, None);
        assert_eq!(table.unknown.len(), 1);
        assert_eq!(
            table.unknown.get("mohs").and_then(toml::Value::as_str),
            Some("hard")
        );
    }
}

/// The text the editor writes reads back unchanged, and an emptied table writes `NULL`.
#[test]
fn gem_data_text_round_trips_and_an_empty_table_is_not_written() {
    let table = LibraryMaterial::decode_gem_data(GEM_DATA_JSON).expect("table");
    let text = LibraryMaterial::encode_gem_data(&table).expect("text");
    assert_eq!(LibraryMaterial::decode_gem_data(&text), Some(table));
    assert_eq!(
        LibraryMaterial::encode_gem_data(&CustomGemDataTable::default()),
        None
    );
}

/// The toughness ranks of the file map onto the Material Reference's scale, one for one.
#[test]
fn toughness_ranks_map_onto_the_gem_data_scale() {
    for rank in 0..=5_u8 {
        let toughness = LibraryMaterial::toughness_from_rank(rank).expect("on the scale");
        assert_eq!(toughness.rank(), rank);
    }
    assert_eq!(LibraryMaterial::toughness_from_rank(6), None);
}
