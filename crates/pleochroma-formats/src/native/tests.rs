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
        gear_index_offset: 0.0,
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

/// A `color_recipe` value of another shape than this build's table (a newer build's) reads as
/// no recipe and is written back as read; fails when the reader drops the value or the writer
/// does not emit it.
#[test]
fn color_recipe_of_a_newer_build_is_written_back_as_read() {
    let parsed = read(&with_custom_table("color_recipe = \"newer\"\n"));
    let custom = parsed.material.custom.as_ref().expect("snapshot");
    assert_eq!(custom.color_recipe, None);
    assert_eq!(
        custom
            .unknown
            .get("color_recipe")
            .and_then(toml::Value::as_str),
        Some("newer")
    );
    let saved = write(&parsed);
    assert!(saved.contains("color_recipe = \"newer\""), "{saved}");
    assert_eq!(read(&saved), parsed);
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

mod body_color;
mod color_variant;
mod default_orientation;
mod f32_bits;
mod gem_data;
#[cfg(test)]
mod pattern;
mod tiers;

use gem_data::{full_gem_table, gem_file, with_edited_gem_table};
