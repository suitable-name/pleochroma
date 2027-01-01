//! Wording exceptions for the files held to the text rules. A line entry covers one
//! exact finding. A file entry covers the named term throughout that file.
//!
//! The terms are the Greek-letter name of the middle ray of a biaxial crystal (docs and test
//! fixtures), and physics words in doc comments of the physics-color modules.

use pleochroma_rules::{Allow, AllowFile, WORDING};

/// The middle ray's name in native-file validation matches the Material Editor.
pub const LINE_KEYS: &[Allow] = &[Allow {
    path: "src/native/variant_io.rs",
    rule: WORDING,
    text: r#"let beta = table.beta_ray.as_deref().map(|bands| ("the beta ray", bands));"#,
    reason: "Biaxial validation names the middle principal ray exactly as the Material Editor does.",
}];

const GREEK: &str = "The Greek-letter name of the middle ray (principal index) of a biaxial crystal, or a test fixture label; not a release status.";
const PHYSICS: &str = "Doc comment or banned-word list of the physics-color feature: the UV lamps and the emission of a material are its subject; no text shown in the app.";

const fn file(path: &'static str, term: &'static str, reason: &'static str) -> AllowFile {
    AllowFile {
        path,
        rule: WORDING,
        term,
        reason,
    }
}

/// The entries of `the_listed_files_follow_the_text_rules`.
pub const FILES: &[AllowFile] = &[
    file("src/crystal_axis/presets.rs", "beta", GREEK),
    file("src/crystal_axis/rules.rs", "beta", GREEK),
    file("src/design/cutting_order/tests.rs", "beta", GREEK),
    file("src/design/labelling/tests.rs", "beta", GREEK),
    file("src/material/custom_build.rs", "beta", GREEK),
    file("src/material/library_row.rs", "beta", GREEK),
    file("src/material/library_row/names.rs", "beta", GREEK),
    file("src/material/pattern.rs", "beta", GREEK),
    file("src/material/pattern/convert.rs", "beta", GREEK),
    file("src/material/pattern/typical.rs", "beta", GREEK),
    file("src/material/pattern/variant.rs", "beta", GREEK),
    file("src/native/snapshot.rs", "beta", GREEK),
    file("src/native/tests/color_variant.rs", "beta", GREEK),
    file("src/rough_plan/colour_fit/zones/suggest.rs", "beta", GREEK),
    file("src/material/color.rs", "fluoresc", PHYSICS),
    file("src/material/gem_data/tests.rs", "fluoresc", PHYSICS),
    file("src/optimize/mod.rs", "uv lamp", PHYSICS),
];

#[test]
fn the_beta_ray_key_covers_only_its_exact_source_line_once() {
    use pleochroma_rules::{Rules, check_source, evaluate, uncovered};

    let entry = LINE_KEYS[0];
    assert!(FILES.iter().all(|file| file.path != entry.path));
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(entry.path);
    let source = std::fs::read_to_string(path).expect("the real variant reader is UTF-8");
    let wording = |text: &str| {
        check_source(entry.path, text.as_bytes(), &Rules::DEFAULT)
            .into_iter()
            .filter(|breach| breach.rule == WORDING)
            .collect::<Vec<_>>()
    };
    let original = wording(&source);
    let [ray] = original.as_slice() else {
        panic!("one optical wording finding: {original:?}");
    };
    assert_eq!(ray.text, entry.text);
    assert_eq!(evaluate(&original, LINE_KEYS), [] as [String; 0]);

    let product = r#"const RELEASE_STATUS: &str = "This feature is in beta.";"#;
    let duplicate = format!("{}\n    {}", entry.text, entry.text);
    for (changed, blocked) in [
        (format!("{source}\n{product}\n"), product),
        (source.replacen(entry.text, &duplicate, 1), entry.text),
    ] {
        let (open, problems) = uncovered(&wording(&changed), LINE_KEYS, &[]);
        let [breach] = open.as_slice() else {
            panic!("one unallowed wording finding: {open:?}");
        };
        assert_eq!(breach.text, blocked);
        assert_eq!(problems, [] as [String; 0]);
    }

    let moved = entry.text.replace("the beta ray", "the middle ray");
    let stale = source.replacen(entry.text, &moved, 1);
    assert_eq!(
        evaluate(&wording(&stale), LINE_KEYS),
        [format!(
            "allow-list entry matches no breach: {}: {}: {}",
            entry.path, entry.rule, entry.text
        )]
    );
}
