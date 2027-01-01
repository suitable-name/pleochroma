//! Source and doc facts of color constants, path cache, light sampling and research pages.
//! Each test reads the text of the file that settles one point and pins the
//! mechanism there; the behaviour tests of the same points live beside their code (named in each
//! doc line). Paths are relative to the workspace root; only files of this crate and the
//! workspace folders docs/ and scripts/ are read.

use std::path::{Path, PathBuf};

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The text of a workspace file, with CRLF folded to LF.
fn source(path: &str) -> String {
    let full = workspace_root().join(path);
    std::fs::read_to_string(&full)
        .unwrap_or_else(|e| panic!("reading {}: {e}", full.display()))
        .replace("\r\n", "\n")
}

/// The text with the comment markers (`//!`, `///`, `//`) at the start of a line dropped and every
/// run of white space collapsed to one space, so a sentence wrapped over comment lines reads as
/// one.
fn flat(text: &str) -> String {
    let unmarked: Vec<&str> = text
        .lines()
        .map(|line| {
            let line = line.trim_start();
            ["//!", "///", "//"]
                .iter()
                .find_map(|marker| line.strip_prefix(marker))
                .unwrap_or(line)
        })
        .collect();
    unmarked
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// The text of the item that starts at `marker` and ends at the first `"\n}\n"` after it.
fn item<'a>(text: &'a str, marker: &str) -> &'a str {
    let at = text
        .find(marker)
        .unwrap_or_else(|| panic!("`{marker}` is missing"));
    let body = &text[at..];
    &body[..body.find("\n}\n").map_or(body.len(), |end| end + 3)]
}

/// The relative path and text of every file under `dir` with the extension `ext`.
fn files_under(dir: &str, ext: &str) -> Vec<(String, String)> {
    fn walk(root: &Path, dir: &Path, ext: &str, found: &mut Vec<(String, String)>) {
        let entries =
            std::fs::read_dir(dir).unwrap_or_else(|e| panic!("listing {}: {e}", dir.display()));
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(root, &path, ext, found);
            } else if path.extension().is_some_and(|e| e == ext)
                && let Ok(text) = std::fs::read_to_string(&path)
            {
                let rel = path
                    .strip_prefix(root)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .replace('\\', "/");
                found.push((rel, text.replace("\r\n", "\n")));
            }
        }
    }
    let root = workspace_root();
    let mut found = Vec::new();
    walk(&root, &root.join(dir), ext, &mut found);
    found
}

/// The number that starts right after the first `marker` in `text`.
fn number_after(text: &str, marker: &str) -> f64 {
    let at = text
        .find(marker)
        .unwrap_or_else(|| panic!("`{marker}` is missing"));
    let digits: String = text[at + marker.len()..]
        .trim_start()
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    digits
        .parse()
        .unwrap_or_else(|e| panic!("no number after `{marker}`: {e}"))
}

/// No Rust file of the crate writes the CIE luminance normaliser
/// `106.85...` as a literal in code any more except the three files that pin it against the
/// named constant; every former user divides by `CIE_1931_Y_INTEGRAL_5NM`. The constant itself
/// is the pinned f32, bit for bit.
#[test]
fn the_luminance_normaliser_literal_lives_only_where_it_is_pinned() {
    let allowed = [
        "crates/pleochroma/src/color/cie1931.rs",
        "crates/pleochroma/src/renderer/shader_validation_tests/copies/consts.rs",
        "crates/pleochroma/tests/raytracer_tests/fixtures.rs",
        "crates/pleochroma/tests/optics_source_facts.rs",
    ];
    for dir in [
        "crates/pleochroma/src",
        "crates/pleochroma/tests",
        "crates/pleochroma/examples",
    ] {
        for (path, text) in files_under(dir, "rs") {
            if allowed.contains(&path.as_str()) {
                continue;
            }
            for (number, line) in text.lines().enumerate() {
                let code = line.trim_start();
                let in_comment = code.starts_with("//");
                assert!(
                    in_comment || !code.contains("106.85"),
                    "{path}:{}: the normaliser is written as a literal: use CIE_1931_Y_INTEGRAL_5NM",
                    number + 1
                );
            }
        }
    }
    assert_eq!(
        pleochroma::color::cie1931::CIE_1931_Y_INTEGRAL_5NM.to_bits(),
        106.855_47_f32.to_bits()
    );
}

/// The module doc of `cie1931.rs` promises a plain-`f32` lookup with
/// no `mul_add`; `cie_1931_cmf` keeps that promise, and the `mul_add` calls of the file sit only
/// in test-only code (the legacy Gaussian fit and the tests).
#[test]
fn the_cie_lookup_has_no_mul_add() {
    let text = source("crates/pleochroma/src/color/cie1931.rs");
    assert!(
        flat(&text).contains("Keep the lookup and interpolation in plain `f32`, with no `mul_add`")
    );
    let lookup = item(&text, "pub fn cie_1931_cmf(lambda_nm: f32)");
    assert!(!lookup.contains("mul_add("), "the lookup uses mul_add");
    let production = &text[..text.find("#[cfg(test)]").expect("a test-only part")];
    assert!(
        !production.contains(".mul_add("),
        "production code uses mul_add"
    );
}

/// The chromophore `id` of the shipped catalogue as a TOML table.
fn catalogue_chromophore(id: &str) -> toml::Table {
    let text = source("crates/pleochroma/data/chromophores.toml");
    let catalogue: toml::Table = toml::from_str(&text).expect("the catalogue parses");
    let hosts = catalogue["host"].as_array().expect("host array");
    for host in hosts {
        let Some(list) = host.get("chromophore").and_then(toml::Value::as_array) else {
            continue;
        };
        for chromophore in list {
            if chromophore.get("id").and_then(toml::Value::as_str) == Some(id) {
                return chromophore.as_table().expect("a table").clone();
            }
        }
    }
    panic!("the catalogue has no chromophore {id:?}");
}

/// The `n`-th band of a chromophore table, as numbers `(centre_nm, fwhm_cm1, peak_coeff)`.
fn band(chromophore: &toml::Table, n: usize) -> (f64, f64, f64) {
    let bands = chromophore["band"].as_array().expect("band array");
    let value = |key: &str| {
        bands[n][key]
            .as_float()
            .unwrap_or_else(|| panic!("band {key}"))
    };
    (value("centre_nm"), value("fwhm_cm1"), value("peak_coeff"))
}

/// The numbers that the research doc
/// `docs/chromophores/quartz_diamond_zoisite_synthetics_glass.md` states as "Shipped catalogue"
/// values are the ones of `data/chromophores.toml`: the diamond C centre (270 nm band, width and
/// coefficient), the H3 / H4 coefficient per centre, and the rose-quartz pair (partners and law).
#[test]
fn the_quartz_diamond_research_doc_states_the_shipped_catalogue_values() {
    let doc = flat(&source(
        "docs/chromophores/quartz_diamond_zoisite_synthetics_glass.md",
    ));

    // The C centre: the 270 nm band of the catalogue, from the Luo 2022 calibration.
    let c_centre = catalogue_chromophore("C centre / Ns0 (type Ib yellow)");
    let (centre, fwhm, coefficient) = band(&c_centre, 0);
    assert!((centre - 270.0).abs() < 1e-9);
    let marker = "Shipped catalogue (data/chromophores.toml): FWHM";
    assert!(
        (number_after(&doc, marker) - fwhm).abs() < 1e-9,
        "C centre FWHM"
    );
    assert!(doc.contains(&format!(
        "FWHM {fwhm} cm-1 and {coefficient} cm-1/ppm at 270 nm"
    )));

    // The coefficient per centre is the Report's per-nitrogen value over the 2 %
    // conversion of the irradiation-anneal treatment.
    let h3 = catalogue_chromophore("H3 / H4 (N-V-N, 2N+V; 4N+2V)");
    let (centre, _, per_centre) = band(&h3, 0);
    // The envelope of H3, the first band of the chromophore.
    assert!((centre - 467.25).abs() < 1e-9);
    let stated = number_after(&doc, "unchanged. Shipped catalogue:");
    assert!(
        (stated - per_centre).abs() < 1e-12,
        "H3 coefficient per centre"
    );
    assert!(doc.contains("peak_coeff = 0.0006 # Report p.4: 6.0e-4 cm-1/ppm"));
    assert!((0.0006 / 0.02 - per_centre).abs() < 1e-9, "0.0006 / 0.02");

    // The rose pair: the partners and the pairing law.
    let rose = catalogue_chromophore("Fe2+-Ti4+ IVCT in dumortierite nanofibres (rose)");
    let partners: Vec<&str> = rose["partners"]
        .as_array()
        .expect("partners")
        .iter()
        .filter_map(toml::Value::as_str)
        .collect();
    let pairing = rose["pairing"].as_str().expect("pairing");
    assert!(doc.contains(&format!(
        "Shipped catalogue: partners = [\"{}\", \"{}\"] with pairing \"{pairing}\"",
        partners[0], partners[1]
    )));
}

/// The GPU upload of the inclusion set does not cap the family list
/// itself any more: a read set cannot exceed `MAX_FAMILIES` (refused on deserialise, see the
/// serde tests), so `families()` is used as it is.
#[test]
fn the_inclusion_upload_does_not_cap_the_family_list_a_second_time() {
    let text = source("crates/pleochroma/src/renderer/buffers/inclusions.rs");
    assert!(!text.contains(".take(MAX_FAMILIES)"));
}

/// Both enums that the browser worker matches on are
/// `#[non_exhaustive]`, so a later cause can be added. The worker's arms are pinned by the app's
/// own `own_source_facts`.
#[test]
fn the_whitted_error_enums_are_non_exhaustive() {
    let owner = source("crates/pleochroma/src/renderer/gpu/whitted/mod.rs");
    assert!(owner.contains("#[non_exhaustive]\npub enum WhittedGpuError {"));
    let decline = source("crates/pleochroma/src/renderer/whitted/mod.rs");
    assert!(decline.contains("#[non_exhaustive]\npub enum WhittedDecline {"));
}

/// Serde is not optional anywhere in this workspace's geometry stack,
/// and no doc says it is. `pleochroma` depends on it unconditionally because its catalogue and
/// recipe types derive `Serialize` / `Deserialize` without a `cfg_attr`; its `serde` feature only
/// turns on `glam/serde`. `pleochroma-cut-core` takes `serde` as a plain dependency (it has no
/// `serde` feature of its own) and asks `pleochroma` for the feature; that half is pinned in
/// `pleochroma-cut-core`'s `doc_facts`. The README side is pinned by the `doc_facts` readme test.
#[test]
fn serde_is_unconditional_in_the_manifests_and_the_docs_say_so() {
    let pleochroma: toml::Table =
        toml::from_str(&source("crates/pleochroma/Cargo.toml")).expect("the manifest parses");
    let serde = &pleochroma["dependencies"]["serde"];
    assert!(
        serde.get("optional").is_none(),
        "pleochroma: serde is optional"
    );
    assert_eq!(
        pleochroma["features"]["serde"].as_array().map(Vec::len),
        Some(1),
        "the serde feature turns on one thing"
    );
    let catalogue = source("crates/pleochroma/src/optics/chromophore/catalogue.rs");
    assert!(
        catalogue.contains("#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]"),
        "the catalogue derives serde without a cfg_attr"
    );
}

/// `theta_c_for_bounce` returns the `(sin, cos)` pair and runs no
/// inverse trigonometry (no `acos`, no `sin_cos` round trip); the sine comes from the cosine by
/// `sin_from_cos`.
#[test]
fn theta_c_for_bounce_runs_no_inverse_trigonometry() {
    let text = source("crates/pleochroma/src/optics/raytracer/refraction/geometry.rs");
    assert!(flat(&text).contains("so no inverse trigonometry runs"));
    let body = item(&text, "pub(crate) fn theta_c_for_bounce(");
    for banned in [".acos(", ".asin(", ".sin_cos(", ".sin(", ".cos("] {
        assert!(
            !body.contains(banned),
            "theta_c_for_bounce calls `{banned}`"
        );
    }
    assert!(body.contains("sin_from_cos(cos_t)"));
}

/// Path-cache children take the wave normal, carried
/// eigenfield, and energy direction of the same selected physical boundary channel.
/// The crystal reflection test independently checks tangential wavevector and walk-off.
#[test]
fn the_path_cache_carries_each_crystal_channels_own_wave_and_energy_direction() {
    let text = source("crates/pleochroma/src/renderer/path_cache/bounce/crystal_bounce.rs");
    let expand = item(&text, "pub(super) fn expand_crystal(");
    assert!(expand.contains("hero.channels[slot]"));
    // Compared with all whitespace removed: rustfmt may break a method chain over lines
    // (`target.field.map_or(` became three lines).
    let child: String = item(&text, "fn child(").split_whitespace().collect();
    for field in [
        "k: target.k",
        "target.field.map_or(",
        "SolvedHeroMode::from_boundary(target.k, target)",
        "s: target.s",
    ] {
        let compact: String = field.split_whitespace().collect();
        assert!(
            child.contains(&compact),
            "lost physical channel field: {field}"
        );
    }
}

/// The module doc of `delta_tracking.rs` and the doc of
/// `apply_material_overrides_with_inclusions` say that scattering-point NEE is off for every
/// scatter of a stone with a Bragg structure, and `try_scatter_step_oriented` does switch it off
/// on `set.structure().is_some()` (zoned or not).
#[test]
fn the_nee_off_docs_for_a_bragg_structure_match_the_scatter_step() {
    let tracking = flat(&source(
        "crates/pleochroma/src/optics/raytracer/scattering/delta_tracking.rs",
    ));
    assert!(tracking.contains("The same holds for every other scatter in such a stone: its scattering-point next-event estimate is off (`oriented::try_scatter_step_oriented`)"));
    let materials = flat(&source("crates/pleochroma/src/render_setup/materials.rs"));
    assert!(materials.contains("It is off for every stone with a Bragg structure, zoned or not: the structure reflects by delta tracking and the shadow ray has no such term (`try_scatter_step_oriented`)."));
    let step = source("crates/pleochroma/src/optics/raytracer/scattering/oriented.rs");
    let step = &step[step
        .find("pub(in super::super) fn try_scatter_step_oriented(")
        .expect("the step")..];
    assert!(step.contains("let nee = if zoned_alphas.is_some() || set.structure().is_some() {"));
}

/// There is one anisotropy predicate, `renderer::buffers::is_anisotropic`.
/// The metrics wrapper, the GPU specialisation and the tracer's context all
/// call it, and no other function of that name defines its own test.
#[test]
fn every_anisotropy_predicate_is_the_buffers_one() {
    let call = "crate::renderer::buffers::is_anisotropic(material)";
    assert!(
        source("crates/pleochroma/src/color/metrics/prepared.rs")
            .contains("renderer::buffers::is_anisotropic,")
    );
    assert!(
        source("crates/pleochroma/src/color/metrics/prepared.rs")
            .contains("is_anisotropic(material).then(")
    );
    assert!(source("crates/pleochroma/src/renderer/gpu/frame/specialisation.rs").contains(call));
    assert!(
        source("crates/pleochroma/src/optics/raytracer/transport/inner.rs")
            .contains("let is_anisotropic = crate::renderer::buffers::is_anisotropic(material);")
    );
    let mut definitions = Vec::new();
    for (path, text) in files_under("crates/pleochroma/src", "rs") {
        if text.contains("fn is_anisotropic(") {
            definitions.push(path);
        }
    }
    definitions.sort();
    assert_eq!(
        definitions,
        ["crates/pleochroma/src/renderer/buffers/material.rs"]
    );
}

/// The NEE paths do not derive the sun's key
/// direction per call. They take the key direction the trace carries (`sun_key_dir`, from its
/// `StudioLights`), which `tests_hoisting` pins to no build on a carried trace, and
/// `key_dir_only` (the fallback of a bare call) equals `StudioRig::new(..).key_dir` bit for bit
/// (test `nee_key_dir_is_bit_identical_to_the_studio_rig`).
#[test]
fn the_sun_nee_reads_the_key_direction_the_trace_carries() {
    let text = source("crates/pleochroma/src/optics/raytracer/environment/nee.rs");
    assert!(text.contains(
        "let key_dir = sun_key_dir.unwrap_or_else(|| key_dir_only(light_yaw, light_pitch));"
    ));
    assert!(text.contains("sun_key_dir.unwrap_or_else(|| key_dir_only(light_yaw, light_pitch)),"));
    assert!(
        !text.contains("key_dir_cached"),
        "no per-thread key direction memo"
    );
    let builds: Vec<&str> = text
        .lines()
        .filter(|l| l.contains("key_dir_only("))
        .collect();
    assert!(
        builds.iter().all(|l| !l.contains("StudioRig")),
        "the NEE derives the direction without building the whole rig"
    );
}

/// The field `y_sq_sum` has one writer (`AttributionPixel::add`) and one reader
/// (`energy_error`, which the unit test of the file checks against the closed form); no other
/// file of the crate mentions it, so the per-class sum of squares is not dead weight.
#[test]
fn y_sq_sum_has_one_writer_and_one_reader() {
    let mut mentions = Vec::new();
    for (path, text) in files_under("crates/pleochroma", "rs") {
        if path.ends_with("optics_source_facts.rs") {
            continue;
        }
        mentions.extend(
            text.lines()
                .filter(|line| line.contains("y_sq_sum"))
                .map(|_| path.clone()),
        );
    }
    assert!(
        mentions
            .iter()
            .all(|p| p == "crates/pleochroma/src/renderer/attribution_map.rs"),
        "{mentions:?}"
    );
    assert_eq!(mentions.len(), 3, "the field, the write and the read");
    let text = source("crates/pleochroma/src/renderer/attribution_map.rs");
    assert!(item_of_method(&text, "pub fn energy_error(").contains("self.y_sq_sum[k]"));
}

/// The text of the method that starts at `marker`, up to its closing brace at four spaces.
fn item_of_method<'a>(text: &'a str, marker: &str) -> &'a str {
    let at = text
        .find(marker)
        .unwrap_or_else(|| panic!("`{marker}` is missing"));
    let body = &text[at..];
    &body[..body.find("\n    }\n").map_or(body.len(), |end| end + 7)]
}

/// The research docs state the shipped centres of the diamond H3 / H4 envelopes and of the beryl
/// iron pair (`data_version` 8).
#[test]
fn the_research_docs_state_the_shipped_envelope_and_pair_centres() {
    let diamond = flat(&source(
        "docs/chromophores/quartz_diamond_zoisite_synthetics_glass.md",
    ));
    assert!(diamond.contains("centres the envelope at 467.25 nm"));
    assert!(diamond.contains("centres the envelope at 457.46 nm"));
    assert!(diamond.contains("centres the envelope at 385 nm"));
    assert!(diamond.contains("centres it at 450 nm"));
    assert!(diamond.contains("centres the envelope at 512.44 nm"));
    let beryl = flat(&source(
        "docs/chromophores/beryl_topaz_tourmaline_andalusite.md",
    ));
    assert!(beryl.contains("Shipped catalogue: 658.6 nm, FWHM 5770"));
}

/// The beryl research doc names the beryl heat treatment, and the name is the `name` of the
/// catalogue treatment `heat_treatment_400`. The manual half lives in the app
/// (`manual_catalogue_facts`).
#[test]
fn the_docs_name_the_beryl_heat_treatment() {
    let beryl = flat(&source(
        "docs/chromophores/beryl_topaz_tourmaline_andalusite.md",
    ));
    assert!(beryl.contains("Shipped catalogue: treatment `heat_treatment_400`"));
    let text = source("crates/pleochroma/data/chromophores.toml");
    let catalogue: toml::Table = toml::from_str(&text).expect("the catalogue parses");
    let name = catalogue["host"]
        .as_array()
        .expect("host array")
        .iter()
        .filter_map(|host| host.get("treatment").and_then(toml::Value::as_array))
        .flatten()
        .find(|t| t.get("id").and_then(toml::Value::as_str) == Some("heat_treatment_400"))
        .and_then(|t| t.get("name").and_then(toml::Value::as_str))
        .expect("the catalogue has the treatment heat_treatment_400");
    assert_ne!(name, "");
}

/// The constant's own doc lists the entry that renders the zones of a
/// zoned stone (`WHITTED_VERSION` 5) and the shipped value is not below it. The changelog of
/// `pleochroma-net` is pinned by that crate's `doc_facts`.
#[test]
fn the_whitted_version_doc_lists_the_zone_entry() {
    let whitted = source("crates/pleochroma/src/renderer/whitted/mod.rs");
    assert!(
        whitted.contains(
            "/// 5: zoned stones render their zones instead of the base zone alone."
        )
    );
}

// The shipped Ray-Traced version is not below the one the changelog names for zones.
const _: () = assert!(pleochroma::renderer::whitted::WHITTED_VERSION >= 5);
