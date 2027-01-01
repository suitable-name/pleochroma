//! Which files of a crate are production code, for the source-text rules.
//!
//! The production part of one file is `pleochroma_rules::production_part`: the file without
//! its `#[cfg(test)]` items, comments and literals blanked. A file is production when `lib.rs`
//! reaches it through `mod` declarations none of which a `cfg` requiring `test` gates. The
//! tests here pin both.

use std::path::Path;

use pleochroma_rules::{is_test_gate, production_files, production_part};

/// The Rust files reached by the production build, as paths and text.
pub fn production_source_files(crate_dir: &Path) -> Vec<(String, String)> {
    production_files(crate_dir, &["gpu-self-test"])
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", crate_dir.display()))
        .into_iter()
        .map(|file| {
            let text = file.text().unwrap_or_else(|| panic!("{} is not UTF-8", file.path)).to_owned();
            (file.path, text)
        })
        .collect()
}

/// How many `mul_add(` calls the production part of `source` holds.
pub fn production_fused_sites(source: &str) -> usize {
    production_part(source).matches("mul_add(").count()
}

/// A `cfg` gate hides a module or an item exactly when its predicate is false
/// with `test` and the `gpu-self-test` feature off and every other atom unknown.
#[test]
fn a_cfg_gate_hides_what_no_production_build_satisfies() {
    let hidden = [
        "#[cfg(all(test, not(target_arch = \"wasm32\")))]",
        "#[cfg(any(test, feature = \"gpu-self-test\"))]",
        "#[cfg(test)]",
    ];
    let shown = [
        "#[cfg(any(target_arch = \"wasm32\", test))]",
        "#[cfg(not(test))]",
        "#[cfg(feature = \"stone-shadow\")]",
        "#[cfg_attr(test, derive(Debug))]",
    ];
    for gate in hidden {
        assert!(is_test_gate(gate), "{gate} is test support");
    }
    for gate in shown {
        assert!(!is_test_gate(gate), "{gate} is production somewhere");
    }

    let items = "fn a() { x.mul_add(1.0, 2.0) }\n\
                 #[cfg(all(test, not(target_arch = \"wasm32\")))]\nfn t() {\n    \
                 y.mul_add(1.0, 2.0)\n}\n#[cfg(any(target_arch = \"wasm32\", test))]\n\
                 fn w() { z.mul_add(1.0, 2.0) }\n#[cfg(any(\n    test,\n    \
                 feature = \"gpu-self-test\"\n))]\nmod m {\n    fn u() { v.mul_add(1.0, 2.0) }\n}\n";
    assert_eq!(production_fused_sites(items), 2);
    assert!(production_part(items).contains("fn w"));
    assert!(!production_part(items).contains("fn t"));

    // A gate that shares its line with a parameter gates the parameter, not the function.
    let parameter = "fn a(\n    #[cfg(test)] e: Option<&mut [f64; 2]>,\n    x: f32,\n) { y.mul_add(1.0, 2.0) }\n";
    assert_eq!(production_fused_sites(parameter), 1);

    // A gated match arm ends at its comma; the code after the match stays.
    let arm = "fn a(s: S) -> T {\n    match s {\n        #[cfg(test)]\n        S::A(x) => f(*x),\n        \
               S::B => 1.0,\n    }\n}\nfn b() { y.mul_add(1.0, 2.0) }\n";
    assert_eq!(production_fused_sites(arm), 1);
    assert!(production_part(arm).contains("S::B"));
    assert!(!production_part(arm).contains("S::A"));
}

/// The production part drops test items only. A gated item in the middle of
/// a file does not hide the production code after it (the shape of `color/cie1931.rs`).
#[test]
fn the_production_part_drops_test_items_only() {
    let mid_file = "fn a() { x.mul_add(1.0, 2.0) }\n#[cfg(test)]\nconst T: f32 = 1.0;\n\
                    fn b() { y.mul_add(1.0, 2.0) }\n#[cfg(test)]\n\
                    mod tests { fn t() { z.mul_add(1.0, 2.0) } }\n";
    assert_eq!(production_fused_sites(mid_file), 2);

    let in_impl = "impl A {\n    fn a(&self) { x.mul_add(1.0, 2.0) }\n    #[cfg(test)]\n    \
                   fn t(&self) {\n        z.mul_add(1.0, 2.0)\n    }\n    \
                   fn b(&self) { y.mul_add(1.0, 2.0) }\n}\n";
    assert_eq!(production_fused_sites(in_impl), 2);
    assert!(production_part(in_impl).contains("fn b"));
    assert!(!production_part(in_impl).contains("fn t"));

    let gated_path =
        "#[cfg(test)]\n#[path = \"x.rs\"]\nmod tests;\nfn p() { a.mul_add(1.0, 2.0) }\n";
    let kept = production_part(gated_path);
    assert_eq!(kept.lines().count(), 1, "{kept}");
    assert_eq!(production_fused_sites(gated_path), 1);

    let literals = "#[cfg(test)]\nfn t() {\n    let s = \"}\";\n    let c = '{';\n    \
                    let e = '\\'';\n    // mul_add(\n    a.mul_add(1.0, 2.0);\n}\n\
                    fn p() { b.mul_add(1.0, 2.0) } // c.mul_add(1.0, 2.0)\n";
    assert_eq!(production_fused_sites(literals), 1);
    assert_eq!(
        production_fused_sites("fn q() { let s = \"x.mul_add(\"; }\n"),
        0
    );

    let plain = "fn a() { x.mul_add(1.0, 2.0) }\nfn b() { y.mul_add(1.0, 2.0) }\n";
    assert_eq!(production_fused_sites(plain), 2);
    assert_eq!(production_part(plain).lines().count(), 2);
}

/// Raw strings, nested block comments and a comment inside a gate are read as Rust reads
/// them. Fails when a quote or a brace of a raw string ends a literal or an item, when the
/// first `*/` ends an outer comment, or when a comment of a predicate counts as part of it.
#[test]
fn the_production_part_reads_raw_strings_and_nested_comments() {
    // Of the two calls only the one of `p` is production.
    let raw = "#[cfg(test)]\nfn t() {\n    let s = r#\"a \" }\"#;\n    z.mul_add(1.0, 2.0);\n}\n\
               fn p() { y.mul_add(1.0, 2.0) }\n";
    assert_eq!(production_fused_sites(raw), 1);

    let nested = "/* /* inner */ y.mul_add(1.0, 2.0) */\nfn p() {}\n";
    assert_eq!(production_fused_sites(nested), 0);
    assert!(production_part(nested).contains("fn p"));

    let commented = "#[cfg(any(\n    test, // the self-test too\n    feature = \"gpu-self-test\"\n))]\n\
                     mod m {\n    fn u() { v.mul_add(1.0, 2.0) }\n}\n";
    assert_eq!(production_fused_sites(commented), 0);
}

/// A gated item is dropped whole when a doc comment or an attribute over several lines
/// stands between the gate and the item. Fails when the first comma of the generics or of the
/// attribute ends the item, which leaves its body in the production part.
#[test]
fn a_gated_item_behind_a_doc_comment_or_a_long_attribute_is_dropped_whole() {
    let documented = "#[cfg(test)]\n/// Doc.\nfn t<A, B>(a: A, b: B) {\n    z.mul_add(1.0, 2.0)\n}\n\
                      fn p() { y.mul_add(1.0, 2.0) }\n";
    assert_eq!(production_fused_sites(documented), 1);
    assert!(production_part(documented).contains("fn p"));

    let derived = "#[cfg(test)]\n#[derive(\n    Debug,\n    Clone,\n)]\nstruct T {\n    a: u8,\n}\n\
                   struct P;\n";
    let kept = production_part(derived);
    assert!(
        !kept.contains("struct T") && !kept.contains("a: u8"),
        "{kept}"
    );
    assert!(kept.contains("struct P"), "{kept}");
}
