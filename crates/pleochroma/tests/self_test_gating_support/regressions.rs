//! The checkers of this target against broken copies of the shipped sources and against small
//! fixtures: each fault is reported by its exact module or item, the valid sibling passes.

use super::{
    features::required_features,
    inventory::{ROOT, Tree, check_modules, frame_exports, load_tree},
};

const GATE_LINE: &str = "#[cfg(any(test, feature = \"gpu-self-test\"))]\n";

fn tree_of(files: &[(&str, &str)]) -> Tree {
    files
        .iter()
        .map(|(path, text)| (format!("{ROOT}{path}"), (*text).to_owned()))
        .collect()
}

/// Replaces the one occurrence of `from` in `file` (relative to [`ROOT`]).
fn edit(tree: &mut Tree, file: &str, from: &str, to: &str) {
    let text = tree
        .get_mut(&format!("{ROOT}{file}"))
        .expect("the edited file exists");
    assert_eq!(text.matches(from).count(), 1, "{file}: `{from}`");
    *text = text.replace(from, to);
}

fn append(tree: &mut Tree, file: &str, more: &str) {
    tree.get_mut(&format!("{ROOT}{file}"))
        .expect("the edited file exists")
        .push_str(more);
}

fn nested_fixture() -> Tree {
    let root = format!("{GATE_LINE}pub mod a_check;\npub mod deep;\n// pub mod ghost_check;\n");
    let deep = format!("{GATE_LINE}pub mod b_check;\n");
    tree_of(&[
        ("mod.rs", &root),
        ("a_check.rs", ""),
        ("deep/mod.rs", &deep),
        ("deep/b_check/mod.rs", ""),
    ])
}

/// Fails when the module list comes from the declarations instead of the
/// files, so that dropping one declaration drops the module from the scan.
#[test]
fn a_check_module_without_its_declaration_is_reported_by_its_path() {
    let shipped = load_tree();
    let found = check_modules(&shipped).expect("the shipped modules are declared and gated");
    for expected in [
        "renderer::gpu::polyhedron_check",
        "renderer::gpu::transport_check",
        "renderer::gpu::ulp",
    ] {
        assert!(found.iter().any(|module| module == expected), "{found:?}");
    }

    let mut broken = shipped;
    edit(&mut broken, "mod.rs", "pub mod polyhedron_check;\n", "");
    let problems = check_modules(&broken).expect_err("the file is still there");
    assert_eq!(
        problems,
        [
            "renderer::gpu::polyhedron_check: no `mod polyhedron_check;` in \
          src/renderer/gpu/mod.rs"
        ]
    );
}

/// Fails when nested layouts, wrong gates, duplicates or an empty walk pass.
#[test]
fn nested_layouts_wrong_gates_duplicates_and_empty_walks_are_reported() {
    let valid = nested_fixture();
    assert_eq!(
        check_modules(&valid).expect("the fixture is valid"),
        ["renderer::gpu::a_check", "renderer::gpu::deep::b_check"]
    );

    let mut missing = valid.clone();
    edit(&mut missing, "deep/mod.rs", "pub mod b_check;\n", "");
    let problems = check_modules(&missing).expect_err("b_check lost its declaration");
    assert_eq!(
        problems,
        ["renderer::gpu::deep::b_check: no `mod b_check;` in src/renderer/gpu/deep/mod.rs"]
    );

    for wrong in [
        "#[cfg(feature = \"gpu\")]\n",
        "#[cfg(any(test, feature = \"gpu-self-test\", feature = \"gpu\"))]\n",
        "#[cfg(all(test, feature = \"gpu-self-test\"))]\n",
        "",
    ] {
        let mut gated_wrong = valid.clone();
        edit(&mut gated_wrong, "deep/mod.rs", GATE_LINE, wrong);
        let problems = check_modules(&gated_wrong).expect_err("a wrong gate");
        assert_eq!(problems.len(), 1, "{wrong}: {problems:?}");
        assert!(
            problems[0].starts_with("renderer::gpu::deep::b_check: must carry"),
            "{wrong}: {problems:?}"
        );
    }

    let mut twice = valid;
    twice.insert(format!("{ROOT}a_check/mod.rs"), String::new());
    let problems = check_modules(&twice).expect_err("two files for one module");
    assert!(
        problems[0].starts_with("renderer::gpu::a_check: more than one module file"),
        "{problems:?}"
    );

    let empty = check_modules(&tree_of(&[
        ("mod.rs", "pub mod frame;\n"),
        ("frame.rs", ""),
    ]));
    assert_eq!(
        empty.expect_err("nothing to check"),
        ["the walk found no check module"]
    );
}

/// A copy of the shipped tree with `frame/rogue.rs` holding `body`, declared by `declaration`.
fn with_rogue(declaration: &str, body: &str) -> Tree {
    let mut tree = load_tree();
    tree.insert(format!("{ROOT}frame/rogue.rs"), body.to_owned());
    append(&mut tree, "frame/mod.rs", declaration);
    tree
}

const ROGUE: &str = "pub fn run_rogue(\n    first: u8,\n    second: u8,\n) -> u8 {\n    \
                     first + second\n}\n";

fn assert_leak(tree: &Tree, leak: &str) {
    let problems = frame_exports(tree).expect_err("an ungated frame check");
    assert_eq!(problems, [leak]);
}

/// Fails when only `equivalence` and the dispatch helper are audited, or
/// when any `cfg` counts as the gate.
#[test]
fn an_ungated_frame_check_is_reported_wherever_it_is_declared() {
    let found = frame_exports(&load_tree()).expect("the shipped exports are gated");
    assert!(
        found
            .iter()
            .any(|entry| entry.ends_with("equivalence.rs: run_chunk_equivalence")),
        "{found:?}"
    );

    let leak = "src/renderer/gpu/frame/rogue.rs: `pub fn run_rogue` is not gated";
    assert_leak(&with_rogue("mod rogue;\n", ROGUE), leak);
    assert_leak(
        &with_rogue("#[cfg(not(target_arch = \"wasm32\"))]\nmod rogue;\n", ROGUE),
        leak,
    );

    let mut nested = with_rogue("mod rogue;\n", "mod inner;\n");
    nested.insert(format!("{ROOT}frame/rogue/inner.rs"), ROGUE.to_owned());
    assert_leak(
        &nested,
        "src/renderer/gpu/frame/rogue/inner.rs: `pub fn run_rogue` is not gated",
    );

    let problems = frame_exports(&with_rogue("", ROGUE)).expect_err("an undeclared file");
    assert_eq!(
        problems,
        ["renderer::gpu::frame::rogue: no `mod rogue;` in src/renderer/gpu/frame/mod.rs"]
    );

    let mut re_export = load_tree();
    append(
        &mut re_export,
        "frame/mod.rs",
        "pub use equivalence::run_chunk_equivalence as leaked;\n",
    );
    let problems = frame_exports(&re_export).expect_err("an ungated re-export");
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(
        problems[0].contains("frame/mod.rs: `pub use"),
        "{problems:?}"
    );
}

/// Fails when comments, private helpers or restricted functions count as
/// exports, or an enclosing gate is not honored.
#[test]
fn gated_private_and_commented_frame_functions_are_no_leak() {
    for declaration in [
        "#[cfg(feature = \"gpu-self-test\")]\nmod rogue;\n",
        "#[cfg(test)]\nmod rogue;\n",
        "#[cfg(all(feature = \"gpu-self-test\", not(target_arch = \"wasm32\")))]\nmod rogue;\n",
    ] {
        let tree = with_rogue(declaration, ROGUE);
        frame_exports(&tree).expect("an enclosing gate covers the function");
    }
    let harmless = "// pub fn run_commented() {}\n/* pub fn run_blocked() {} */\n\
                    const TEXT: &str = \"pub fn run_quoted() {}\";\n\
                    fn run_private() {}\npub(crate) fn run_crate() {}\n\
                    #[cfg(test)]\npub fn run_for_tests() {}\n\
                    #[cfg(any(test, feature = \"gpu-self-test\"))]\nmod gated {\n    \
                    pub fn run_inline() {}\n}\n";
    frame_exports(&with_rogue("mod rogue;\n", harmless)).expect("nothing leaks");

    let mut helper = load_tree();
    edit(
        &mut helper,
        "frame/dispatch.rs",
        "pub fn encode_and_dispatch_with_tables(",
        "fn unrelated() {}\npub fn encode_and_dispatch_with_tables(",
    );
    assert_leak(
        &helper,
        "src/renderer/gpu/frame/dispatch.rs: `encode_and_dispatch_with_tables` must carry \
         the self-test gate",
    );
}

/// A manifest with the target example listing `features`, beside another valid example.
fn manifest(features: &str) -> String {
    format!(
        "[[example]]\nname = \"other\"\nrequired-features = [\"hdr\"]\n\n\
         [[example]]\nname = \"gpu_equivalence_harness\"\nrequired-features = {features}\n"
    )
}

/// Fails when the two features are only looked for with `contains`, when a
/// non-string is skipped, or when another example is selected.
#[test]
fn only_the_exact_harness_feature_set_is_accepted() {
    const TARGET: &str = "gpu_equivalence_harness";
    const EXPECTED: [&str; 2] = ["gpu", "gpu-self-test"];
    for valid in [r#"["gpu", "gpu-self-test"]"#, r#"["gpu-self-test", "gpu"]"#] {
        required_features(&manifest(valid), TARGET, &EXPECTED).expect(valid);
    }
    required_features(&manifest("[]"), "other", &["hdr"]).expect("the other example");
    for (features, reason) in [
        (r#"["gpu", "gpu-self-test", "hdr"]"#, "must require exactly"),
        (r#"["gpu"]"#, "must require exactly"),
        (r#"["gpu", "gpu-self-test", "gpu"]"#, "twice"),
        (r#"["gpu", "gpu-self-test", 3]"#, "not a feature name"),
        (r#""gpu-self-test""#, "no `required-features` array"),
    ] {
        let error = required_features(&manifest(features), TARGET, &EXPECTED)
            .expect_err("a wrong feature list");
        assert!(error.contains(reason), "{features}: {error}");
    }
    let absent = required_features(&manifest("[]"), "nothing", &EXPECTED);
    assert!(
        absent
            .expect_err("no such example")
            .starts_with("0 examples")
    );
}
