//! A design's color variant in the `.psdd` file: the `[material.color_variant]` table and the
//! legacy fallback triple written next to it.

use super::fixtures::{reopen, simple_design};
use crate::{
    material::{MaterialSelection, VariantChoice, color::nearest_legacy_rgb},
    native::{
        CompatColorMemo, DesignExtras, DesignLoadError, convert, design_file_to_string,
        design_from_file, design_from_str, design_to_file, design_to_identity_file,
        design_to_string, design_to_string_remembering,
        variant_io::{legacy_triple_for_variant, unknown_variant_name, variant_rays_from_table},
    },
};
use pleochroma::{
    color::body_color::{Illuminant, body_colors},
    optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        materials::{
            AbsorptionUnit, GemMaterial,
            variants::{MAX_VARIANT_BANDS, face_up_swatch, face_up_swatch_path},
        },
    },
};

/// A uniaxial variant with a mix of wavelength and energy bands, none of its values a round
/// binary fraction (so a lossy text round trip would show).
fn uniaxial_choice() -> VariantChoice {
    VariantChoice {
        key: "sapphire.test_blue".to_owned(),
        label: "Test Blue".to_owned(),
        absorption: AbsorptionTensor::uniaxial(
            vec![
                AbsorptionBand::energy(580.0, 3100.3, 0.4321),
                AbsorptionBand::new(450.0, 37.7, 0.0123),
            ],
            vec![
                AbsorptionBand::new(600.0, 51.1, 0.2),
                AbsorptionBand::energy(500.0, 2500.7, 0.37),
                AbsorptionBand::energy(420.0, 1800.9, 0.9137),
            ],
        ),
        unit: AbsorptionUnit::PerMm,
        reference_path_mm: 5.5,
    }
}

/// A trichroic (alpha / beta / gamma) variant, per model unit.
fn biaxial_choice() -> VariantChoice {
    VariantChoice {
        key: "user.0a1b2c3d".to_owned(),
        label: "Test Trichroic".to_owned(),
        absorption: AbsorptionTensor::biaxial(
            vec![AbsorptionBand::new(640.0, 44.4, 0.31)],
            vec![AbsorptionBand::energy(540.0, 2200.2, 0.17)],
            vec![
                AbsorptionBand::new(460.0, 39.9, 0.5555),
                AbsorptionBand::energy(700.0, 1500.1, 0.0421),
            ],
        ),
        unit: AbsorptionUnit::ModelUnit,
        reference_path_mm: 7.0,
    }
}

/// The fixture design with `choice` as its color variant.
fn design_with(choice: &VariantChoice) -> crate::design::Design {
    let mut design = simple_design();
    design.material.name = Some("Sapphire".to_owned());
    design.material = design.material.with_color_variant(Some(choice.clone()));
    design
}

/// `design` written and opened again.
fn round_trip(design: &crate::design::Design) -> MaterialSelection {
    reopen(design).design.material
}

#[test]
fn a_uniaxial_variant_survives_a_save_and_open_bit_for_bit() {
    let choice = uniaxial_choice();
    let design = design_with(&choice);
    let text = design_to_string(&design, None, &DesignExtras::default()).expect("must save");
    assert!(text.contains("color_variant"));
    let loaded = round_trip(&design);
    assert_eq!(loaded, design.material);
    assert_eq!(loaded.color_variant_override, Some(choice));
}

#[test]
fn a_biaxial_variant_survives_a_save_and_open_bit_for_bit() {
    let choice = biaxial_choice();
    let design = design_with(&choice);
    let loaded = round_trip(&design);
    assert_eq!(loaded, design.material);
    let restored = loaded.color_variant_override.expect("the variant is kept");
    assert_eq!(restored.absorption, choice.absorption);
    assert!(restored.absorption.beta_ray.is_some());
    assert_eq!(restored.unit, AbsorptionUnit::ModelUnit);
    assert_eq!(restored.reference_path_mm.to_bits(), 7.0f32.to_bits());
}

#[test]
fn a_saved_file_is_stable_through_a_second_round_trip() {
    let design = design_with(&uniaxial_choice());
    let first = design_to_string(&design, None, &DesignExtras::default()).expect("first save");
    let loaded = design_from_str(&first).expect("load").design;
    let second = design_to_string(&loaded, None, &DesignExtras::default()).expect("second save");
    assert_eq!(first, second);
}

#[test]
fn a_variant_file_also_carries_the_legacy_fallback_triple() {
    let design = design_with(&uniaxial_choice());
    let file = design_to_file(&design, None, &DesignExtras::default());
    assert!(file.material.color_variant.is_some());
    let triple = file
        .material
        .body_color_override
        .expect("an older build needs a triple to show");
    assert!(triple.iter().all(|v| v.is_finite() && *v >= 0.0));
    // The same triple is recorded inside the table, to tell an older build's later edit.
    assert_eq!(
        file.material
            .color_variant
            .as_ref()
            .and_then(|table| table.fallback_rgb),
        Some(triple)
    );
    // The N-band form is not written next to a variant: the triple is the whole fallback.
    assert_eq!(file.material.body_color_bands_override, None);
    // Reading ignores the fallback: the selection holds the variant and no legacy color.
    let loaded = design_from_file(file).expect("load").design.material;
    assert!(loaded.color_variant_override.is_some());
    assert_eq!(loaded.body_color_override, None);
    assert_eq!(loaded.body_color_bands_override, None);
}

#[test]
fn a_file_without_the_table_loads_without_a_variant() {
    let mut design = simple_design();
    design.material.name = Some("Sapphire".to_owned());
    let text = design_to_string(&design, None, &DesignExtras::default()).expect("must save");
    assert!(!text.contains("color_variant"));
    let loaded = design_from_str(&text).expect("load").design.material;
    assert_eq!(loaded.color_variant_override, None);
    assert_eq!(loaded, design.material);
}

#[test]
fn a_legacy_triple_file_loads_exactly_as_before() {
    let mut design = simple_design();
    design.material = design.material.with_body_color(Some([0.2, 0.4, 2.8]));
    let loaded = round_trip(&design);
    assert_eq!(loaded.color_variant_override, None);
    assert_eq!(loaded.body_color_override, Some([0.2, 0.4, 2.8]));
    assert_eq!(loaded, design.material);
}

/// The written file with `edit` applied to its variant table, opened again.
fn open_with_edited_variant(
    edit: impl FnOnce(&mut pleochroma_formats::native::ColorVariantTable),
) -> Result<crate::native::LoadedDesign, DesignLoadError> {
    let mut file = design_to_file(
        &design_with(&uniaxial_choice()),
        None,
        &DesignExtras::default(),
    );
    edit(
        file.material
            .color_variant
            .as_mut()
            .expect("a variant table"),
    );
    design_from_file(file)
}

/// The selection of a file whose variant table names something a newer build introduced: the
/// variant is skipped and the legacy triple written next to it is the color.
fn assert_opens_with_the_legacy_triple(
    edit: impl FnOnce(&mut pleochroma_formats::native::ColorVariantTable),
) {
    let triple = design_to_file(
        &design_with(&uniaxial_choice()),
        None,
        &DesignExtras::default(),
    )
    .material
    .body_color_override
    .expect("a fallback triple");
    let loaded = open_with_edited_variant(edit)
        .expect("a name this build does not know must not refuse the design")
        .design
        .material;
    assert_eq!(loaded.color_variant_override, None);
    assert_eq!(
        loaded.body_color_override.map(|rgb| rgb.map(f32::to_bits)),
        Some(triple.map(|v| convert::narrow(v).to_bits()))
    );
}

#[test]
fn an_unknown_band_shape_falls_back_to_the_legacy_triple() {
    assert_opens_with_the_legacy_triple(|table| table.e_ray[1].shape = "gauss".to_owned());
}

#[test]
fn an_unknown_unit_falls_back_to_the_legacy_triple() {
    assert_opens_with_the_legacy_triple(|table| table.unit = "per_inch".to_owned());
}

/// A variant ray with more bands than the GPU holds opens with the legacy triple and a note.
#[test]
fn a_ray_with_more_bands_than_the_gpu_holds_opens_with_the_legacy_triple_and_a_note() {
    let nine_bands = |table: &mut pleochroma_formats::native::ColorVariantTable| {
        let band = table.o_ray[0].clone();
        table.o_ray = vec![band; MAX_VARIANT_BANDS + 1];
    };
    let loaded = open_with_edited_variant(nine_bands).expect("an unusable variant still opens");
    assert_eq!(loaded.design.material.color_variant_override, None);
    assert!(loaded.design.material.body_color_override.is_some());
    assert_eq!(loaded.load_notes.len(), 1);
    assert!(
        loaded.load_notes[0].contains("the ordinary ray has 9 bands"),
        "{:?}",
        loaded.load_notes
    );
    // The strict check that the writers run refuses the same table by name.
    let mut file = design_to_file(
        &design_with(&uniaxial_choice()),
        None,
        &DesignExtras::default(),
    );
    nine_bands(
        file.material
            .color_variant
            .as_mut()
            .expect("a variant table"),
    );
    let message = design_file_to_string(&file)
        .expect_err("nine bands must not be written")
        .to_string();
    assert!(message.contains("material.color_variant"), "{message}");
    assert!(message.contains("the ordinary ray has 9 bands"), "{message}");
    assert!(message.contains("at most 8"), "{message}");
    // The limit itself loads, without a note.
    let at_limit = open_with_edited_variant(|table| {
        let band = table.o_ray[0].clone();
        table.o_ray = vec![band; MAX_VARIANT_BANDS];
    })
    .expect("the limit loads");
    assert_eq!(
        at_limit.load_notes,
        [] as [String; 0],
        "the limit loads without a note"
    );
    assert!(at_limit.design.material.color_variant_override.is_some());
}

type VariantTable = pleochroma_formats::native::ColorVariantTable;
type BandTable = pleochroma_formats::native::ColorVariantBandTable;
type BandSet = fn(&mut VariantTable) -> &mut Vec<BandTable>;

fn variant_bands(file: &mut pleochroma_formats::native::design::DesignFile, ray: BandSet) -> &mut Vec<BandTable> {
    ray(file.material.color_variant.as_mut().expect("a variant table"))
}

fn a_bad_band_is_named(
    file: &pleochroma_formats::native::design::DesignFile,
    ray: BandSet,
    name: &str,
) {
    let mut limit = file.clone();
    let bands = variant_bands(&mut limit, ray);
    bands.resize(MAX_VARIANT_BANDS, bands[0].clone());
    assert!(design_file_to_string(&limit).is_ok(), "eight bands of {name} are valid");
    let loaded = design_from_file(limit.clone()).expect("the valid band limit loads");
    assert_eq!(loaded.load_notes, [] as [String; 0]);
    assert!(loaded.design.material.color_variant_override.is_some());

    let band = variant_bands(&mut limit, ray)[0].clone();
    variant_bands(&mut limit, ray).push(band);
    let mut width = file.clone();
    variant_bands(&mut width, ray)[0].width_nm = 0.0;
    for (malformed, reason) in [
        (limit, format!("{name} has 9 bands")),
        (width, format!("band 1 of {name}: the center, width and peak must be finite")),
    ] {
        let message = design_file_to_string(&malformed).expect_err("the writer refuses invalid bands").to_string();
        assert!(message.contains("material.color_variant") && message.contains(&reason), "{message}");
        assert!(!message.contains("_ray"), "{message}");
        let loaded = design_from_file(malformed).expect("the design opens with legacy color");
        assert!(loaded.design.material.color_variant_override.is_none());
        let [note] = loaded.load_notes.as_slice() else {
            panic!("expected one load note: {:?}", loaded.load_notes);
        };
        assert!(note.contains(&reason) && !note.contains("_ray"), "{note}");
    }
}

fn an_unknown_shape_is_named(
    file: &pleochroma_formats::native::design::DesignFile,
    ray: BandSet,
    name: &str,
) {
    const FUTURE: &str = "future_shape";
    let mut file = file.clone();
    let bands = variant_bands(&mut file, ray);
    bands[0].shape = FUTURE.to_owned();
    let strict = variant_rays_from_table(name, bands)
        .expect_err("the strict band parser refuses unknown shapes")
        .to_string();
    let expected = format!("band 1 of {name}: the shape '{FUTURE}'");
    assert!(strict.contains(&expected) && !strict.contains("_ray"), "{strict}");
    let table = file.material.color_variant.as_ref().expect("the variant remains stored");
    assert_eq!(unknown_variant_name(table).as_deref(), Some(expected.as_str()));

    let loaded = design_from_file(file).expect("a future shape opens with the legacy color");
    assert!(loaded.design.material.color_variant_override.is_none());
    assert!(loaded.design.material.body_color_override.is_some());
    let mut saved = design_to_file(&loaded.design, None, &DesignExtras::default());
    assert_eq!(variant_bands(&mut saved, ray)[0].shape, FUTURE, "{name}");
    let text = design_file_to_string(&saved).expect("a future shape can be written back");
    assert!(text.contains(FUTURE), "{name}");
}

#[test]
fn a_bad_color_variant_names_the_ray_as_the_material_editor_does() {
    let o: BandSet = |table| &mut table.o_ray;
    let e: BandSet = |table| &mut table.e_ray;
    let beta: BandSet = |table| table.beta_ray.as_mut().expect("the biaxial set");
    let mut isotropic = uniaxial_choice();
    isotropic.absorption = AbsorptionTensor::isotropic(isotropic.absorption.o_ray.clone());
    let cases: [(VariantChoice, &[(&str, BandSet)]); 3] = [
        (uniaxial_choice(), &[("the ordinary ray", o), ("the extraordinary ray", e)]),
        (biaxial_choice(), &[("the alpha ray", o), ("the beta ray", beta), ("the gamma ray", e)]),
        (isotropic, &[("the color", o), ("the color", e)]),
    ];
    for (choice, rays) in cases {
        let file = design_to_file(&design_with(&choice), None, &DesignExtras::default());
        for &(name, ray) in rays {
            a_bad_band_is_named(&file, ray, name);
            an_unknown_shape_is_named(&file, ray, name);
        }
    }
}

#[test]
fn the_fallback_triple_is_the_face_up_color_of_a_stone_as_wide_as_the_reference() {
    let choice = uniaxial_choice();
    let host = GemMaterial::built_in()
        .iter()
        .find(|m| m.name == "Sapphire")
        .expect("a built-in");
    // The reference path is a stone width (5.5 mm): the color is the tensor over the face-up
    // path of that stone through the host's default frame, not over 5.5 mm of light path.
    let lab = face_up_swatch(
        &choice.absorption,
        choice.unit,
        f64::from(choice.reference_path_mm),
        host,
    )
    .lab;
    let expected = nearest_legacy_rgb(lab);
    let file = design_to_file(&design_with(&choice), None, &DesignExtras::default());
    let written = file
        .material
        .body_color_override
        .expect("a fallback triple");
    assert_eq!(
        written.map(|v| convert::narrow(v).to_bits()),
        expected.map(f32::to_bits)
    );
    // A host that is not a built-in has no frame: the unpolarised color is read instead.
    let mut nameless = design_with(&choice);
    nameless.material.name = Some("Unknown Custom Stone".to_owned());
    let unpolarised = nearest_legacy_rgb(
        body_colors(
            &choice.absorption,
            face_up_swatch_path(choice.unit, choice.reference_path_mm),
            Illuminant::D65,
        )
        .unpolarised
        .lab,
    );
    let file = design_to_file(&nameless, None, &DesignExtras::default());
    assert_eq!(
        file.material
            .body_color_override
            .expect("a fallback triple")
            .map(|v| convert::narrow(v).to_bits()),
        unpolarised.map(f32::to_bits)
    );
}

#[test]
fn an_older_builds_color_edit_beats_the_variant_it_could_not_see() {
    let choice = uniaxial_choice();
    // An older build kept the table, wrote its own triple: the variant is dropped, the cutter's
    // color wins.
    let mut file = design_to_file(&design_with(&choice), None, &DesignExtras::default());
    file.material.body_color_override = Some([0.25, 0.5, 1.75]);
    let loaded = design_from_file(file).expect("load").design.material;
    assert_eq!(loaded.color_variant_override, None);
    assert_eq!(loaded.body_color_override, Some([0.25, 0.5, 1.75]));

    // It cleared the color ("Material Default" there): the variant is dropped too.
    let mut file = design_to_file(&design_with(&choice), None, &DesignExtras::default());
    file.material.body_color_override = None;
    let loaded = design_from_file(file).expect("load").design.material;
    assert_eq!(loaded.color_variant_override, None);
    assert_eq!(loaded.body_color_override, None);

    // An unedited file keeps the variant, and so does a file from before the field existed.
    let file = design_to_file(&design_with(&choice), None, &DesignExtras::default());
    let loaded = design_from_file(file).expect("load").design.material;
    assert_eq!(loaded.color_variant_override, Some(choice.clone()));
    let mut file = design_to_file(&design_with(&choice), None, &DesignExtras::default());
    file.material
        .color_variant
        .as_mut()
        .expect("a variant table")
        .fallback_rgb = None;
    file.material.body_color_override = Some([0.25, 0.5, 1.75]);
    let loaded = design_from_file(file).expect("load").design.material;
    assert_eq!(loaded.color_variant_override, Some(choice));
}

/// The checked writer refuses a variant value the reader refuses.
#[test]
fn a_non_finite_or_non_positive_band_value_is_refused_by_the_writer_and_left_out_on_load() {
    for edit in [
        (|table: &mut pleochroma_formats::native::ColorVariantTable| {
            table.o_ray[0].peak = f64::NAN;
        }) as fn(&mut pleochroma_formats::native::ColorVariantTable),
        |table| table.o_ray[0].width_nm = 0.0,
        |table| table.o_ray[0].peak = -0.1,
        |table| table.reference_path_mm = 0.0,
    ] {
        let loaded = open_with_edited_variant(edit).expect("the design still opens");
        assert_eq!(loaded.design.material.color_variant_override, None);
        assert_eq!(loaded.load_notes.len(), 1);

        let mut file = design_to_file(
            &design_with(&uniaxial_choice()),
            None,
            &DesignExtras::default(),
        );
        edit(
            file.material
                .color_variant
                .as_mut()
                .expect("a variant table"),
        );
        assert!(design_file_to_string(&file).is_err());
    }
}

/// A variant with `reference_path_mm = 0` passes the bare writer but not the checked ones.
#[test]
fn a_variant_with_no_usable_width_is_not_written_unchecked() {
    // The writer solves the fallback color for such a width at the default stone width, so the
    // file is built; the checked writer refuses it, because the reader would.
    let mut choice = uniaxial_choice();
    choice.reference_path_mm = 0.0;
    let design = design_with(&choice);
    let file = design_to_file(&design, None, &DesignExtras::default());
    assert!(pleochroma_formats::native::design::to_string(&file).is_ok());
    assert!(design_to_string(&design, None, &DesignExtras::default()).is_err());
    assert!(design_file_to_string(&file).is_err());
}

/// A variant with a unit this build does not know is written back while the color is unchanged.
#[test]
fn a_variant_with_an_unknown_unit_is_written_back_while_the_color_is_unchanged() {
    let set_unit = |table: &mut pleochroma_formats::native::ColorVariantTable| {
        table.unit = "per_inch".to_owned();
        table
            .unknown
            .insert("future_key".to_owned(), toml::Value::Integer(3));
    };
    let loaded = open_with_edited_variant(set_unit).expect("opens");
    assert_eq!(loaded.load_notes.len(), 1);
    let again = design_to_file(&loaded.design, None, &DesignExtras::default());
    let table = again.material.color_variant.expect("the table is kept");
    assert_eq!(table.unit, "per_inch");
    assert!(table.unknown.contains_key("future_key"));

    // A color the cutter chose afterwards wins: the old table goes.
    let mut edited = loaded.design;
    edited.material.body_color_override = Some([0.5, 0.5, 0.5]);
    let changed = design_to_file(&edited, None, &DesignExtras::default());
    assert!(changed.material.color_variant.is_none());
}

/// Unknown keys of a variant this build reads are written back.
#[test]
fn the_unknown_keys_of_a_variant_this_build_reads_are_written_back() {
    let loaded = open_with_edited_variant(|table| {
        table
            .unknown
            .insert("future_key".to_owned(), toml::Value::Integer(3));
    })
    .expect("opens");
    assert!(loaded.design.material.color_variant_override.is_some());
    let again = design_to_file(&loaded.design, None, &DesignExtras::default());
    let table = again.material.color_variant.expect("the table is written");
    assert!(table.unknown.contains_key("future_key"));
}

/// The triple a file records is solved for the host the design has now. Each save in one
/// process follows its own host: nothing kept from an earlier save answers for a later one.
#[test]
fn the_triple_written_for_a_variant_is_the_solve_for_the_design_host() {
    let choice = uniaxial_choice();
    for name in ["Sapphire", "Ruby", "Quartz", "Sapphire"] {
        let mut design = design_with(&choice);
        design.material.name = Some(name.to_owned());
        let file = design_to_file(&design, None, &DesignExtras::default());
        let expected = legacy_triple_for_variant(&choice, Some(name)).map(f32::to_bits);
        let written = file
            .material
            .body_color_override
            .expect("a variant file carries its triple")
            .map(|v| convert::narrow(v).to_bits());
        assert_eq!(written, expected, "host {name}");
    }
}

/// What an older reader takes from `file`: the top-level triple as `f32` bits.
fn legacy_bits(file: &pleochroma_formats::native::design::DesignFile) -> [u32; 3] {
    file.material
        .body_color_override
        .expect("a variant file carries its triple")
        .map(|v| convert::narrow(v).to_bits())
}

/// Fails when a save through one memo solves again for
/// unchanged inputs (the count rises), when a changed host or variant input is answered from
/// the memo (the count stays), or when the memo's bytes differ from a fresh save's.
#[test]
fn successive_saves_of_one_document_solve_the_compatibility_color_once() {
    let memo = CompatColorMemo::default();
    let save = |design: &crate::design::Design| {
        design_to_string_remembering(design, None, &DesignExtras::default(), false, &memo)
            .expect("saves")
    };
    let fresh = |design: &crate::design::Design| {
        design_to_string(design, None, &DesignExtras::default()).expect("saves")
    };

    let mut design = design_with(&uniaxial_choice());
    let first = save(&design);
    for _ in 0..3 {
        assert_eq!(save(&design), first);
    }
    assert_eq!(
        memo.solves(),
        1,
        "four saves of unchanged inputs solve once"
    );
    assert_eq!(first, fresh(&design), "the memo changes no byte");

    // Control: inputs that do not reach the triple solve nothing.
    design.material.specific_gravity_override = Some(4.0);
    design.material.name = Some("sapphire".to_owned());
    save(&design);
    assert_eq!(memo.solves(), 1, "the same built-in host in another case");

    // Each effective input on its own: host, tensor, unit and width.
    let mut expected = 1;
    let changes: [fn(&mut crate::design::Design); 4] = [
        |d| d.material.name = Some("Ruby".to_owned()),
        |d| variant_of(d).absorption.o_ray[0].peak = 0.9,
        |d| variant_of(d).unit = AbsorptionUnit::ModelUnit,
        |d| variant_of(d).reference_path_mm = 9.0,
    ];
    for change in changes {
        change(&mut design);
        let resaved = save(&design);
        expected += 1;
        assert_eq!(memo.solves(), expected);
        assert_eq!(resaved, fresh(&design));
        save(&design);
        assert_eq!(memo.solves(), expected, "and is then held");
    }

    // A clone of the memo, as a save worker holds it, shares the held triple.
    let worker = memo.clone();
    design_to_string_remembering(&design, None, &DesignExtras::default(), false, &worker)
        .expect("saves");
    assert_eq!(memo.solves(), expected);
}

fn variant_of(design: &mut crate::design::Design) -> &mut VariantChoice {
    design
        .material
        .color_variant_override
        .as_mut()
        .expect("the variant")
}

/// The triple of a variant that absorbs nothing is exactly zero in all three
/// bands (the solver returns a peak below twice its search floor as 0), in a save with and
/// without a memo. Fails when the written triple is off by a bit.
#[test]
fn a_variant_that_absorbs_nothing_writes_the_zero_triple_bit_for_bit() {
    let mut choice = uniaxial_choice();
    choice.absorption = AbsorptionTensor::isotropic(Vec::new());
    let design = design_with(&choice);
    let memo = CompatColorMemo::default();
    let zero = [0.0_f32.to_bits(); 3];
    let plain = design_to_file(&design, None, &DesignExtras::default());
    assert_eq!(legacy_bits(&plain), zero);
    let held = design_to_string_remembering(&design, None, &DesignExtras::default(), false, &memo)
        .expect("saves");
    assert_eq!(
        held,
        design_to_string(&design, None, &DesignExtras::default()).expect("saves")
    );
    // Control: a variant that does absorb writes another triple.
    let colored = design_to_file(
        &design_with(&uniaxial_choice()),
        None,
        &DesignExtras::default(),
    );
    assert_ne!(legacy_bits(&colored), zero);
}

/// An identity record does not pay the legacy solve, and still tells variants and hosts
/// apart.
#[test]
fn an_identity_record_holds_no_legacy_triple_and_still_names_the_variant_and_host() {
    let design = design_with(&uniaxial_choice());
    let identity = design_to_identity_file(&design);
    assert_eq!(identity.material.body_color_override, None);
    let table = identity
        .material
        .color_variant
        .as_ref()
        .expect("the variant");
    assert_eq!(table.fallback_rgb, None);

    let json = |design: &crate::design::Design| {
        serde_json::to_string(&design_to_identity_file(design)).expect("serializes")
    };
    let base = json(&design);
    let mut other_host = design.clone();
    other_host.material.name = Some("Ruby".to_owned());
    assert_ne!(base, json(&other_host), "the host is part of the identity");
    let other_variant = design_with(&biaxial_choice());
    assert_ne!(
        base,
        json(&other_variant),
        "the variant is part of the identity"
    );
    assert_eq!(base, json(&design), "the identity is stable");
}
