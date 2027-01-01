//! Tests for the render-physics columns and the gem data text of a library row.

use super::*;
use crate::native::{custom_snapshot_notes, try_gem_material_from_custom_snapshot};
use pleochroma::optics::chromophore::{ChromophoreCatalogue, ColorRecipe, ResolvedBands, resolve};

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
    // The row's ordinary curve (nd 1.77, dispersion 0.02) is Cauchy a = 1.739855, b = 0.010468:
    // 1.8123 at 380 nm and 1.7571 at 780 nm. A negative stone's extraordinary ray lies below
    // it: this curve gives 1.8047 and 1.7493, about 0.0077 lower at every wavelength.
    let e_curve = cauchy(1.732, 0.0105);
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
    // Below the row's ordinary curve, as in the first test of this file.
    let e_json =
        per_axis_dispersion_to_json(&PerAxisDispersion::Uniaxial(cauchy(1.732, 0.0105))).unwrap();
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

/// The library row's gem data text reaches the snapshot, and a row without it writes none.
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

/// A JSON `null` as an element of the `mohs` array fails the whole stored table (the
/// row reads as "not recorded", as for any text that is not a table), while a `null` in place of
/// the whole value only drops that one figure and keeps the others.
#[test]
fn a_null_inside_the_mohs_array_reads_the_whole_table_as_not_recorded() {
    let row = LibraryMaterial {
        gem_data_json: Some(r#"{"mohs":[7.5,null],"source":"My notes"}"#),
        ..plain("Gemmy")
    };
    assert_eq!(row.gem_data(), None);
    assert_eq!(row.snapshot().gem_data, None);

    let row = LibraryMaterial {
        gem_data_json: Some(r#"{"mohs":null,"source":"My notes"}"#),
        ..plain("Gemmy")
    };
    let table = row.gem_data().expect("the other figure survives");
    assert_eq!(table.mohs_range(), None);
    assert_eq!(table.source.as_deref(), Some("My notes"));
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

// --- every row builds a material that validates ---

fn biaxial_row(name: &str) -> LibraryMaterial<'_> {
    LibraryMaterial {
        refractive_index: 1.745,
        birefringence: 0.01,
        crystal_system: Some("Orthorhombic"),
        optical_character: Some("BiaxialPositive"),
        biaxial_delta_beta_alpha: Some(0.004),
        ..plain(name)
    }
}

/// cbbe218a: index 1.1, dispersion 0.02 and birefringence -0.099 are valid at the D line
/// (1.001) and give an extraordinary index of 0.988 at 780 nm. The offset reads as zero and the
/// base curve stays; a repair that looks only at the D line leaves a material `validate` refuses.
/// The smaller offset -0.02 is kept.
#[test]
fn an_offset_that_fails_only_at_the_red_end_reads_as_zero_and_keeps_the_curve() {
    // Cauchy n = a + b / um^2 through n_D = 1.1 with F - C = 0.02, by hand.
    let b = 0.02 / (0.4861_f64.powi(-2) - 0.6563_f64.powi(-2));
    let a = 1.1 - b / (0.5893 * 0.5893);
    let red = a + b / (0.780 * 0.780);
    assert!(red - 0.099 < 1.0, "premise: below one at the red end");
    assert!(red - 0.02 > 1.0, "premise: the control stays above one");

    let row = |birefringence| LibraryMaterial {
        refractive_index: 1.1,
        birefringence,
        ..uniaxial("Red end")
    };
    let failing = row(-0.099);
    assert!(
        failing.refractive_index + failing.birefringence > 1.0,
        "premise: valid at the D line"
    );
    for (typed, held) in [(-0.099_f32, 0.0_f32), (-0.02, -0.02)] {
        let material = row(typed).gem_material();
        assert_eq!(material.validate(), Ok(()), "{typed}");
        assert_eq!(material.birefringence_delta, held, "{typed}");
        let at_red = f64::from(material.dispersion.evaluate(780.0));
        assert!(
            (at_red - red).abs() < 1e-5,
            "{typed}: {at_red} against {red}"
        );
        // The design a row writes opens to the same stone.
        let snapshot = row(typed).snapshot();
        assert_eq!(snapshot.birefringence_delta, f64::from(held), "{typed}");
        assert_eq!(
            try_gem_material_from_custom_snapshot("Red end", &snapshot).expect("opens"),
            material,
            "{typed}"
        );
    }
}

/// What the repair steps hand out is checked whole: a material with a fault that no step covers
/// is rejected for that fault and replaced, and the snapshot writes the replacement. A sound
/// material, its negative offset included, passes unchanged.
#[test]
fn a_repaired_material_that_still_fails_is_rejected_and_replaced() {
    let row = uniaxial("Final");

    let (held, sound) = row.resolve();
    let (held, passed, problem) = row.finalize(held, sound.clone());
    assert_eq!(problem, None);
    assert_eq!(passed, sound);
    assert_eq!(passed.birefringence_delta, -0.008);

    let mut broken = sound;
    broken.scattering_sigma_s = -1.0;
    let (held, material, problem) = row.finalize(held, broken);
    assert_eq!(
        problem,
        Some(pleochroma::optics::materials::MaterialProblem::ScatteringCoefficient)
    );
    assert_eq!(material.validate(), Ok(()));
    assert_eq!(material.birefringence_delta, 0.0);
    let diamond = GemMaterial::diamond().dispersion;
    assert_eq!(material.dispersion, diamond);
    let written = row.snapshot_numbers(&held);
    assert_eq!(written.birefringence_delta, 0.0);
    assert_eq!(
        written
            .dispersion_model
            .as_ref()
            .and_then(crate::native::dispersion_model_from_dto),
        Some(diamond)
    );
}

/// cbbe218a: the same rule for a biaxial host's offsets and for stored per-axis curves, both of
/// which left the material `validate` refuses.
#[test]
fn biaxial_offsets_and_crossed_axis_curves_are_repaired_too() {
    let thin = LibraryMaterial {
        refractive_index: 1.1,
        birefringence: 0.099,
        biaxial_delta_beta_alpha: Some(0.09),
        ..biaxial_row("Thin biaxial")
    }
    .gem_material();
    assert_eq!(thin.validate(), Ok(()));
    assert_eq!(thin.birefringence_delta, 0.0);
    assert_eq!(
        thin.biaxial_delta_beta_alpha, None,
        "not installed, as in a file"
    );

    // The row is uniaxial negative, so an e curve above the base curve is out of order.
    let crossed = per_axis_dispersion_to_json(&PerAxisDispersion::Uniaxial(cauchy(1.80, 0.006)))
        .expect("serialises");
    let material = LibraryMaterial {
        per_axis_dispersion_json: Some(&crossed),
        ..uniaxial("Crossed")
    }
    .gem_material();
    assert_eq!(material.validate(), Ok(()));
    assert_eq!(material.uniaxial_extraordinary_dispersion, None);
    assert_eq!(material.birefringence_delta, -0.008, "the offset is kept");
    let row = LibraryMaterial {
        per_axis_dispersion_json: Some(&crossed),
        ..uniaxial("Crossed")
    };
    let sentence = row.unused_curves_sentence().expect("the row says so");
    assert!(
        sentence.starts_with("The per-axis curves of 'Crossed' are not used. At "),
        "{sentence}"
    );
    assert_eq!(uniaxial("Plain").unused_curves_sentence(), None);
}

/// The rows of the validity table: one damaged field each, and a healthy row of every character.
fn damaged_rows() -> Vec<(String, LibraryMaterial<'static>)> {
    let mut rows = damaged_number_rows();
    rows.extend(damaged_text_rows());
    rows.extend(three_set_rows());
    rows.extend(replaced_number_rows());
    rows.extend(control_rows());
    rows
}

/// The rows of the validity table with one damaged number each.
fn damaged_number_rows() -> Vec<(String, LibraryMaterial<'static>)> {
    let mut rows = vec![(
        "uniaxial index 1.3, birefringence -0.5".to_owned(),
        LibraryMaterial {
            refractive_index: 1.3,
            birefringence: -0.5,
            ..uniaxial("Thin")
        },
    )];
    for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1.0e30, -1.0e30] {
        rows.push((
            format!("birefringence {value}"),
            LibraryMaterial {
                birefringence: value,
                ..uniaxial("Damaged")
            },
        ));
    }
    for value in [f32::NAN, 0.0, 0.5, 1.0e30] {
        rows.push((
            format!("refractive index {value}"),
            LibraryMaterial {
                refractive_index: value,
                ..uniaxial("Damaged")
            },
        ));
    }
    for value in [f32::NAN, -0.5] {
        rows.push((
            format!("dispersion {value}"),
            LibraryMaterial {
                dispersion: value,
                ..uniaxial("Damaged")
            },
        ));
    }
    for value in [f32::NAN, -0.002, 0.5] {
        rows.push((
            format!("biaxial delta {value}"),
            LibraryMaterial {
                biaxial_delta_beta_alpha: Some(value),
                ..biaxial_row("Damaged")
            },
        ));
    }
    for value in [f32::NAN, f32::INFINITY] {
        rows.push((
            format!("tilt {value}"),
            LibraryMaterial {
                c_axis_tilt_deg: Some(value),
                c_axis_azimuth_deg: Some(10.0),
                ..uniaxial("Damaged")
            },
        ));
        rows.push((
            format!("azimuth {value}"),
            LibraryMaterial {
                c_axis_tilt_deg: Some(30.0),
                c_axis_azimuth_deg: Some(value),
                c_axis_second_azimuth_deg: Some(value),
                ..biaxial_row("Damaged")
            },
        ));
    }
    rows
}

/// The rows of the validity table with damaged text columns.
fn damaged_text_rows() -> Vec<(String, LibraryMaterial<'static>)> {
    let mut rows = Vec::new();
    for text in ["", "not json", "{}", "[]"] {
        rows.push((
            format!("physics columns {text:?}"),
            LibraryMaterial {
                per_axis_dispersion_json: Some(text),
                inclusion_families_json: Some(text),
                structure_json: Some(text),
                ..uniaxial("Damaged")
            },
        ));
    }
    rows
}

/// Three band sets on a row that names a biaxial character but cannot hold an offset: the beta
/// set has no biaxial host. A recipe with three directions takes the same path.
fn three_set_rows() -> Vec<(String, LibraryMaterial<'static>)> {
    let three_sets: &'static str = Box::leak(
        absorption_ray_bands_to_json(&RayBandRows {
            o: vec![[460.0, 2500.0, 0.25]],
            e: vec![[540.0, 2500.0, 0.1]],
            beta: Some(vec![[500.0, 2500.0, 0.2]]),
        })
        .expect("rows serialise")
        .into_boxed_str(),
    );
    let banded = LibraryMaterial {
        absorption_bands_json: Some(three_sets),
        ..biaxial_row("Damaged")
    };
    let catalogue = ChromophoreCatalogue::global();
    let mut recipe = ColorRecipe::new("tanzanite", catalogue.data_version);
    recipe.set_amount("V", 0.1);
    let (tensor, _) = resolve(&recipe, catalogue).expect("tanzanite resolves");
    assert!(tensor.beta_ray.is_some(), "premise: three directions");
    recipe.resolved_bands = ResolvedBands::from_tensor(&tensor);
    let recipe_json: &'static str = Box::leak(
        ColorMode::physics(recipe, [0.0; 3])
            .try_to_json()
            .expect("serialises")
            .into_boxed_str(),
    );
    vec![
        (
            "third band set without a biaxial offset".to_owned(),
            LibraryMaterial {
                biaxial_delta_beta_alpha: None,
                ..banded
            },
        ),
        (
            "third band set with an offset above the birefringence".to_owned(),
            LibraryMaterial {
                biaxial_delta_beta_alpha: Some(0.5),
                ..banded
            },
        ),
        (
            "third band set at index 1.1".to_owned(),
            LibraryMaterial {
                refractive_index: 1.1,
                birefringence: 0.099,
                biaxial_delta_beta_alpha: Some(0.09),
                ..banded
            },
        ),
        (
            "three-direction recipe without a biaxial offset".to_owned(),
            LibraryMaterial {
                biaxial_delta_beta_alpha: None,
                color_recipe_json: Some(recipe_json),
                ..biaxial_row("Damaged")
            },
        ),
    ]
}

/// Rows whose typed numbers stand beside a stored model, or are replaced without crystal names
/// to fall back on.
fn replaced_number_rows() -> Vec<(String, LibraryMaterial<'static>)> {
    let model: &'static str =
        Box::leak(dispersion_model_to_json(&cauchy(1.7, 0.006)).into_boxed_str());
    let tail: &'static str =
        Box::leak(dispersion_model_to_json(&fails_below_380_nm()).into_boxed_str());
    vec![
        (
            "stored model that fails below 380 nm".to_owned(),
            LibraryMaterial {
                dispersion_model_json: Some(tail),
                ..uniaxial("Damaged")
            },
        ),
        (
            "stored model beside an unusable index and dispersion".to_owned(),
            LibraryMaterial {
                refractive_index: f32::NAN,
                dispersion: f32::NAN,
                dispersion_model_json: Some(model),
                ..uniaxial("Damaged")
            },
        ),
        (
            "unnamed row with a birefringence it cannot hold".to_owned(),
            LibraryMaterial {
                refractive_index: 1.3,
                birefringence: -0.5,
                ..plain("Damaged")
            },
        ),
        (
            "color components that are no amounts".to_owned(),
            LibraryMaterial {
                absorption_rgb: [-1.0, f32::NAN, 0.2],
                ..uniaxial("Damaged")
            },
        ),
    ]
}

/// A curve a stored row may hold (index above 1 from 380 to 780 nm) with `n^2` below 1 just
/// above its 290 nm resonance: at the evaluation floor, 304.5 nm, the resonant term is
/// `-0.3 * 0.09272 / 0.00862 = -3.23`, so `n^2 = 1 + 1.5 - 3.23 < 0`, against
/// `2.5 - 0.3 * 2.39 = 1.78` at 380 nm.
fn fails_below_380_nm() -> DispersionModel {
    DispersionModel::Sellmeier3 {
        b: [1.5, -0.3, 0.0],
        c: [0.0, 0.0841, 0.0],
    }
}

/// cbbe218a: a stored curve that only the whole-band check refuses gives way to the curve of
/// Diamond, and the snapshot writes that curve, not the stored one.
#[test]
fn a_replaced_stored_curve_is_written_as_the_curve_the_row_renders_with() {
    let model = fails_below_380_nm();
    assert_eq!(model.validate(), Ok(()), "premise: a row may hold it");
    let json = dispersion_model_to_json(&model);
    let row = LibraryMaterial {
        dispersion_model_json: Some(&json),
        ..uniaxial("Tail")
    };
    let diamond = GemMaterial::diamond().dispersion;
    assert_eq!(row.gem_material().dispersion, diamond);
    let written = row.snapshot().dispersion_model;
    assert_eq!(
        written
            .as_ref()
            .and_then(crate::native::dispersion_model_from_dto),
        Some(diamond)
    );
}

/// A healthy row of every optical character.
fn control_rows() -> Vec<(String, LibraryMaterial<'static>)> {
    let controls = [
        ("isotropic", plain("Control")),
        ("uniaxial negative", uniaxial("Control")),
        (
            "uniaxial positive",
            LibraryMaterial {
                birefringence: 0.009,
                optical_character: Some("UniaxialPositive"),
                ..uniaxial("Control")
            },
        ),
        ("biaxial positive", biaxial_row("Control")),
        (
            "biaxial negative",
            LibraryMaterial {
                optical_character: Some("BiaxialNegative"),
                ..biaxial_row("Control")
            },
        ),
    ];
    controls
        .into_iter()
        .map(|(label, row)| (format!("control {label}"), row))
        .collect()
}

/// cbbe218a: what the library shows saves and opens again as the same stone, for every row of
/// the validity table. A snapshot that writes a number the row replaced, or a beta set the row
/// dropped, is refused on opening or opens to another stone.
#[test]
fn every_library_row_saves_and_opens_as_the_same_stone() {
    for (label, row) in &damaged_rows() {
        let snapshot = row.try_snapshot().expect(label);
        let opened = try_gem_material_from_custom_snapshot(row.name, &snapshot).expect(label);
        assert_eq!(opened, row.gem_material(), "{label}");
    }
}

/// cbbe218a: a file that holds three band sets and no usable biaxial delta opens with the
/// other two, and the notes of the open say so.
#[test]
fn a_file_with_a_beta_set_and_no_host_opens_and_says_so() {
    let (label, row) = three_set_rows().remove(0);
    // The file keeps all three sets of the row, as files saved before did.
    let snapshot = row.snapshot();
    let table = snapshot.absorption_ray_bands_per_mm.as_ref();
    assert!(table.is_some_and(|table| table.beta_rows().is_some()));
    let opened = try_gem_material_from_custom_snapshot(row.name, &snapshot).expect(&label);
    assert_eq!(opened.absorption.beta_ray, None, "{label}");
    assert!(!opened.absorption.o_ray.is_empty(), "{label}");
    let notes = custom_snapshot_notes(&snapshot);
    assert_eq!(notes.len(), 1, "{label}: {notes:?}");
    assert!(notes[0].contains("third (beta)"), "{notes:?}");
}

/// Every damaged library row builds a material that passes
/// `GemMaterial::validate`: a birefringence that would put the extraordinary index below 1 reads
/// as zero, and a legal negative birefringence is kept.
#[test]
fn every_damaged_library_row_builds_a_material_that_validates() {
    let rows = damaged_rows();
    assert!(rows.len() >= 18, "{} rows", rows.len());
    for (label, row) in &rows {
        assert_eq!(row.gem_material().validate(), Ok(()), "{label}");
    }

    assert_eq!(rows[0].1.gem_material().birefringence_delta, 0.0);

    let stray = rows
        .iter()
        .find(|(label, _)| label.starts_with("third band set"))
        .expect("the stray beta row");
    let kept = stray.1.gem_material();
    assert!(kept.absorption.beta_ray.is_none());
    assert!(!kept.absorption.o_ray.is_empty() && !kept.absorption.e_ray.is_empty());

    let legal = LibraryMaterial {
        refractive_index: 1.3,
        birefringence: -0.2,
        ..uniaxial("Legal")
    };
    assert_eq!(legal.gem_material().birefringence_delta, -0.2);
}
