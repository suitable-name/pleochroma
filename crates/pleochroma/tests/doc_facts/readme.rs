//! Rows of `README.md`: each states a fact of the crate and reads it from the text.

use pleochroma::optics::materials::GemMaterial;

use crate::support::{
    Doc, assert_names_are_string_literals, backticked, crate_root, env_names, manifest,
    number_word, numbers, source_const,
};

/// The `[features]` table of the manifest.
fn manifest_features() -> toml::Table {
    manifest()
        .get("features")
        .and_then(toml::Value::as_table)
        .expect("the manifest has a [features] table")
        .clone()
}

/// The rows of the feature table of the README: the feature name and its "Pulls in" cell.
fn feature_rows(readme: &str) -> Vec<(String, String)> {
    let section = readme
        .split_once("## Feature flags\n")
        .expect("README has a feature flags section")
        .1;
    let mut rows = Vec::new();
    for line in section.lines().take_while(|line| !line.starts_with("## ")) {
        let line = line.trim();
        if !line.starts_with("| `") {
            continue;
        }
        let cells: Vec<&str> = line.split('|').collect();
        let name = cells
            .get(1)
            .and_then(|cell| backticked(cell).into_iter().next())
            .expect("a feature row names its feature");
        let pulls = cells.get(2).copied().unwrap_or_default().trim().to_owned();
        rows.push((name, pulls));
    }
    rows
}

/// The names of the manifest's `[dependencies]` that are not optional.
pub fn base_dependencies() -> Vec<String> {
    let manifest = manifest();
    let dependencies = manifest
        .get("dependencies")
        .and_then(toml::Value::as_table)
        .expect("the manifest has [dependencies]");
    let mut base: Vec<String> = dependencies
        .iter()
        .filter(|(_, spec)| {
            !spec
                .get("optional")
                .and_then(toml::Value::as_bool)
                .unwrap_or(false)
        })
        .map(|(name, _)| name.clone())
        .collect();
    base.sort();
    base
}

/// The README says "40 built-in materials ship"; the table has that many.
#[test]
fn readme_material_count_is_the_size_of_the_built_in_table() {
    let readme = Doc::open("README.md");
    let stated = readme.uint_before(" built-in materials ship");
    let table = u64::try_from(GemMaterial::all_materials().len()).expect("a small count");
    assert_eq!(stated, table, "the README count and the built-in table");
}

/// The README lists every built-in material by its name, and its example name resolves.
#[test]
fn readme_lists_every_built_in_material_by_name() {
    let readme = Doc::open("README.md");
    for material in GemMaterial::all_materials() {
        assert!(
            readme.contains(&material.name),
            "the README does not list the built-in material {:?}",
            material.name
        );
    }
    assert!(GemMaterial::by_name("Sapphire").is_some());
}

/// The Ray-Traced engine renders color zones, so the README sentence listing what that
/// engine omits does not name zones or zoning.
#[test]
fn readme_ray_traced_omission_sentence_does_not_name_zones() {
    let readme = Doc::open("README.md");
    let text = readme.text();
    let start = text
        .find("This engine omits")
        .expect("the README lists what the Ray-Traced engine omits");
    let sentence = &text[start..];
    let end = sentence
        .find('.')
        .expect("the omission sentence ends with a period");
    let omitted = sentence[..end].to_lowercase();
    assert_eq!(
        omitted.split_whitespace().collect::<Vec<_>>().join(" "),
        "this engine omits polarization, birefringent doubling, scattering and edge rounding",
        "the omission sentence lists exactly what the engine omits"
    );
    assert!(
        !omitted.contains("zon"),
        "the Ray-Traced omission sentence names zones: {omitted:?}"
    );
}

/// README and `gpu.md` say `gpu_supported` is `true` for every built-in material.
#[test]
fn readme_gpu_supported_is_true_for_every_built_in_material() {
    Doc::open("README.md").require("`GemMaterial::gpu_supported` is `true` for every built-in");
    Doc::open("docs/gpu.md").require("it is true for every built-in");
    for material in GemMaterial::all_materials() {
        assert!(
            material.gpu_supported(),
            "{} is declined by the GPU",
            material.name
        );
    }
}

/// The feature table names exactly the features of the manifest (`default` is empty), and
/// each row's "Pulls in" cell names what the feature turns on.
#[test]
fn readme_feature_table_matches_the_manifest() {
    let readme = Doc::open("README.md");
    readme.require("All of these are **off by default**");
    let features = manifest_features();
    let default = features
        .get("default")
        .and_then(toml::Value::as_array)
        .expect("the manifest has a default feature list");
    assert!(default.is_empty(), "a feature is on by default");
    let errors = feature_table_errors(&features, &feature_rows(readme.text()));
    assert!(errors.is_empty(), "{errors:?}");
}

fn feature_table_errors(features: &toml::Table, rows: &[(String, String)]) -> Vec<String> {
    let mut errors = Vec::new();
    let mut documented: Vec<_> = rows.iter().map(|(name, _)| name.as_str()).collect();
    let mut declared: Vec<_> = features
        .keys()
        .filter(|name| name.as_str() != "default")
        .map(String::as_str)
        .collect();
    documented.sort_unstable();
    declared.sort_unstable();
    if documented != declared {
        errors.push(format!(
            "documented feature rows {documented:?}, manifest {declared:?}"
        ));
    }

    for (name, pulls) in rows {
        let Some(entries) = features.get(name).and_then(toml::Value::as_array) else {
            continue;
        };
        let mut expected: Vec<_> = entries
            .iter()
            .map(|entry| {
                let entry = entry.as_str().expect("a feature entry is text");
                entry.strip_prefix("dep:").unwrap_or(entry)
            })
            .collect();
        expected.sort_unstable();
        let mut named = backticked(pulls);
        named.sort_unstable();
        let differs = named != expected;
        let unlabeled_empty = expected.is_empty() && !pulls.starts_with("nothing");
        if differs || unlabeled_empty {
            errors.push(format!(
                "feature {name}: pulls in {pulls:?}, manifest {expected:?}"
            ));
        }
    }
    errors
}

#[test]
fn feature_table_detects_duplicate_stale_missing_and_renamed_rows() {
    let mut features: toml::Table =
        toml::from_str("default = []\nprobe = []\nimage = ['dep:codec']").unwrap();
    let rows = feature_rows(
        "## Feature flags\n| `probe` | nothing | inspect |\n| `image` | `codec` | decode |\n",
    );
    assert_eq!(feature_table_errors(&features, &rows), [] as [String; 0]);

    let mut duplicate = rows.clone();
    duplicate.push(rows[0].clone());
    assert_eq!(feature_table_errors(&features, &duplicate).len(), 1);
    let mut stale = rows.clone();
    stale[1].1.push_str(", `old_codec`");
    assert_eq!(feature_table_errors(&features, &stale).len(), 1);
    stale[1].1 = "`new_codec`".into();
    assert_eq!(feature_table_errors(&features, &stale).len(), 1);
    assert_eq!(feature_table_errors(&features, &rows[..1]).len(), 1);

    features.insert("new".into(), toml::Value::Array(Vec::new()));
    assert_eq!(feature_table_errors(&features, &rows).len(), 1);
    features.remove("new").unwrap();
    let image = features.remove("image").unwrap();
    features.insert("rename".into(), image);
    assert_eq!(feature_table_errors(&features, &rows).len(), 1);
}

/// The README's base dependency list (and "seven crates") is the non-optional
/// `[dependencies]` of the manifest.
#[test]
fn readme_base_dependencies_are_the_non_optional_manifest_dependencies() {
    let readme = Doc::open("README.md");
    let base = base_dependencies();
    let mut first = backticked(readme.between("The base dependency set (", ")"));
    first.sort();
    assert_eq!(first, base, "the list in the Feature flags section");
    let mut second = backticked(readme.between("Base (no-feature) dependencies:", "seven crates"));
    second.sort();
    assert_eq!(second, base, "the list in the Dependency policy section");
    assert_eq!(base.len(), 7, "the README says seven crates");
}

/// The "Near-zero-dependency policy" paragraph says `serde` and `toml` are unconditional
/// dependencies and the `serde` feature only turns on `glam/serde`; the manifest agrees.
#[test]
fn readme_serde_and_toml_are_unconditional_and_the_serde_feature_is_glam_only() {
    let readme = Doc::open("README.md");
    readme.require("`serde` and `toml` are unconditional dependencies");
    readme.require("the `serde` feature only turns on `glam/serde`");
    let base = base_dependencies();
    for name in ["serde", "toml"] {
        assert!(
            base.iter().any(|dependency| dependency == name),
            "{name} is not a non-optional [dependencies] entry"
        );
    }
    let features = manifest_features();
    let serde: Vec<&str> = features
        .get("serde")
        .and_then(toml::Value::as_array)
        .expect("the manifest has a serde feature")
        .iter()
        .filter_map(toml::Value::as_str)
        .collect();
    assert_eq!(serde, ["glam/serde"], "the serde feature");
}

/// `BUILD_ID` and `SOURCE_HASH` are as wide as the README says (16 lowercase hex chars of
/// a 64-bit hash).
#[test]
fn readme_build_id_and_source_hash_have_the_stated_width() {
    let readme = Doc::open("README.md");
    let build_width = readme.uint_after("`BUILD_ID` is the 64-bit FNV-1a hash (");
    let source_width = readme.uint_after("`SOURCE_HASH` is the deterministic content hash (");
    assert_eq!(build_width, source_width);
    assert_eq!(readme.uint_before("-bit FNV-1a hash ("), build_width * 4);
    for (name, value) in [
        ("BUILD_ID", pleochroma::BUILD_ID),
        ("SOURCE_HASH", pleochroma::SOURCE_HASH),
    ] {
        assert_eq!(
            u64::try_from(value.len()).expect("a short text"),
            build_width,
            "{name} width"
        );
        assert!(
            value
                .chars()
                .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)),
            "{name} is not lowercase hex: {value}"
        );
    }
}

/// The vertex weld tolerance of the README is the constant of `geometry/brep.rs`.
#[test]
fn readme_weld_tolerance_is_the_code_constant() {
    let readme = Doc::open("README.md");
    let stated: f64 = readme
        .between("(`VERTEX_WELD_EPS_REL`, ", ")")
        .parse()
        .expect("the README tolerance is a number");
    let code: f64 = source_const("src/geometry/brep.rs", "VERTEX_WELD_EPS_REL")
        .parse()
        .expect("the code tolerance is a number");
    assert!(
        (stated - code).abs() == 0.0,
        "README {stated} against code {code}"
    );
}

/// The fire wavelengths of the Ray-Traced engine in the README are the probe constants.
#[test]
fn readme_fire_wavelengths_are_the_probe_constants() {
    let readme = Doc::open("README.md");
    let stated = numbers(readme.between("Fire traces three indices at ", " nm"));
    let code = numbers(&source_const(
        "src/renderer/whitted/prep.rs",
        "FIRE_PROBE_WAVELENGTHS_NM",
    ));
    assert_eq!(stated.len(), 3);
    assert_eq!(stated, code);
}

/// The README says the kernel probe builds "the three pass classes"; `PASS_CLASSES` of the
/// example has that many entries.
#[test]
fn readme_probe_pass_class_count_is_the_example_table() {
    let readme = Doc::open("README.md");
    let word = readme
        .before(" pass classes the phone and the browser trace with")
        .rsplit(' ')
        .next()
        .expect("a word before the pass classes");
    let example = Doc::open("examples/ew_kernel_probe.rs");
    let table = example.uint_after("const PASS_CLASSES: [(&str, u32); ");
    assert_eq!(number_word(word), table, "README and PASS_CLASSES");
}

/// The example the README names for the comparison gallery exists and needs only the
/// feature the README gives.
#[test]
fn readme_gallery_command_matches_the_example_manifest() {
    Doc::open("README.md").require("--features hdr --example whitted_gallery");
    let manifest = manifest();
    let examples = manifest
        .get("example")
        .and_then(toml::Value::as_array)
        .expect("the manifest declares examples");
    let gallery = examples
        .iter()
        .find(|example| {
            example.get("name").and_then(toml::Value::as_str) == Some("whitted_gallery")
        })
        .expect("the manifest declares whitted_gallery");
    let required: Vec<&str> = gallery
        .get("required-features")
        .and_then(toml::Value::as_array)
        .expect("whitted_gallery has required features")
        .iter()
        .filter_map(toml::Value::as_str)
        .collect();
    assert_eq!(required, ["hdr"]);
}

/// Every file or folder the README points at exists.
#[test]
fn readme_paths_exist() {
    let readme = Doc::open("README.md");
    for (named, path) in [
        ("docs/physics.md", "docs/physics.md"),
        ("docs/gpu.md", "docs/gpu.md"),
        (
            "docs/gpu_harness_last_run.json",
            "docs/gpu_harness_last_run.json",
        ),
        ("examples/ew_kernel_probe.rs", "examples/ew_kernel_probe.rs"),
        (
            "examples/meet_solver_validation/",
            "examples/meet_solver_validation",
        ),
        (
            "examples/gpu_equivalence_harness/",
            "examples/gpu_equivalence_harness",
        ),
    ] {
        assert!(readme.contains(named), "the README no longer names {named}");
        assert!(crate_root().join(path).exists(), "{path} does not exist");
    }
}

/// Every `PLEOCHROMA_*` environment variable the README names is read somewhere in the
/// sources or the examples.
#[test]
fn readme_environment_variables_exist_in_the_code() {
    let readme = Doc::open("README.md");
    let names = env_names(readme.text());
    assert!(
        names.iter().any(|name| name == "PLEOCHROMA_REQUIRE_GPU"),
        "the README names PLEOCHROMA_REQUIRE_GPU"
    );
    assert_names_are_string_literals(&names, "the README");
}
