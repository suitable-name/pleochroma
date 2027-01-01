use pleochroma_cut_test_support::{app_source, markdown::Page};
use pleochroma_rules::{Fact, MAX_FILE_LINES, Rel, check_facts, values_after};

const AUTHORING: &str = "docs/manual-authoring.md";
const SPECIAL_BUILDS: &str = "docs/special-builds.md";

#[test]
fn the_author_rules_and_the_special_builds_page_match_the_program() {
    let authoring = Page::open(AUTHORING);
    let special_builds = Page::open(SPECIAL_BUILDS);
    let readme = Page::open("README.md");
    for path in [AUTHORING, SPECIAL_BUILDS] {
        assert!(
            readme.flat().contains(&format!("]({path})")),
            "README.md should link to {path}"
        );
    }

    let stated_features: Vec<_> = special_builds
        .flat()
        .split("Cargo feature `")
        .skip(1)
        .filter_map(|mention| mention.split_once('`'))
        .map(|(name, _)| name.to_owned())
        .collect();
    for feature in ["adaptive-sampling", "physical-color"] {
        assert!(
            stated_features.iter().any(|name| name == feature),
            "{SPECIAL_BUILDS} should name the {feature} feature"
        );
    }
    let manifest = toml::from_str::<toml::Table>(&app_source::read("Cargo.toml"))
        .unwrap_or_else(|error| panic!("cannot read Cargo.toml: {error}"));
    let features = manifest
        .get("features")
        .and_then(toml::Value::as_table)
        .unwrap_or_else(|| panic!("Cargo.toml has no features table"));
    check_facts(&[Fact {
        row: "Cargo features",
        file: SPECIAL_BUILDS,
        stated: stated_features,
        rel: Rel::AllIn,
        code: features.keys().cloned().collect(),
    }]);

    let root = app_source::app_root();
    for (heading, path) in [
        (
            "Adaptive Sampling",
            "ui/components/export_dialog/adaptive_sampling.slint",
        ),
        ("Path Cache", "ui/components/export_dialog/path_cache.slint"),
        ("Physics Color", "src/gui/optics/physics_state.rs"),
    ] {
        let file_name = path.rsplit('/').next().unwrap_or(path);
        assert!(
            special_builds
                .section(heading)
                .contains(&format!("[`{file_name}`](../{path})")),
            "{SPECIAL_BUILDS}: {heading} should name {path}"
        );
        assert!(root.join(path).is_file(), "{SPECIAL_BUILDS}: {path} should exist");
    }

    assert!(
        values_after(authoring.flat(), "at most ").contains(&MAX_FILE_LINES.to_string()),
        "{AUTHORING} should state the {MAX_FILE_LINES}-line limit"
    );
    // The rule on long files sends its reader here.
    assert!(
        authoring.flat().contains("To divide a chapter")
            && authoring.flat().contains("`a_split_chapter_keeps_its_text`"),
        "{AUTHORING} should say how a long chapter is divided"
    );
    for rule in [
        "manual_name",
        "manual_spoken_name",
        "manual_advanced",
        "manual_quote",
        "manual_reference",
        "manual_heading",
        "retired_name",
    ] {
        assert!(
            authoring.flat().contains(&format!("`{rule}`")),
            "{AUTHORING} should name {rule}"
        );
    }
}
