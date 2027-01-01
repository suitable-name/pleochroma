//! The kernel of the ledger knows no lighting, holds no lint attribute and no fused call,
//! and the figures have one angle between two directions. They have one head, and there is
//! no second figure path and no comparison switch.
//!
//! The files are those of the folder `color/metrics/ledger/`. A file is a test as a whole when
//! a `mod` declaration that only a test build compiles stands on its way from `mod.rs`; every
//! other file is production, also one that no declaration reaches yet. What a file holds in
//! production is `pleochroma_rules::production_part` of it, so code after an inline test module
//! is read and comments and literals are not.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use glam::Vec3;
use pleochroma::color::metrics::{canonical_environment, metric_sky};
use pleochroma_rules::{LINT_ATTRIBUTE, Rules, Scan, check_source, code_view, production_part};

/// The folder of the kernel, from the crate's directory.
const LEDGER: &str = "src/color/metrics/ledger";

/// The folder of all figure files, from the crate's directory.
const METRICS: &str = "src/color/metrics";

/// The only production files of the ledger that may name a lighting, each with its reason. A
/// sky reads a finished ledger under a lighting; it traces nothing.
const REDUCERS: &[(&str, &str)] = &[
    (
        "budget.rs",
        "the energy sums, the share the head hides among them; they reduce a ledger",
    ),
    (
        "rig_sky.rs",
        "the light of a rig or a map against white paper a leaf is read under; it reduces a ledger",
    ),
    (
        "sky.rs",
        "the skies and the head shadow a leaf is read under; they reduce a ledger",
    ),
];

/// What names a lighting: the environment and rig types, the head shadow, and an accessor or
/// module of that name.
const ENVIRONMENT_NEEDLES: [&str; 9] = [
    concat!("Environment", "Source"),
    concat!("Environment", "Map"),
    concat!("Lighting", "Preset"),
    concat!("Lighting", "Model"),
    concat!("Exit", "Lighting"),
    concat!("Studio", "Rig"),
    concat!("head", "_shadow"),
    concat!(".light", "ing("),
    concat!("light", "ing::"),
];

/// The names of the head of the removed single-path pass, each a whole identifier.
const OLD_HEAD: [&str; 5] = [
    concat!("HEAD_SHADOW_", "COS"),
    concat!("head_shadow_", "cone_cos"),
    concat!("head_shadow_", "cos"),
    concat!("returned_or_", "reason"),
    concat!("ray_is_visibly_", "returned"),
];

/// The only production files of the figures that may name that head, each with its reason:
/// none, the pass that read it is gone.
const OLD_HEAD_READERS: &[(&str, &str)] = &[];

/// What builds a head with a hard edge.
const HARD_HEAD: &str = concat!("Head::", "hard(");

/// The only production files that may build one.
const HARD_HEAD_USERS: &[(&str, &str)] = &[("ledger/budget.rs", "the comparison skies")];

/// The `.rs` files below `folder`, by their path from it.
fn sources(folder: &str) -> BTreeMap<String, String> {
    let prefix = format!("{folder}/");
    Scan::new(Path::new(env!("CARGO_MANIFEST_DIR")))
        .dir(folder)
        .walk()
        .expect("the sources can be read")
        .iter()
        .filter(|file| {
            Path::new(&file.path)
                .extension()
                .is_some_and(|extension| extension == "rs")
        })
        .map(|file| {
            let path = file.path.strip_prefix(&prefix).expect("below the folder");
            let text = file.text().expect("a source file is UTF-8");
            (path.to_owned(), text.to_owned())
        })
        .collect()
}

/// The names of the `mod name;` declarations of `code`, which has comments and strings blanked.
fn declared_modules(code: &str) -> Vec<String> {
    code.lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace().skip_while(|word| *word != "mod");
            words.nth(1)?.strip_suffix(';').map(str::to_owned)
        })
        .collect()
}

/// The file of the module `name` declared in `parent`.
fn child_of(parent: &str, name: &str, files: &BTreeMap<String, String>) -> String {
    let folder = parent.strip_suffix("mod.rs").map_or_else(
        || format!("{}/", parent.trim_end_matches(".rs")),
        str::to_owned,
    );
    [
        format!("{folder}{name}.rs"),
        format!("{folder}{name}/mod.rs"),
    ]
    .into_iter()
    .find(|child| files.contains_key(child))
    .unwrap_or_else(|| panic!("`mod {name};` in {parent} has no file"))
}

/// The files that only a test build compiles, following the declarations from `mod.rs`.
fn test_only(files: &BTreeMap<String, String>) -> BTreeSet<String> {
    let mut tests = BTreeSet::new();
    let mut open = vec![("mod.rs".to_owned(), false)];
    while let Some((path, gated)) = open.pop() {
        let text = &files[&path];
        let shipped = declared_modules(&production_part(text));
        for name in declared_modules(&code_view(&path, text)) {
            let child = child_of(&path, &name, files);
            let child_gated = gated || !shipped.contains(&name);
            if child_gated {
                tests.insert(child.clone());
            }
            open.push((child, child_gated));
        }
    }
    tests
}

/// Every production file with its production code.
fn production(files: &BTreeMap<String, String>) -> Vec<(&str, String)> {
    let tests = test_only(files);
    files
        .iter()
        .filter(|(path, _)| !tests.contains(*path))
        .map(|(path, text)| (path.as_str(), production_part(text)))
        .collect()
}

/// One line per production line that holds one of `needles`: file, needle and the line.
fn hits(files: &[(&str, String)], needles: &[&str]) -> Vec<String> {
    let mut found = Vec::new();
    for (path, code) in files {
        for line in code.lines() {
            for needle in needles.iter().filter(|needle| line.contains(*needle)) {
                found.push(format!("{path}: {needle}: {}", line.trim()));
            }
        }
    }
    found
}

/// The lighting the kernel names: every production file but the `reducers`, and every reducer
/// that is no production file any more.
fn environment_breaches(
    files: &BTreeMap<String, String>,
    reducers: &[(&str, &str)],
) -> Vec<String> {
    let shipped = production(files);
    let mut found: Vec<String> = reducers
        .iter()
        .filter(|(reducer, _)| !shipped.iter().any(|(path, _)| path == reducer))
        .map(|(reducer, _)| format!("{reducer}: exempted, but no such production file"))
        .collect();
    let kernel: Vec<(&str, String)> = shipped
        .into_iter()
        .filter(|(path, _)| !reducers.iter().any(|(reducer, _)| reducer == path))
        .collect();
    found.extend(hits(&kernel, &ENVIRONMENT_NEEDLES));
    found
}

/// The words of a line of code.
fn identifiers(line: &str) -> impl Iterator<Item = &str> {
    line.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|word| !word.is_empty())
}

/// The production lines that read the head of the single-path pass outside `readers` or build
/// a hard head outside `hard_users`, and every reader that reads none any more.
fn head_breaches(
    files: &BTreeMap<String, String>,
    readers: &[(&str, &str)],
    hard_users: &[(&str, &str)],
) -> Vec<String> {
    let listed = |list: &[(&str, &str)], path: &str| list.iter().any(|(file, _)| *file == path);
    let mut found = Vec::new();
    let mut reading = BTreeSet::new();
    for (path, code) in production(files) {
        for line in code.lines() {
            if identifiers(line).any(|word| OLD_HEAD.contains(&word)) {
                if listed(readers, path) {
                    reading.insert(path.to_owned());
                } else {
                    found.push(format!("{path}: old head: {}", line.trim()));
                }
            }
            if line.contains(HARD_HEAD) && !listed(hard_users, path) {
                found.push(format!("{path}: hard head: {}", line.trim()));
            }
        }
    }
    found.extend(
        readers
            .iter()
            .filter(|(reader, _)| !reading.contains(*reader))
            .map(|(reader, _)| format!("{reader}: exempted, but reads no old head")),
    );
    found
}

/// The lint attributes of every file, tests included, and the fused calls of production code.
fn lint_and_fused_breaches(files: &BTreeMap<String, String>) -> Vec<String> {
    let mut found: Vec<String> = files
        .iter()
        .flat_map(|(path, text)| check_source(path, text.as_bytes(), &Rules::DEFAULT))
        .filter(|breach| breach.rule == LINT_ATTRIBUTE)
        .map(|breach| format!("{}: {}", breach.path, breach.text))
        .collect();
    found.extend(hits(&production(files), &[concat!("mul", "_add")]));
    found
}

/// The files of the ledger, after a check that the walk read the kernel.
fn ledger() -> BTreeMap<String, String> {
    let files = sources(LEDGER);
    let shipped: Vec<&str> = production(&files).iter().map(|(path, _)| *path).collect();
    for floor in [
        "mod.rs",
        "chain.rs",
        "interface.rs",
        "pose.rs",
        "frame.rs",
        "record.rs",
        "sky.rs",
    ] {
        assert!(
            shipped.contains(&floor),
            "the walk misses {floor}: {shipped:?}"
        );
    }
    files
}

/// Fails when a production file of the ledger other than a sky names a lighting.
#[test]
fn the_kernel_names_no_environment() {
    let breaches = environment_breaches(&ledger(), REDUCERS);
    assert_eq!(breaches, Vec::<String>::new());
}

/// Fails on a lint attribute in any file of the ledger and on a fused call in its
/// production code.
#[test]
fn the_kernel_has_no_allow_expect_or_fused_call() {
    let breaches = lint_and_fused_breaches(&ledger());
    assert_eq!(breaches, Vec::<String>::new());
}

/// Fails when the angle between two directions is defined twice under `color/metrics`, or
/// production code of the ledger computes an arc cosine of its own.
#[test]
fn the_figures_have_one_separation() {
    let definition = concat!("fn separation", "_deg(");
    let defining: Vec<String> = sources(METRICS)
        .into_iter()
        .filter(|(path, text)| code_view(path, text).contains(definition))
        .map(|(path, _)| path)
        .collect();
    assert_eq!(defining, ["ledger/frame.rs"]);
    let arc_cosines = hits(&production(&ledger()), &[concat!(".ac", "os(")]);
    assert_eq!(arc_cosines, Vec::<String>::new());
}

/// Fails when a file of the ledger, a test included, names the head of the removed
/// single-path pass, or when production code of the figures reads it or builds a hard head.
#[test]
fn the_new_path_has_one_head_definition() {
    let kernel_names = &OLD_HEAD[..2];
    let named: Vec<String> = ledger()
        .into_iter()
        .filter(|(_, text)| {
            text.lines()
                .any(|line| identifiers(line).any(|word| kernel_names.contains(&word)))
        })
        .map(|(path, _)| path)
        .collect();
    assert_eq!(named, Vec::<String>::new());

    let files = sources(METRICS);
    let shipped: Vec<&str> = production(&files).iter().map(|(path, _)| *path).collect();
    for floor in [
        "tone.rs",
        "tone/sink.rs",
        "pose_figures.rs",
        "evaluate.rs",
        "ledger/sky.rs",
    ] {
        assert!(
            shipped.contains(&floor),
            "the walk misses {floor}: {shipped:?}"
        );
    }
    let breaches = head_breaches(&files, OLD_HEAD_READERS, HARD_HEAD_USERS);
    assert_eq!(breaches, Vec::<String>::new());
}

/// Fails when the scan lets a planted forbidden helper or hard mask through, rejects the
/// comparison-only reader, or keeps an exemption that reads nothing.
#[test]
fn a_planted_old_head_is_found() {
    let [cosine, cone, ..] = OLD_HEAD;
    let files: BTreeMap<String, String> = [
        (
            "mod.rs",
            "mod tone;\nmod visibility;\nmod compare;\n".to_owned(),
        ),
        (
            "tone.rs",
            format!(
                "fn f() {{ {cone}(false, 16.0); }}\nfn g() {{ {HARD_HEAD}16.0); }}\n\
                 // {cosine} in a comment\nconst DEFAULT_{cosine}INES: u8 = 0;\n"
            ),
        ),
        ("visibility.rs", format!("const {cosine}: f32 = 0.5;\n")),
        ("compare.rs", format!("fn f() {{ {HARD_HEAD}10.0); }}\n")),
    ]
    .into_iter()
    .map(|(path, text)| (path.to_owned(), text))
    .collect();
    let readers = [("visibility.rs", "the old head"), ("compare.rs", "gone")];
    let found = head_breaches(&files, &readers, &[("compare.rs", "comparison")]);
    assert_eq!(
        found,
        [
            format!("tone.rs: old head: fn f() {{ {cone}(false, 16.0); }}"),
            format!("tone.rs: hard head: fn g() {{ {HARD_HEAD}16.0); }}"),
            "compare.rs: exempted, but reads no old head".to_owned(),
        ]
    );
}

/// The files of the removed figure path and of its comparison switch, below [`METRICS`].
const OLD_PATH_FILES: [&str; 21] = [
    "accumulate.rs",
    "aset_golden_tests.rs",
    "aset_golden_tests/compare.rs",
    "ledger/parity_tests.rs",
    "birefringent.rs",
    "birefringent_tests.rs",
    "classify.rs",
    "comparison_switch.rs",
    "evaluate/model_tests.rs",
    "evaluate/v1.rs",
    "fan.rs",
    "ledger/environment_tests.rs",
    "lighting.rs",
    "ray_trace.rs",
    "scintillation.rs",
    "scintillation/pole_tests.rs",
    "scintillation_moments_tests.rs",
    "sweep/by_model.rs",
    "sweep/v1.rs",
    "sweep/v1/tests.rs",
    "visibility.rs",
];

/// The tests and pinned data of that path, from the crate's directory.
const OLD_PATH_TEST_FILES: [&str; 4] = [
    "tests/data/figures_v1_pin.json",
    "tests/data/metrics_golden_0_11_1.txt",
    "tests/figures_v1_pin.rs",
    "tests/figures_v1_pin_support/mod.rs",
];

/// Those of `files` that exist below `folder` of the crate's directory.
fn existing<'a>(folder: &str, files: &[&'a str]) -> Vec<&'a str> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join(folder);
    files
        .iter()
        .copied()
        .filter(|path| root.join(path).exists())
        .collect()
}

/// The light levels of an environment map that only the lit test of the removed path read.
const MAP_LEVEL_NEEDLES: [&str; 3] = [
    concat!("SOURCE_OVER_", "AMBIENT"),
    concat!("Upper", "Levels"),
    concat!("upper_", "levels"),
];

/// `file: needle` for every needle the text of a file holds, comments and strings included.
fn text_hits(files: &BTreeMap<String, String>, needles: &[&str]) -> Vec<String> {
    let mut found = Vec::new();
    for (path, text) in files {
        for needle in needles.iter().filter(|needle| text.contains(*needle)) {
            found.push(format!("{path}: {needle}"));
        }
    }
    found
}

/// [`text_hits`] for whole names: a needle that goes on as a longer name is no hit, so the
/// function `scintillation_index_at` is not the module `scintillation`.
fn name_hits(files: &BTreeMap<String, String>, needles: &[&str]) -> Vec<String> {
    let mut found = Vec::new();
    for (path, text) in files {
        for needle in needles {
            let whole = text.match_indices(needle).any(|(at, _)| {
                let next = text[at + needle.len()..].chars().next();
                !next.is_some_and(|next| next == '_' || next.is_alphanumeric())
            });
            if whole {
                found.push(format!("{path}: {needle}"));
            }
        }
    }
    found
}

/// Fails when a file of a second figure path appears, or a source names its switch, its
/// constants, one of its modules or the light levels it read off a map.
#[test]
fn the_old_path_is_gone() {
    let metrics = sources(METRICS);
    assert_eq!(existing(METRICS, &OLD_PATH_FILES), Vec::<&str>::new());
    assert_eq!(existing("", &OLD_PATH_TEST_FILES), Vec::<&str>::new());
    // Control: a file that is there is found under either root.
    assert_eq!(existing(METRICS, &["tone.rs"]), ["tone.rs"]);
    assert_eq!(
        existing("", &["tests/ledger_rules.rs"]),
        ["tests/ledger_rules.rs"]
    );

    let anywhere = [
        concat!("PLEOCHROMA_", "FIGURES_V1"),
        concat!("GRID_DISC_", "RADIUS_SQ"),
        concat!("trace_", "interior"),
        concat!("Fan", "Extent"),
        concat!("_v", "1("),
        concat!("MODE_", "WEIGHT"),
        concat!("FIRE_DEGREES_TO_", "DISPLAY_SCALE"),
        concat!("scintillation_yaw_term_", "for_calibration"),
    ];
    let source = sources("src");
    let in_the_figures = [
        concat!("Fan", "Geometry"),
        concat!("Exit", "Lighting"),
        concat!("super::", "ray_trace"),
        concat!("super::", "fan"),
        concat!("super::", "classify"),
        concat!("super::", "accumulate"),
        concat!("super::", "scintillation"),
        concat!("super::", "birefringent"),
        concat!("super::", "visibility"),
        concat!("super::", "lighting"),
        concat!("super::", "comparison_switch"),
    ];
    let named = [
        text_hits(&source, &anywhere),
        text_hits(&source, &MAP_LEVEL_NEEDLES),
        name_hits(&metrics, &in_the_figures),
    ]
    .concat();
    assert_eq!(named, Vec::<String>::new());

    // Control: a planted source is found by each of the three, in a comment as well.
    let [factor, levels, reader] = MAP_LEVEL_NEEDLES;
    let planted = BTreeMap::from([(
        "env.rs".to_owned(),
        format!("// {factor}\nstruct {levels};\nfn {reader}() {{}}\n"),
    )]);
    assert_eq!(
        text_hits(&planted, &MAP_LEVEL_NEEDLES),
        MAP_LEVEL_NEEDLES.map(|needle| format!("env.rs: {needle}"))
    );
    // Control: the module is found as a path and as an import, a longer name is not.
    let module = concat!("super::", "scintillation");
    let figures = |text: String| BTreeMap::from([("types.rs".to_owned(), text)]);
    for text in [
        format!("use {module}::RockTurns;"),
        format!("use {module};"),
        format!("/// [`x`]({module}_index_at) and ({module})"),
    ] {
        assert_eq!(
            name_hits(&figures(text), &[module]),
            [format!("types.rs: {module}")]
        );
    }
    let longer = figures(format!("/// [`x`]({module}_index_at)"));
    assert_eq!(name_hits(&longer, &[module]), Vec::<String>::new());
}

/// B9, `soft_head_has_a_transition`: fails when the head of the standard is a hard threshold,
/// or when what the eye gets of a direction is not its light times the head's share.
///
/// With the eye at the zenith the even dome gives 1 at 0, 16 and 30 degrees. The head of 16
/// degrees passes nothing within 14 degrees, everything beyond 18, and at 16 degrees
/// `1 - t^2 (3 - 2t)` with `t = (cos 16 - cos 18) / (cos 14 - cos 18) = 0.5304`: 0.4544.
#[test]
fn soft_head_has_a_transition() {
    let (sky, head) = metric_sky(&canonical_environment()).expect("white paper is lit");
    let seen = |deg: f32| {
        let (sin, cos) = deg.to_radians().sin_cos();
        let light = sky.light_toward(Vec3::new(sin, cos, 0.0), false, Vec3::Y, Vec3::Y, head);
        assert_eq!(light.open.to_bits(), 1.0_f32.to_bits(), "{deg}");
        light.seen
    };
    assert_eq!(seen(0.0).to_bits(), 0.0_f32.to_bits());
    assert!((seen(16.0) - 0.4544).abs() < 1e-3, "{}", seen(16.0));
    assert_eq!(seen(30.0).to_bits(), 1.0_f32.to_bits());
}

/// A made-up ledger: a lighting access in a crystal child after a test-only item, one after an
/// inline test module, the same words in a comment, a string and test code, and a sky.
fn synthetic() -> BTreeMap<String, String> {
    [
        (
            "mod.rs",
            "mod chain;\nmod crystal;\nmod sky;\n#[cfg(test)]\nmod probe_tests;\n",
        ),
        (
            "chain.rs",
            "fn follow() {}\n#[cfg(test)]\nmod tests {\n    use x::EnvironmentSource;\n}\n\
             fn late(eval: &E) { eval.lighting(); }\n",
        ),
        (
            "crystal.rs",
            "mod solve;\nuse crate::EnvironmentSource;\n// LightingPreset in a comment\n\
             fn name() -> &'static str { \"head_shadow\" }\n",
        ),
        (
            "crystal/solve.rs",
            "#[cfg(test)]\nfn only_in_tests(p: LightingPreset) {}\n\
             fn shadow() { head_shadow_cosines(20.0); }\n",
        ),
        ("sky.rs", "use crate::EnvironmentSource;\n"),
        (
            "probe_tests.rs",
            "use crate::LightingPreset;\nfn f() { a.mul_add(b, c); }\n",
        ),
    ]
    .into_iter()
    .map(|(path, text)| (path.to_owned(), text.to_owned()))
    .collect()
}

/// Fails when the scan misses a crystal file, stops at a test-only item, reads comments,
/// strings or test code, rejects the sky, or keeps an exemption for a file that is gone.
#[test]
fn crystal_and_late_helpers_are_checked() {
    let files = synthetic();
    assert_eq!(
        test_only(&files).into_iter().collect::<Vec<_>>(),
        ["probe_tests.rs"]
    );
    let kernel = [
        "chain.rs: .lighting(: fn late(eval: &E) { eval.lighting(); }",
        "crystal.rs: EnvironmentSource: use crate::EnvironmentSource;",
        "crystal/solve.rs: head_shadow: fn shadow() { head_shadow_cosines(20.0); }",
    ];
    assert_eq!(environment_breaches(&files, &[("sky.rs", "sky")]), kernel);

    // Without its exemption the sky is a breach like any other file.
    let mut all = kernel.to_vec();
    all.push("sky.rs: EnvironmentSource: use crate::EnvironmentSource;");
    assert_eq!(environment_breaches(&files, &[]), all);

    let gone = environment_breaches(&files, &[("sky.rs", "sky"), ("rig_sky.rs", "gone")]);
    assert_eq!(gone[0], "rig_sky.rs: exempted, but no such production file");
    assert_eq!(gone[1..], kernel);

    // The fused call of the test file is not a breach; one in production code and a lint
    // attribute in a test file are.
    assert_eq!(lint_and_fused_breaches(&files), Vec::<String>::new());
    let mut planted = files;
    planted.insert(
        "crystal/solve.rs".to_owned(),
        "#[cfg(test)]\nmod tests {}\nfn f() { a.mul_add(b, c); }\n".to_owned(),
    );
    planted.insert(
        "probe_tests.rs".to_owned(),
        "#[allow(dead_code)]\nfn f() {}\n".to_owned(),
    );
    assert_eq!(
        lint_and_fused_breaches(&planted),
        [
            "probe_tests.rs: #[allow(dead_code)]",
            "crystal/solve.rs: mul_add: fn f() { a.mul_add(b, c); }",
        ]
    );
}
