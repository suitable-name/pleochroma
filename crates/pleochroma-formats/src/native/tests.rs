//! Round trips of the shared tables ([`PreformTable`], [`MaterialTable`], [`TierTable`],
//! [`HistoryTable`], [`CustomMaterialSnapshot`]) through the text of a design file. The
//! document itself ([`DesignFile`]) is tested in `design/tests.rs`; this crate has no
//! editor `Design` type, so documents are built directly via the `new` constructors.

use super::{
    design::{DesignFile, ScheduleTable, parse, to_string},
    *,
};

fn schedule() -> ScheduleTable {
    ScheduleTable {
        gemcad_version: String::new(),
        gear_teeth: 96,
        gear_reference_angle: 0.0,
        symmetry_order: 4,
        mirror: true,
        refractive_index: 1.62,
        headers: Vec::new(),
        footnotes: Vec::new(),
        unknown: toml::Table::new(),
    }
}

/// A tier with the geometry a design file requires of every tier.
fn tier(name: &str, constraint: NativeMeetConstraint) -> TierTable {
    TierTable::new(name, constraint, Vec::new())
        .with_angle_deg(Some(40.0))
        .with_indices(Some(vec![0.0, 24.0]))
}

/// A minimal, valid design document used by several tests below.
fn sample_file() -> DesignFile {
    DesignFile::new(
        PreformTable::new(NativePreformShape::Block, 1.0, 1.0, 2.0),
        MaterialTable::new(Some("Diamond".to_string()), None, Some(1.62)),
        schedule(),
        Some(6.5),
        vec![tier("T", NativeMeetConstraint::MeetExisting)],
    )
}

fn write(file: &DesignFile) -> String {
    to_string(file).expect("must serialize")
}

fn read(text: &str) -> DesignFile {
    parse(text).expect("must parse")
}

/// A hand-written design file of header `version` whose `[preform]` body is
/// `preform_body`, with one tier carrying `tier_extra` extra lines.
fn hand_written(version: u32, preform_body: &str, tier_extra: &str) -> String {
    format!(
        "format = \"pleochroma-design\"\nversion = {version}\n\n[preform]\n{preform_body}\n\n\
         [material]\nname = \"Diamond\"\n\n[schedule]\ngear_teeth = 96\n\
         gear_reference_angle = 0.0\nsymmetry_order = 4\nmirror = true\n\
         refractive_index = 1.62\n\n[[tiers]]\nname = \"T\"\n\
         constraint = {{ kind = \"meet_existing\" }}\nangle_deg = 40.0\n\
         indices = [0.0, 24.0]\n{tier_extra}"
    )
}

const BLOCK_PREFORM: &str =
    "shape = { kind = \"block\" }\nhalf_width = 1.0\nlength_over_width = 1.0\ndepth = 2.0";

/// A tier without a relation writes no `angle_relation` key, and one with a relation
/// round-trips it.
#[test]
fn a_tier_relation_is_written_only_when_present_and_round_trips() {
    let plain = write(&sample_file());
    assert!(!plain.contains("angle_relation"));
    assert_eq!(read(&plain).tiers[0].angle_relation, None);

    let mut native = sample_file();
    native.tiers[0] = native.tiers[0]
        .clone()
        .with_angle_relation(Some("@4 - 2".to_string()));
    native.version = native.needed_version();
    let text = write(&native);
    assert_eq!(text.matches("angle_relation = \"@4 - 2\"").count(), 1);
    let parsed = read(&text);
    assert_eq!(parsed, native);
    assert_eq!(parsed.tiers[0].angle_relation.as_deref(), Some("@4 - 2"));
    assert_eq!(write(&parsed), text);
}

/// A material table with no override must not even write the
/// `refractive_index_override` key, and that text must still parse with the field
/// loading back as `None`.
#[test]
fn a_material_table_with_no_ri_override_omits_the_key_and_still_loads_as_none() {
    let mut native = sample_file();
    native.material.refractive_index_override = None; // the case under test
    let text = write(&native);
    assert!(
        !text.contains("refractive_index_override"),
        "an unset override must not appear in the written TOML at all:\n{text}"
    );
    assert_eq!(read(&text).material.refractive_index_override, None);
}

// --- `PreformTable::y_offset` round-trips and defaults to `0.0` ---

/// `PreformTable::new` must default `y_offset` to `0.0`, and
/// [`PreformTable::with_y_offset`] must set exactly that field.
#[test]
fn preform_table_y_offset_defaults_to_zero_and_with_y_offset_sets_it() {
    let table = PreformTable::new(NativePreformShape::Block, 1.0, 1.0, 2.0);
    assert_eq!(table.y_offset, 0.0);
    let offset_table = table.with_y_offset(0.35);
    assert_eq!(offset_table.y_offset, 0.35);
}

/// A non-zero `y_offset` must survive a serialize/parse round trip.
#[test]
fn preform_table_y_offset_round_trips_through_toml_text() {
    let mut native = sample_file();
    native.preform = native.preform.with_y_offset(0.35);
    let parsed = read(&write(&native));
    assert_eq!(parsed.preform.y_offset, 0.35);
}

/// A file with no `y_offset` key in `[preform]` still parses, with `y_offset` at `0.0`.
#[test]
fn a_preform_table_with_no_y_offset_key_parses_and_defaults_to_zero() {
    let parsed = read(&hand_written(1, BLOCK_PREFORM, ""));
    assert_eq!(parsed.preform.y_offset, 0.0);
}

// --- `NativePreformShape::Planes` round-trips and keeps the Block form unchanged ---

/// The six `[nx, ny, nz, m]` rows of a box, used by the plane-set tests below.
fn box_rows() -> Vec<[f64; 4]> {
    vec![
        [1.0, 0.0, 0.0, 1.2],
        [-1.0, 0.0, 0.0, 1.2],
        [0.0, 1.0, 0.0, 0.9],
        [0.0, -1.0, 0.0, 0.9],
        [0.0, 0.0, 1.0, 1.5],
        [0.0, 0.0, -1.0, 1.5],
    ]
}

/// A plane-set preform must survive a serialize/parse round trip through the document
/// text, written with the `kind = "planes"`, `planes` and `source` keys, and the
/// size fields must come back untouched.
#[test]
fn a_plane_set_preform_round_trips_through_toml_text() {
    let mut native = sample_file();
    native.preform = PreformTable::new(
        NativePreformShape::Planes {
            planes: box_rows(),
            source: "plan 'Aqua'".into(),
        },
        1.2,
        1.25,
        1.8,
    );
    native.version = native.needed_version();
    let text = write(&native);
    assert!(text.contains("kind = \"planes\""), "{text}");
    assert!(text.contains("planes = "), "{text}");
    assert!(text.contains("source = "), "{text}");
    let parsed = read(&text);
    assert_eq!(parsed, native);
    match &parsed.preform.shape {
        NativePreformShape::Planes { planes, source } => {
            assert_eq!(planes, &box_rows());
            assert_eq!(source, "plan 'Aqua'");
        }
        other => panic!("expected a plane set, got {other:?}"),
    }
    assert_eq!(parsed.preform.half_width, 1.2);
    assert_eq!(parsed.preform.length_over_width, 1.25);
    assert_eq!(parsed.preform.depth, 1.8);
    assert_eq!(write(&parsed), text);
}

/// A plane set whose table has no `source` key loads with an empty source.
#[test]
fn a_plane_set_preform_without_a_source_key_loads_with_an_empty_source() {
    let preform = "shape = { kind = \"planes\", planes = [[1.0, 0.0, 0.0, 1.2], \
                   [-1.0, 0.0, 0.0, 1.2], [0.0, 1.0, 0.0, 0.9], [0.0, -1.0, 0.0, 0.9], \
                   [0.0, 0.0, 1.0, 1.5], [0.0, 0.0, -1.0, 1.5]] }\n\
                   half_width = 1.2\nlength_over_width = 1.25\ndepth = 1.8";
    let parsed = read(&hand_written(4, preform, ""));
    match &parsed.preform.shape {
        NativePreformShape::Planes { planes, source } => {
            assert_eq!(planes, &box_rows());
            assert_eq!(source, "");
        }
        other => panic!("expected a plane set, got {other:?}"),
    }
}

/// A Block preform writes `kind = "block"` and no `planes` or `source` keys.
#[test]
fn the_block_preform_text_is_unchanged_by_the_plane_set_kind() {
    let text = write(&sample_file());
    assert!(text.contains("kind = \"block\""), "{text}");
    assert!(!text.contains("planes"), "{text}");
    assert_eq!(read(&text).preform.shape, NativePreformShape::Block);
}

// --- `MaterialTable::custom` round-trips through TOML text ---

/// The custom snapshot used by most of the tests below.
fn trigonal_snapshot() -> CustomMaterialSnapshot {
    CustomMaterialSnapshot::new(
        1.62,
        0.017,
        -0.021,
        Some(3.06),
        "Trigonal",
        "UniaxialNegative",
    )
}

/// A [`CustomMaterialSnapshot`] attached via [`MaterialTable::with_custom`] must
/// survive a serialize/parse round trip untouched.
#[test]
fn material_table_custom_snapshot_round_trips_through_toml_text() {
    let mut native = sample_file();
    let snapshot = trigonal_snapshot();
    native.material = native.material.with_custom(Some(snapshot.clone()));
    let parsed = read(&write(&native));
    assert_eq!(parsed.material.custom, Some(snapshot));
}

/// A body color attached via [`CustomMaterialSnapshot::with_body_color`] must
/// survive a TOML text round trip with the identical `f32` bits, written as the
/// shortest decimal of each component (`0.2`, not `0.20000000298023224`).
#[test]
fn custom_snapshot_body_color_round_trips_through_toml_text() {
    let mut native = sample_file();
    let color = [0.2_f32, 0.6, 1.8];
    let snapshot = trigonal_snapshot().with_body_color(Some(color));
    native.material = native.material.with_custom(Some(snapshot.clone()));
    let text = write(&native);
    let compact: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    assert!(compact.contains("absorption_rgb=[0.2,0.6,1.8"), "{text}");
    let custom = read(&text)
        .material
        .custom
        .expect("custom snapshot loads back");
    assert_eq!(custom, snapshot);
    let got = custom.body_color().expect("body color loads back");
    assert_eq!(got.map(f32::to_bits), color.map(f32::to_bits));
}

/// A custom snapshot with no body color must not write an `absorption_rgb` key,
/// and must load back as colorless.
#[test]
fn custom_snapshot_without_body_color_writes_no_absorption_rgb_key() {
    let mut native = sample_file();
    native.material = native.material.with_custom(Some(trigonal_snapshot()));
    let text = write(&native);
    assert!(!text.contains("absorption_rgb"), "{text}");
    let custom = read(&text)
        .material
        .custom
        .expect("custom snapshot loads back");
    assert_eq!(custom.body_color(), None);
}

/// Each dispersion model kind survives a TOML text round trip exactly, written as a
/// `[material.custom.dispersion_model]` table with a `kind` key.
#[test]
fn custom_snapshot_dispersion_model_round_trips_through_toml_text() {
    let models = [
        (
            "sellmeier1",
            DispersionModelDto::Sellmeier1 {
                b1: 1.039_612_2,
                c1: 0.006_000_699,
            },
        ),
        (
            "sellmeier3",
            DispersionModelDto::Sellmeier3 {
                b: [1.039_612_2, 0.231_792_35, 1.010_469_4],
                c: [0.006_000_699, 0.020_017_914, 103.56065],
            },
        ),
        (
            "cauchy",
            DispersionModelDto::Cauchy {
                a: 1.7,
                b: 0.006,
                c: -0.00001,
            },
        ),
    ];
    for (kind, model) in models {
        let mut native = sample_file();
        let snapshot = CustomMaterialSnapshot::new(1.7, 0.02, 0.0, None, "Cubic", "Isotropic")
            .with_dispersion_model(Some(model.clone()));
        native.material = native.material.with_custom(Some(snapshot.clone()));
        let text = write(&native);
        assert!(
            text.contains("[material.custom.dispersion_model]"),
            "{text}"
        );
        assert!(text.contains(&format!("kind = \"{kind}\"")), "{text}");
        let custom = read(&text)
            .material
            .custom
            .expect("custom snapshot loads back");
        assert_eq!(custom.dispersion_model, Some(model), "{kind}");
        assert_eq!(custom, snapshot, "{kind}");
        assert!(
            custom.unknown.is_empty(),
            "the table is not left in unknown"
        );
    }
}

/// A snapshot without a model writes no `dispersion_model` key, and a file without one
/// loads with `None`.
#[test]
fn custom_snapshot_without_a_dispersion_model_writes_no_key() {
    let mut native = sample_file();
    let snapshot =
        CustomMaterialSnapshot::new(1.62, 0.017, -0.021, None, "Trigonal", "UniaxialNegative");
    native.material = native.material.with_custom(Some(snapshot));
    let text = write(&native);
    assert!(!text.contains("dispersion_model"), "{text}");
    let custom = read(&text)
        .material
        .custom
        .expect("custom snapshot loads back");
    assert_eq!(custom.dispersion_model, None);
}

/// A hand-written table with whole numbers loads; one this build cannot read (a model kind
/// from a newer build, or a missing coefficient) loads as `None` without failing the file.
#[test]
fn an_unreadable_dispersion_model_loads_as_none_and_a_hand_written_one_loads() {
    let mut native = sample_file();
    native.material = native
        .material
        .with_custom(Some(CustomMaterialSnapshot::new(
            1.62,
            0.017,
            0.0,
            None,
            "Cubic",
            "Isotropic",
        )));
    let base = write(&native);

    let by_hand = format!(
        "{base}\n[material.custom.dispersion_model]\nkind = \"sellmeier1\"\nb1 = 1\nc1 = 0.01\n"
    );
    let custom = read(&by_hand)
        .material
        .custom
        .expect("custom snapshot loads back");
    assert_eq!(
        custom.dispersion_model,
        Some(DispersionModelDto::Sellmeier1 { b1: 1.0, c1: 0.01 })
    );

    for bad in [
        "kind = \"tabulated\"\nsamples = [1.5, 1.6]\n",
        "kind = \"cauchy\"\na = 1.7\n",
        "kind = \"sellmeier3\"\nb = [1.0, 2.0]\nc = [0.1, 0.2, 0.3]\n",
    ] {
        let text = format!("{base}\n[material.custom.dispersion_model]\n{bad}");
        let custom = read(&text)
            .material
            .custom
            .expect("custom snapshot loads back");
        assert_eq!(custom.dispersion_model, None, "{bad}");
        assert_eq!(custom.mean_ri, 1.62, "the plain numbers are still there");
    }
}

/// A dispersion model this build cannot read is not deleted by opening and saving the file:
/// the raw table stays in `unknown` and is written back, for every curve key.
#[test]
fn an_unreadable_dispersion_model_is_written_back_unchanged() {
    let mut native = sample_file();
    native.material = native
        .material
        .with_custom(Some(CustomMaterialSnapshot::new(
            1.62,
            0.017,
            0.0,
            None,
            "Cubic",
            "Isotropic",
        )));
    let base = write(&native);
    for key in [
        "dispersion_model",
        "dispersion_model_e",
        "dispersion_model_alpha",
        "dispersion_model_gamma",
    ] {
        let text = format!(
            "{base}\n[material.custom.{key}]\nkind = \"tabulated\"\nsamples = [1.5, 1.6]\n"
        );
        let parsed = read(&text);
        let custom = parsed
            .material
            .custom
            .as_ref()
            .expect("snapshot loads back");
        assert_eq!(custom.dispersion_model, None, "{key}");
        assert_eq!(custom.dispersion_model_e, None, "{key}");
        let kept = custom
            .unknown
            .get(key)
            .and_then(toml::Value::as_table)
            .expect("the raw table is kept");
        assert_eq!(
            kept.get("kind").and_then(toml::Value::as_str),
            Some("tabulated")
        );
        let saved = write(&parsed);
        assert!(
            saved.contains(&format!("[material.custom.{key}]")),
            "{saved}"
        );
        assert!(saved.contains("kind = \"tabulated\""), "{saved}");
        assert_eq!(read(&saved), parsed, "{key}");

        // Setting a model of this build's own replaces the parked table: one key, not two.
        let model = DispersionModelDto::Cauchy {
            a: 1.7,
            b: 0.006,
            c: 0.0,
        };
        let mut replaced = parsed.clone();
        let snapshot = replaced.material.custom.take().expect("snapshot");
        let snapshot = if key == "dispersion_model" {
            snapshot.with_dispersion_model(Some(model))
        } else if key == "dispersion_model_e" {
            snapshot.with_axis_dispersion(Some(model), None, None)
        } else if key == "dispersion_model_alpha" {
            snapshot.with_axis_dispersion(None, Some(model), None)
        } else {
            snapshot.with_axis_dispersion(None, None, Some(model))
        };
        assert!(snapshot.unknown.is_empty(), "{key}");
        replaced.material.custom = Some(snapshot);
        let saved = write(&replaced);
        assert_eq!(
            saved.matches(&format!("[material.custom.{key}]")).count(),
            1
        );
        assert!(!saved.contains("tabulated"), "{saved}");
    }
}

/// A gem figure of the wrong type is kept in the table's `unknown` and written back.
#[test]
fn an_unreadable_gem_figure_is_written_back_unchanged() {
    let base = write(&gem_file(Some(full_gem_table())));
    let text = with_edited_gem_table(&base, |gem| {
        gem.insert("mohs".to_owned(), "hard".into());
    });
    let parsed = read(&text);
    let table = parsed
        .material
        .custom
        .as_ref()
        .and_then(|c| c.gem_data.as_ref())
        .expect("table loads");
    assert_eq!(table.mohs, None);
    assert_eq!(
        table.unknown.get("mohs").and_then(toml::Value::as_str),
        Some("hard")
    );
    let saved = write(&parsed);
    assert!(saved.contains("mohs = \"hard\""), "{saved}");
    assert_eq!(read(&saved), parsed);

    // A gem_data that is not a table at all is kept on the snapshot.
    let mut doc: toml::Table = toml::from_str(&base).expect("valid toml");
    let custom = doc
        .get_mut("material")
        .and_then(toml::Value::as_table_mut)
        .and_then(|m| m.get_mut("custom"))
        .and_then(toml::Value::as_table_mut)
        .expect("[material.custom]");
    custom.insert("gem_data".to_owned(), "none".into());
    let parsed = read(&toml::to_string(&doc).expect("serializes"));
    let custom = parsed.material.custom.as_ref().expect("snapshot");
    assert_eq!(custom.gem_data, None);
    assert_eq!(
        custom.unknown.get("gem_data").and_then(toml::Value::as_str),
        Some("none")
    );
    assert!(write(&parsed).contains("gem_data = \"none\""));
}

/// The stored `f64` of an `f32` narrows back to the identical `f32`, whatever the value.
#[test]
fn stored_f32_values_return_their_exact_bits() {
    let mut values = vec![
        0.1_f32,
        0.2,
        1.0 / 3.0,
        f32::MIN_POSITIVE,
        f32::from_bits(1),
        f32::MAX,
        -0.0,
        16_777_217.0,
        1.0e-30,
        -f32::from_bits(1),
        -f32::MIN_POSITIVE,
        f32::MIN,
        f32::INFINITY,
        f32::NEG_INFINITY,
    ];
    values.extend((0..2000_u32).map(|i| f32::from_bits(0x3f00_0000 + i.wrapping_mul(7919))));
    for v in values {
        let color = CustomMaterialSnapshot::new(1.5, 0.0, 0.0, None, "Cubic", "Isotropic")
            .with_body_color(Some([v, v, v]));
        let back = color.body_color().expect("color stored");
        assert_eq!(back.map(f32::to_bits), [v.to_bits(); 3], "{v:e}");
    }
}

/// A non-finite input comes back unchanged: finiteness is the caller's check.
#[test]
fn stored_f64_passes_non_finite_through() {
    assert!(stored_f64(f32::NAN).is_nan());
    assert_eq!(stored_f64(f32::INFINITY), f64::INFINITY);
    assert_eq!(stored_f64(f32::NEG_INFINITY), f64::NEG_INFINITY);
}

/// The scalars every hand-written `[material.custom]` table of the tests below starts with.
const CUSTOM_SCALARS: &str = "mean_ri = 1.5\ndispersion_delta = 0.01\nbirefringence_delta = 0.0\n\
                              crystal_system = \"Cubic\"\noptical_character = \"Isotropic\"\n";

/// A hand-written file whose `[material]` holds a `[material.custom]` table with `custom_body`
/// after the required scalars.
fn with_custom_table(custom_body: &str) -> String {
    hand_written(5, BLOCK_PREFORM, "").replace(
        "name = \"Diamond\"\n",
        &format!("name = \"Diamond\"\n\n[material.custom]\n{CUSTOM_SCALARS}{custom_body}\n"),
    )
}

/// A key a newer build added inside a leaf table is kept by a read and a write, for each of the
/// leaf tables: the ray bands, a color variant band, a meet pick entry, a surface facet entry
/// and `[source]`.
#[test]
fn an_unknown_key_inside_a_leaf_table_round_trips() {
    let ray_bands = with_custom_table(
        "\n[material.custom.absorption_ray_bands_per_mm]\no = [[500.0, 40.0, 0.2]]\n\
         e = [[510.0, 40.0, 0.1]]\nfuture = 1\n",
    );
    let variant_band = hand_written(5, BLOCK_PREFORM, "").replace(
        "name = \"Diamond\"\n",
        "name = \"Diamond\"\n\n[material.color_variant]\nkey = \"custom\"\nlabel = \"C\"\n\
         unit = \"per_mm\"\nreference_path_mm = 7.0\npleochroic = false\n\
         o_ray = [{ center_nm = 550.0, width_nm = 40.0, peak = 0.3, shape = \"wavelength\", \
         future = 1 }]\n",
    );
    let meet_pick = hand_written(
        5,
        BLOCK_PREFORM,
        "meet_pick = [{ tier = 0, at = 1.0, future = 1 }, { tier = 0, at = 2.0 }, \
         { tier = 0, at = 3.0 }]\n",
    );
    let surface_facet = hand_written(
        5,
        BLOCK_PREFORM,
        "surface_facets = [{ at = 12.0, surface = \"Fine\", future = 1 }]\n",
    );
    let source = format!(
        "{}\n[source]\nvol_w3 = 0.6\nfuture = 1\n",
        hand_written(5, BLOCK_PREFORM, "")
    );
    for text in [
        &ray_bands,
        &variant_band,
        &meet_pick,
        &surface_facet,
        &source,
    ] {
        let written = write(&read(text));
        assert!(written.contains("future = 1"), "{written}");
        assert_eq!(write(&read(&written)), written);
    }
    let parsed = read(&ray_bands);
    let rays = parsed
        .material
        .custom
        .as_ref()
        .and_then(|custom| custom.absorption_ray_bands_per_mm.as_ref())
        .expect("ray bands");
    assert_eq!(rays.unknown.get("future"), Some(&toml::Value::Integer(1)));
}

/// A dispersion table with a key this build does not know is kept whole under the material's
/// own `unknown` and reads as no model; the same table without the key reads as a model.
#[test]
fn a_dispersion_table_with_an_extra_key_is_parked_whole() {
    let cauchy = "\n[material.custom.dispersion_model]\nkind = \"cauchy\"\na = 1.7\nb = 0.006\n\
                  c = 0.0\n";
    let exact = read(&with_custom_table(cauchy));
    let custom = exact.material.custom.as_ref().expect("snapshot");
    assert!(custom.dispersion_model.is_some());
    assert!(!custom.unknown.contains_key("dispersion_model"));

    let extended = read(&with_custom_table(&format!("{cauchy}d = 0.1\n")));
    let custom = extended.material.custom.as_ref().expect("snapshot");
    assert_eq!(custom.dispersion_model, None);
    assert!(custom.unknown["dispersion_model"].is_table());
    let written = write(&extended);
    assert!(written.contains("d = 0.1"), "{written}");
    assert_eq!(write(&read(&written)), written);
}

/// A color recipe with a key this build does not know is parked the same way, and setting a
/// recipe replaces the parked one.
#[test]
fn a_color_recipe_with_an_extra_key_is_parked_whole() {
    let recipe = "\n[material.custom.color_recipe]\nrecipe_json = \"{}\"\n\
                  fallback_rgb = [0.1, 0.2, 0.3]\n";
    let exact = read(&with_custom_table(recipe));
    let custom = exact.material.custom.as_ref().expect("snapshot");
    assert!(custom.color_recipe.is_some());

    let extended = read(&with_custom_table(&format!("{recipe}future = 1\n")));
    let custom = extended.material.custom.clone().expect("snapshot");
    assert_eq!(custom.color_recipe, None);
    assert!(custom.unknown["color_recipe"].is_table());
    assert!(write(&extended).contains("future = 1"));
    let replaced = custom.with_color_recipe(Some(ColorRecipeDto {
        recipe_json: "{}".to_owned(),
        fallback_rgb: [0.0; 3],
    }));
    assert!(!replaced.unknown.contains_key("color_recipe"));
}

/// A history table that holds only an unknown key is not empty, so a caller does not drop it.
#[test]
fn a_history_table_with_only_an_unknown_key_is_not_empty() {
    let mut unknown = toml::Table::new();
    unknown.insert("x".to_owned(), toml::Value::Integer(1));
    let table = HistoryTable {
        entries: Vec::new(),
        unknown,
    };
    assert!(!table.is_empty());
    assert!(sample_file().with_history(table).history.is_some());
    assert!(HistoryTable::new(Vec::new()).is_empty());
}

/// A material with no custom snapshot must not even write a `[material.custom]`
/// table, and must still load back as `None`.
#[test]
fn material_table_with_no_custom_snapshot_omits_the_table() {
    let text = write(&sample_file());
    assert!(!text.contains("[material.custom]"));
    assert_eq!(read(&text).material.custom, None);
}

// --- `MaterialTable::body_color_override` round-trips through TOML text ---

/// A body-color override attached via [`MaterialTable::with_body_color_override`]
/// must survive a serialize/parse round trip bit for bit, written as a plain
/// `body_color_override = [r, g, b]` array under `[material]`.
#[test]
fn material_table_body_color_override_round_trips_through_toml_text() {
    let mut native = sample_file();
    // `f64` on the wire (TOML's only float); `pleochroma-cut-core` converts the
    // editor's `f32` triple to these shortest-decimal values -- see its
    // `native::convert::body_color_to_table`.
    let yellow = [0.2f64, 0.4, 2.8];
    native.material = native.material.with_body_color_override(Some(yellow));
    let text = write(&native);
    // The TOML writer spreads the array over several lines with a trailing comma;
    // compare with all whitespace removed so only the digits matter.
    let compact: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    assert!(
        compact.contains("body_color_override=[0.2,0.4,2.8"),
        "{text}"
    );
    let parsed = read(&text);
    let got = parsed.material.body_color_override.expect("must load back");
    assert_eq!(got.map(f64::to_bits), yellow.map(f64::to_bits));
    assert_eq!(parsed, native);
}

/// No override: the key is not written at all, and a file without it loads as `None`.
#[test]
fn material_table_without_a_body_color_override_omits_the_key_and_loads_as_none() {
    let text = write(&sample_file());
    assert!(!text.contains("body_color_override"));
    assert_eq!(read(&text).material.body_color_override, None);
}

/// The N-band color of a design (bands + path scale) is written next to the triple, round
/// trips bit for bit, and a file without the keys loads as `None` with no key written.
#[test]
fn material_table_body_color_bands_round_trip_next_to_the_triple() {
    let mut native = sample_file();
    let rows = vec![[460.0f64, 45.0, 0.25], [620.0, 45.0, 0.5]];
    native.material = native
        .material
        .with_body_color_override(Some([0.2, 0.4, 2.8]))
        .with_body_color_bands_override(Some(rows.clone()), Some(24.5));
    let text = write(&native);
    let compact: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    assert!(
        compact.contains("body_color_override=[0.2,0.4,2.8"),
        "{text}"
    );
    assert!(
        compact.contains("absorption_path_scale_override=24.5"),
        "{text}"
    );
    let parsed = read(&text);
    assert_eq!(parsed.material.body_color_bands_override, Some(rows));
    assert_eq!(parsed.material.absorption_path_scale_override, Some(24.5));
    assert_eq!(parsed, native);

    let plain = write(&sample_file());
    assert!(!plain.contains("body_color_bands_override"), "{plain}");
    assert!(!plain.contains("absorption_path_scale_override"), "{plain}");
    let old = read(&plain);
    assert_eq!(old.material.body_color_bands_override, None);
    assert_eq!(old.material.absorption_path_scale_override, None);
}

/// A custom snapshot's `absorption_bands_per_mm` sits next to `absorption_rgb`, round trips
/// with the identical `f32` bits, and loads as `None` when the key is absent.
#[test]
fn custom_snapshot_absorption_bands_round_trip_next_to_the_triple() {
    let mut native = sample_file();
    let rows = [[460.0_f32, 45.0, 0.2], [620.0, 45.0, 0.6]];
    let snapshot = trigonal_snapshot()
        .with_body_color(Some([0.2, 0.6, 1.8]))
        .with_absorption_bands(&rows);
    native.material = native.material.with_custom(Some(snapshot.clone()));
    let text = write(&native);
    assert!(text.contains("absorption_bands_per_mm"), "{text}");
    assert!(text.contains("absorption_rgb"), "{text}");
    let custom = read(&text)
        .material
        .custom
        .expect("custom snapshot loads back");
    assert_eq!(custom, snapshot);
    let got = custom.absorption_bands().expect("bands load back");
    assert_eq!(got.len(), 2);
    for (g, r) in got.iter().zip(rows) {
        assert_eq!(g.map(f32::to_bits), r.map(f32::to_bits));
    }

    // A triple-only snapshot loads with no bands and writes no key.
    let old =
        CustomMaterialSnapshot::new(1.62, 0.017, -0.021, None, "Trigonal", "UniaxialNegative")
            .with_body_color(Some([0.2, 0.6, 1.8]));
    native.material = native.material.with_custom(Some(old));
    let text = write(&native);
    assert!(!text.contains("absorption_bands_per_mm"), "{text}");
    let custom = read(&text)
        .material
        .custom
        .expect("custom snapshot loads back");
    assert_eq!(custom.absorption_bands(), None);
    assert!(custom.body_color().is_some());
}

/// A custom snapshot's per-ray rows (`[material.custom.absorption_ray_bands_per_mm]`) round
/// trip with the identical `f32` bits, with and without a beta ray. A snapshot without the
/// rows loads with none.
#[test]
fn custom_snapshot_per_ray_bands_round_trip_and_are_omitted_when_unset() {
    let o = [[460.0_f32, 45.0, 0.2], [620.0, 1500.5, 0.6]];
    let e = [[520.0_f32, 33.3, 0.0123]];
    let beta = [[580.0_f32, 41.7, 0.37]];
    for with_beta in [false, true] {
        let mut native = sample_file();
        let rays = RayBandsTable::from_rows(&o, &e, with_beta.then_some(beta.as_slice()));
        let snapshot = trigonal_snapshot().with_absorption_ray_bands(Some(rays));
        native.material = native.material.with_custom(Some(snapshot.clone()));
        let text = write(&native);
        assert!(text.contains("absorption_ray_bands_per_mm"), "{text}");
        let custom = read(&text)
            .material
            .custom
            .expect("custom snapshot loads back");
        assert_eq!(custom, snapshot);
        let back = custom
            .absorption_ray_bands_per_mm
            .expect("the per-ray rows load back");
        assert_eq!(
            back.o_rows()
                .iter()
                .map(|r| r.map(f32::to_bits))
                .collect::<Vec<_>>(),
            o.iter().map(|r| r.map(f32::to_bits)).collect::<Vec<_>>()
        );
        assert_eq!(back.e_rows(), e.to_vec());
        assert_eq!(back.beta_rows(), with_beta.then(|| beta.to_vec()));
    }

    let plain = write(&sample_file());
    assert!(!plain.contains("absorption_ray_bands_per_mm"), "{plain}");
    let old =
        CustomMaterialSnapshot::new(1.62, 0.017, -0.021, None, "Trigonal", "UniaxialNegative");
    let mut native = sample_file();
    native.material = native.material.with_custom(Some(old));
    let text = write(&native);
    assert!(!text.contains("absorption_ray_bands_per_mm"), "{text}");
    let custom = read(&text).material.custom.expect("snapshot loads back");
    assert_eq!(custom.absorption_ray_bands_per_mm, None);
}

/// A biaxial material's `biaxial_delta_beta_alpha` round trips through the document, and a
/// snapshot without it writes no such key.
#[test]
fn custom_snapshot_biaxial_delta_round_trips_and_is_omitted_when_unset() {
    let mut native = sample_file();
    let snapshot = CustomMaterialSnapshot::new(
        1.70,
        0.02,
        0.009,
        Some(3.35),
        "Orthorhombic",
        "BiaxialPositive",
    )
    .with_biaxial_delta(Some(0.004));
    native.material = native.material.with_custom(Some(snapshot.clone()));
    let text = write(&native);
    let compact: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    assert!(compact.contains("biaxial_delta_beta_alpha=0.004"), "{text}");
    let custom = read(&text)
        .material
        .custom
        .expect("custom snapshot loads back");
    assert_eq!(custom, snapshot);
    assert_eq!(custom.biaxial_delta_beta_alpha, Some(0.004));

    // Without the delta no key is written, and the file loads back with `None`.
    let old =
        CustomMaterialSnapshot::new(1.62, 0.017, -0.021, None, "Trigonal", "UniaxialNegative");
    native.material = native.material.with_custom(Some(old));
    let text = write(&native);
    assert!(!text.contains("biaxial_delta_beta_alpha"), "{text}");
    let custom = read(&text)
        .material
        .custom
        .expect("custom snapshot loads back");
    assert_eq!(custom.biaxial_delta_beta_alpha, None);
}

/// `sample_file()`'s text with `line` added as the first line of its `[material]` table.
fn sample_text_with_material_line(line: &str) -> String {
    let text = write(&sample_file());
    let marker = "[material]\n";
    assert!(text.contains(marker), "{text}");
    text.replacen(marker, &format!("{marker}{line}\n"), 1)
}

/// The British spelling `body_colour_override` must load the override, leave nothing in the
/// carry-over table, and be saved once under `body_color_override`.
#[test]
fn the_old_british_body_colour_key_loads_and_is_saved_under_the_new_spelling() {
    let old = sample_text_with_material_line("body_colour_override = [0.2, 0.4, 2.8]");
    let parsed = read(&old);
    let got = parsed.material.body_color_override.expect("override loads");
    assert_eq!(got.map(f64::to_bits), [0.2f64, 0.4, 2.8].map(f64::to_bits));
    assert!(
        parsed.material.unknown.is_empty(),
        "the old key must not linger in the carry-over table: {:?}",
        parsed.material.unknown
    );

    let saved = write(&parsed);
    assert_eq!(saved.matches("body_color_override").count(), 1, "{saved}");
    assert!(!saved.contains("body_colour"), "{saved}");
    // The re-saved text is exactly what a build writes for the same value.
    let mut fresh = sample_file();
    fresh.material = fresh
        .material
        .with_body_color_override(Some([0.2, 0.4, 2.8]));
    assert_eq!(saved, write(&fresh));
}

/// A file can hold both spellings. It must still open (a plain serde alias would refuse
/// it), the new key wins, and the old one is dropped on the next save.
#[test]
fn a_file_with_both_body_colour_spellings_loads_with_the_new_one_winning() {
    let both = sample_text_with_material_line(
        "body_colour_override = [9.0, 9.0, 9.0]\nbody_color_override = [0.2, 0.4, 2.8]",
    );
    let parsed = read(&both);
    assert_eq!(parsed.material.body_color_override, Some([0.2, 0.4, 2.8]));
    assert!(parsed.material.unknown.is_empty());
    let saved = write(&parsed);
    assert_eq!(saved.matches("body_color_override").count(), 1, "{saved}");
    assert!(!saved.contains("body_colour"), "{saved}");
}

/// An old-spelling key that is not a color triple is not applied and not lost: it is
/// carried over untouched like any other key this build cannot read.
#[test]
fn a_malformed_old_body_colour_key_is_carried_over_untouched() {
    let odd = sample_text_with_material_line("body_colour_override = \"amber\"");
    let parsed = read(&odd);
    assert_eq!(parsed.material.body_color_override, None);
    assert_eq!(
        parsed
            .material
            .unknown
            .get("body_colour_override")
            .and_then(toml::Value::as_str),
        Some("amber")
    );
    let saved = write(&parsed);
    assert!(
        saved.contains("body_colour_override = \"amber\""),
        "{saved}"
    );
}

// --- `DesignFile::history` round-trips through TOML text ---

/// A [`HistoryTable`] attached via [`DesignFile::with_history`] must survive a
/// serialize/parse round trip untouched.
#[test]
fn history_table_round_trips_through_toml_text() {
    let native = sample_file().with_history(HistoryTable::new(vec![
        "Set material to Diamond".to_string(),
        "Remove tier C1".to_string(),
    ]));
    let parsed = read(&write(&native));
    assert_eq!(
        parsed.history.map(|h| h.entries),
        Some(vec![
            "Set material to Diamond".to_string(),
            "Remove tier C1".to_string(),
        ])
    );
}

/// An empty history must not grow a `[history]` table at all.
#[test]
fn an_empty_history_table_is_not_attached_at_all() {
    let native = sample_file().with_history(HistoryTable::new(Vec::new()));
    assert!(native.history.is_none());
}

// --- Every `NativeMeetConstraint` variant round-trips through TOML text with
// exact `f64` equality ---

/// Every [`NativeMeetConstraint`] variant must survive a serialize/parse round trip
/// as an EXACT `f64`, not just approximately equal.
///
/// In particular [`NativeMeetConstraint::ScaleReference`]'s `mast`, TOML's only
/// lossy-prone field here, must come back bit-for-bit identical, and
/// [`NativeMeetConstraint::MeetNamed`]'s name list must come back in the same order
/// with no name altered.
#[test]
fn every_native_meet_constraint_variant_round_trips_through_toml_text_exactly() {
    let mast = 0.123_456_789_012_345;
    let native = DesignFile::new(
        PreformTable::new(NativePreformShape::Block, 1.0, 1.0, 2.0),
        MaterialTable::new(Some("Diamond".to_string()), None, Some(1.62)),
        schedule(),
        Some(6.5),
        vec![
            tier("Existing", NativeMeetConstraint::MeetExisting),
            tier(
                "Named",
                NativeMeetConstraint::MeetNamed {
                    names: vec!["Crown Main".to_string(), "Star".to_string()],
                },
            ),
            tier("Scaled", NativeMeetConstraint::ScaleReference { mast }),
        ],
    );
    let parsed = read(&write(&native));

    assert_eq!(
        parsed.tiers[0].constraint,
        NativeMeetConstraint::MeetExisting
    );
    assert_eq!(
        parsed.tiers[1].constraint,
        NativeMeetConstraint::MeetNamed {
            names: vec!["Crown Main".to_string(), "Star".to_string()],
        }
    );
    match &parsed.tiers[2].constraint {
        NativeMeetConstraint::ScaleReference { mast: parsed_mast } => {
            assert_eq!(
                parsed_mast.to_bits(),
                mast.to_bits(),
                "mast must survive the round trip bit-for-bit, got {parsed_mast} vs {mast}"
            );
        }
        other => panic!("expected ScaleReference, got {other:?}"),
    }
    // The whole struct, not just the constraint field -- confirms nothing else on
    // the tier was disturbed by exercising every variant in one document.
    assert_eq!(native, parsed);
}

// --- Stable tier ids and authoring-level tier targets ---

/// A [`TierTable::tier_id`] attached via [`TierTable::with_tier_id`] must survive
/// a serialize/parse round trip untouched.
#[test]
fn tier_id_round_trips_through_toml_text() {
    let mut native = sample_file();
    native.tiers = vec![
        tier("A", NativeMeetConstraint::MeetExisting).with_tier_id(Some(0)),
        tier("B", NativeMeetConstraint::MeetExisting).with_tier_id(Some(1)),
    ];
    let parsed = read(&write(&native));
    assert_eq!(parsed.tiers[0].tier_id, Some(0));
    assert_eq!(parsed.tiers[1].tier_id, Some(1));
}

/// A file with no `tier_id` keys must still parse, with every tier's `tier_id` reading back
/// as `None`. Assigning ids on load is the loader's job (`pleochroma-cut-core::native`); this
/// crate only guarantees that such a file is not rejected and gets no invented id.
#[test]
fn a_fixture_without_tier_ids_still_parses_with_no_ids() {
    let extra = "\n[[tiers]]\nname = \"T2\"\n\
                 constraint = { kind = \"scale_reference\", mast = 0.5 }\n\
                 angle_deg = 0.0\nindices = []\n";
    let parsed = read(&hand_written(1, BLOCK_PREFORM, extra));
    assert_eq!(parsed.tiers.len(), 2);
    assert_eq!(parsed.tiers[0].tier_id, None);
    assert_eq!(parsed.tiers[1].tier_id, None);
    // The round trip must not silently invent one either.
    let reparsed = read(&write(&parsed));
    assert_eq!(reparsed.tiers[0].tier_id, None);
}

/// A [`NativeTierTarget`] attached via [`TierTable::with_target`] must survive a
/// serialize/parse round trip untouched, for all three variants.
#[test]
fn tier_target_round_trips_through_toml_text() {
    let mut native = sample_file();
    native.tiers = vec![
        tier("Pavilion Main", NativeMeetConstraint::MeetExisting)
            .with_target(Some(NativeTierTarget::DepthMm { mm: 3.20 })),
        tier("Girdle", NativeMeetConstraint::MeetExisting)
            .with_target(Some(NativeTierTarget::GirdleThicknessMm { mm: 0.25 })),
        tier("Table", NativeMeetConstraint::MeetExisting)
            .with_target(Some(NativeTierTarget::TableWidthMm { mm: 4.10 })),
    ];
    let parsed = read(&write(&native));
    assert_eq!(
        parsed.tiers[0].target,
        Some(NativeTierTarget::DepthMm { mm: 3.20 })
    );
    assert_eq!(
        parsed.tiers[1].target,
        Some(NativeTierTarget::GirdleThicknessMm { mm: 0.25 })
    );
    assert_eq!(
        parsed.tiers[2].target,
        Some(NativeTierTarget::TableWidthMm { mm: 4.10 })
    );
}

/// The three kinds that need version 6 survive a serialize/parse round trip untouched.
#[test]
fn share_and_center_point_targets_round_trip_through_toml_text() {
    let mut native = sample_file();
    native.tiers = vec![
        tier("Girdle", NativeMeetConstraint::MeetExisting)
            .with_target(Some(NativeTierTarget::GirdleThicknessRatio { ratio: 0.02 })),
        tier("Table", NativeMeetConstraint::MeetExisting)
            .with_target(Some(NativeTierTarget::TableWidthRatio { ratio: 0.55 })),
        tier("Pavilion Main", NativeMeetConstraint::MeetExisting)
            .with_target(Some(NativeTierTarget::CenterPoint)),
    ];
    native.version = native.needed_version();
    let text = write(&native);
    assert!(text.contains("version = 6"), "{text}");
    let parsed = read(&text);
    assert_eq!(
        parsed.tiers[0].target,
        Some(NativeTierTarget::GirdleThicknessRatio { ratio: 0.02 })
    );
    assert_eq!(
        parsed.tiers[1].target,
        Some(NativeTierTarget::TableWidthRatio { ratio: 0.55 })
    );
    assert_eq!(parsed.tiers[2].target, Some(NativeTierTarget::CenterPoint));
}

// --- Meet picks ---

/// A [`TierTable::meet_pick`] survives a serialize/parse round trip, is written as one
/// `[[tiers.meet_pick]]` table per facet, and an older file
/// without the key reads as an empty pick.
#[test]
fn meet_pick_round_trips_through_toml_text() {
    let mut native = sample_file();
    native.tiers = vec![
        tier("P3", NativeMeetConstraint::MeetExisting)
            .with_tier_id(Some(3))
            .with_meet_pick(vec![
                MeetPickFacetTable::new(4, 12.0),
                MeetPickFacetTable::new(5, 18.0),
                MeetPickFacetTable::new(2, 12.0),
            ]),
        tier("P4", NativeMeetConstraint::MeetExisting).with_tier_id(Some(4)),
    ];
    native.version = native.needed_version();
    let text = write(&native);
    assert!(text.contains("tier = 4"), "{text}");
    assert_eq!(text.matches("[[tiers.meet_pick]]").count(), 3, "{text}");
    let parsed = read(&text);
    assert_eq!(parsed, native);
    assert_eq!(
        parsed.tiers[0].meet_pick,
        vec![
            MeetPickFacetTable::new(4, 12.0),
            MeetPickFacetTable::new(5, 18.0),
            MeetPickFacetTable::new(2, 12.0),
        ]
    );
    assert_eq!(parsed.tiers[1].meet_pick, [] as [MeetPickFacetTable; 0]);
    assert_eq!(write(&parsed), text);

    // A file written before the key existed reads as no pick.
    let old = read(&hand_written(4, BLOCK_PREFORM, ""));
    assert_eq!(old.tiers[0].meet_pick, [] as [MeetPickFacetTable; 0]);
}

/// A design without a pick serializes exactly as it did before the key existed.
#[test]
fn a_file_without_a_pick_serializes_without_the_key() {
    let text = write(&sample_file());
    assert!(!text.contains("meet_pick"));
    assert!(text.starts_with("format = \"pleochroma-design\"\nversion = 1\n"));
    assert_eq!(write(&read(&text)), text);
}

/// The SHA-256 helper the attachments use gives the known digest of the empty input
/// and of `abc` (lowercase hex).
#[test]
fn sha256_hex_matches_the_known_digests() {
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

// --- `[material.custom.gem_data]` ---

/// A design on a custom material that carries `gem_data`.
fn gem_file(table: Option<CustomGemDataTable>) -> DesignFile {
    let snapshot =
        CustomMaterialSnapshot::new(1.62, 0.017, -0.021, None, "Trigonal", "UniaxialNegative")
            .with_gem_data(table);
    let mut native = sample_file();
    native.material = native.material.with_custom(Some(snapshot));
    native
}

fn full_gem_table() -> CustomGemDataTable {
    CustomGemDataTable {
        mohs: Some([7.5, 8.0]),
        toughness: Some(["good".to_owned(), "good".to_owned()]),
        cleavage: Some("Imperfect basal".to_owned()),
        fracture: Some("Conchoidal".to_owned()),
        care: Some("Avoid sudden temperature changes while dopping.".to_owned()),
        source: Some("My notes, 2026".to_owned()),
        unknown: toml::Table::new(),
    }
}

/// T-C1: the gem data round trips as a `[material.custom.gem_data]` sub-table.
#[test]
fn custom_snapshot_gem_data_round_trips_as_a_sub_table() {
    let native = gem_file(Some(full_gem_table()));
    let text = write(&native);
    assert!(text.contains("[material.custom.gem_data]"), "{text}");
    let custom = read(&text).material.custom.expect("snapshot loads back");
    assert_eq!(custom.gem_data, Some(full_gem_table()));
    assert!(custom.unknown.is_empty(), "{:?}", custom.unknown);
    assert_eq!(
        custom
            .gem_data
            .as_ref()
            .and_then(CustomGemDataTable::mohs_range),
        Some((7.5, 8.0))
    );
    assert_eq!(
        custom
            .gem_data
            .as_ref()
            .and_then(CustomGemDataTable::toughness_ranks),
        Some((3, 3))
    );
    assert_eq!(
        custom.gem_data.expect("table").load_notes(),
        [] as [String; 0]
    );
}

/// T-C2: without gem data no key is written, the file equals the bytes of a build that has no
/// such field, and the key is absent on load.
#[test]
fn custom_snapshot_without_gem_data_writes_no_key() {
    let with_none = write(&gem_file(None));
    assert!(!with_none.contains("gem_data"), "{with_none}");
    let empty = write(&gem_file(Some(CustomGemDataTable::default())));
    assert_eq!(with_none, empty, "an empty table is not written");
    let custom = read(&with_none).material.custom.expect("snapshot");
    assert_eq!(custom.gem_data, None);
}

/// `text` with its `[material.custom.gem_data]` table edited by `edit`.
fn with_edited_gem_table(text: &str, edit: impl FnOnce(&mut toml::Table)) -> String {
    let mut doc: toml::Table = toml::from_str(text).expect("valid toml");
    let gem = doc
        .get_mut("material")
        .and_then(toml::Value::as_table_mut)
        .and_then(|m| m.get_mut("custom"))
        .and_then(toml::Value::as_table_mut)
        .and_then(|c| c.get_mut("gem_data"))
        .and_then(toml::Value::as_table_mut)
        .expect("[material.custom.gem_data]");
    edit(gem);
    toml::to_string(&doc).expect("serializes")
}

/// T-C2: a build that does not know the table keeps it through `unknown` and writes it back.
#[test]
fn gem_data_table_survives_an_older_build_through_unknown() {
    let text = write(&gem_file(Some(full_gem_table())));
    let mut doc: toml::Table = toml::from_str(&text).expect("valid toml");
    let custom = doc
        .get_mut("material")
        .and_then(toml::Value::as_table_mut)
        .and_then(|m| m.get_mut("custom"))
        .and_then(toml::Value::as_table_mut)
        .expect("[material.custom]");
    // An older build has no `gem_data` field, so it reads the table as an unknown entry and
    // writes the same entry back. A key this build does not know stands in for that entry.
    let table = custom.remove("gem_data").expect("gem_data present");
    custom.insert("future_gem_data".to_owned(), table.clone());
    let reread = read(&toml::to_string(&doc).expect("serializes"));
    let kept = reread
        .material
        .custom
        .as_ref()
        .expect("snapshot")
        .unknown
        .get("future_gem_data")
        .cloned();
    assert_eq!(kept, Some(table));
    let saved = write(&reread);
    assert!(saved.contains("future_gem_data"), "{saved}");
}

/// T-C3: an unknown toughness word or Mohs 12 loads as not recorded, with a note, and never
/// fails the file.
#[test]
fn gem_data_with_unknown_toughness_or_out_of_range_mohs_reads_as_not_recorded() {
    let base = write(&gem_file(Some(full_gem_table())));
    let text = with_edited_gem_table(&base, |gem| {
        gem.insert(
            "mohs".to_owned(),
            toml::Value::Array(vec![7.5.into(), 12.0.into()]),
        );
        gem.insert(
            "toughness".to_owned(),
            toml::Value::Array(vec!["good".into(), "splendid".into()]),
        );
    });
    let table = read(&text)
        .material
        .custom
        .and_then(|c| c.gem_data)
        .expect("table loads");
    assert_eq!(table.mohs_range(), None);
    assert_eq!(table.toughness_ranks(), None);
    assert_eq!(table.cleavage.as_deref(), Some("Imperfect basal"));
    assert_eq!(table.load_notes().len(), 2, "{:?}", table.load_notes());
}

/// T-C3: the toughness words are read without case, and a value of the wrong type is dropped.
#[test]
fn gem_data_words_are_case_insensitive_and_wrong_types_are_dropped() {
    assert_eq!(gem_toughness_rank("Very poor"), Some(0));
    assert_eq!(gem_toughness_rank(" EXCEPTIONAL "), Some(5));
    assert_eq!(gem_toughness_rank("tough"), None);
    let base = write(&gem_file(Some(full_gem_table())));
    let text = with_edited_gem_table(&base, |gem| {
        gem.insert("mohs".to_owned(), "hard".into());
    });
    let table = read(&text)
        .material
        .custom
        .and_then(|c| c.gem_data)
        .expect("table loads");
    assert_eq!(table.mohs, None);
    assert_eq!(table.cleavage.as_deref(), Some("Imperfect basal"));
}

mod color_variant;
mod default_orientation;
#[cfg(test)]
mod pattern;
