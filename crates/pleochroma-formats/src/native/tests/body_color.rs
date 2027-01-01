//! The body color of a design and of a custom snapshot in the text of a design file, and the
//! legacy British-spelled key of the body color override.

use super::*;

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

/// The old British spelling of the body color key must load the override, leave nothing in
/// the carry-over table, and be saved once under `body_color_override`.
#[test]
fn the_old_british_spelling_of_the_body_color_key_loads_and_is_saved_under_the_new_spelling() {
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
fn a_file_with_both_spellings_of_the_body_color_key_loads_with_the_new_one_winning() {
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
fn a_malformed_old_spelling_of_the_body_color_key_is_carried_over_untouched() {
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
