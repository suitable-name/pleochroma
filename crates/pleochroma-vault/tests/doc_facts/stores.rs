//! Doc facts of the `db/sqlite` stores: the module doc of the color variant
//! store names no method that is gone, and the public surface holds no function that only tests
//! call.

use super::{Fact, Rel, check, values_after};

const COLOR_VARIANT_STORE: &str = include_str!("../../src/db/sqlite/color_variant_store.rs");
const PATTERN_STORE: &str = include_str!("../../src/db/sqlite/pattern_store.rs");
const SOLID_EXTENTS: &str = include_str!("../../src/db/sqlite/solid_extents.rs");
const SOLID_HULL: &str = include_str!("../../src/db/sqlite/solid_hull.rs");
const PREVIEWS: &str = include_str!("../../src/db/sqlite/previews.rs");

/// The module doc lines (`//!`) of `text`, joined.
fn module_doc(text: &str) -> String {
    text.lines()
        .filter_map(|line| line.strip_prefix("//!"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Every `Database::` method the module doc of the color variant store links is a public
/// method of that file.
#[test]
fn the_color_variant_store_doc_names_only_methods_it_has() {
    check(&[Fact {
        row: "color_variant_store module doc: linked Database methods",
        file: "src/db/sqlite/color_variant_store.rs",
        stated: values_after(&module_doc(COLOR_VARIANT_STORE), "[`Database::"),
        rel: Rel::AllIn,
        code: values_after(COLOR_VARIANT_STORE, "pub fn "),
    }]);
}

/// No function that only tests call is public, so the public
/// surface of the crate holds nothing the app cannot use.
#[test]
fn no_public_function_is_left_that_only_tests_call() {
    let gone = [
        (COLOR_VARIANT_STORE, "fn prune_color_variant_orphans"),
        (COLOR_VARIANT_STORE, "fn rename_color_variant_material"),
        (PATTERN_STORE, "fn rename_color_pattern_preset"),
        (PATTERN_STORE, "pub fn delete_material_pattern("),
    ];
    for (text, needle) in gone {
        assert!(!text.contains(needle), "`{needle}` is back");
    }
    let not_public = [
        (SOLID_EXTENTS, "pub fn save_solid_extents("),
        (SOLID_HULL, "pub fn save_solid_hull("),
        (PREVIEWS, "pub fn ensure_preview_material("),
    ];
    for (text, needle) in not_public {
        assert!(!text.contains(needle), "`{needle}` is public again");
    }
}

/// The side stores that read and write per-design or per-material rows: file name and text.
const SIDE_STORES: [(&str, &str); 15] = [
    ("frosting", include_str!("../../src/db/sqlite/frosting.rs")),
    (
        "preview_axis",
        include_str!("../../src/db/sqlite/preview_axis.rs"),
    ),
    (
        "surface_finish",
        include_str!("../../src/db/sqlite/surface_finish.rs"),
    ),
    (
        "inclusion_effects",
        include_str!("../../src/db/sqlite/inclusion_effects.rs"),
    ),
    ("pattern_store", PATTERN_STORE),
    ("color_variant_store", COLOR_VARIANT_STORE),
    (
        "stone_choice_store",
        include_str!("../../src/db/sqlite/stone_choice_store.rs"),
    ),
    (
        "zoning_store",
        include_str!("../../src/db/sqlite/zoning_store.rs"),
    ),
    (
        "planner_exclusions",
        include_str!("../../src/db/sqlite/planner_exclusions.rs"),
    ),
    (
        "ri_ranges",
        include_str!("../../src/db/sqlite/ri_ranges.rs"),
    ),
    (
        "render_jobs",
        include_str!("../../src/db/sqlite/render_jobs.rs"),
    ),
    ("variants", include_str!("../../src/db/sqlite/variants.rs")),
    (
        "cut_progress",
        include_str!("../../src/db/sqlite/cut_progress.rs"),
    ),
    (
        "design_lighting",
        include_str!("../../src/db/sqlite/design_lighting.rs"),
    ),
    (
        "saved_rough_plans",
        include_str!("../../src/db/sqlite/saved_rough_plans.rs"),
    ),
];

/// Keep production SQL and code, skipping test-only items and probes. A probe
/// can precede production methods, so resume at the end of its block or statement.
fn code_lines(text: &str) -> String {
    let syntax = pleochroma_rules::code_view("store.rs", text);
    let mut kept = String::new();
    let mut skipping = false;
    let mut depth = 0_i32;
    for (line, code) in text.lines().zip(syntax.lines()) {
        if code.trim() == "#[cfg(test)]" {
            skipping = true;
        } else if skipping {
            for byte in code.bytes() {
                match byte {
                    b'{' => depth += 1,
                    b'}' => depth -= 1,
                    _ => {}
                }
            }
            if depth == 0 && (code.contains('}') || code.trim_end().ends_with(';')) {
                skipping = false;
            }
        } else if !line.trim_start().starts_with("//") {
            kept.push_str(line);
            kept.push('\n');
        }
    }
    kept
}

/// Only a real method call counts. SQL, comments and test probes cannot satisfy the check.
fn caches_statements(code: &str) -> bool {
    let syntax = pleochroma_rules::code_view("store.rs", code);
    syntax
        .split_whitespace()
        .collect::<String>()
        .contains(".prepare_cached(")
}

#[test]
fn the_cache_check_reads_past_a_test_probe_but_ignores_test_only_calls() {
    let probe = r"#[cfg(test)]
thread_local! {
    static COUNT: Cell<u32> = const { Cell::new(0) };
}
";
    let production = format!("{probe}fn read() {{ conn.prepare_cached(\"SELECT 1\"); }}");
    assert!(caches_statements(&code_lines(&production)));
    let decoys = r#"fn read() { log(".prepare_cached("); } // conn.prepare_cached(
#[cfg(test)]
mod tests {
    fn read() { conn.prepare_cached("SELECT 1"); }
}"#;
    assert!(!caches_statements(&code_lines(decoys)));
}

/// No reader or deleter of a side store looks in `sqlite_master` before it runs (a
/// missing table answers "no such table", which `tolerate_missing_table` reads as "nothing
/// stored"), and every store runs its statements through the statement cache.
#[test]
fn no_side_store_probes_the_catalogue_and_every_store_caches_its_statements() {
    for (name, text) in SIDE_STORES {
        let code = code_lines(text);
        assert!(
            !code.contains("sqlite_master"),
            "{name} looks in sqlite_master before a read"
        );
        assert!(
            caches_statements(&code),
            "{name} prepares no cached statement"
        );
    }
}

/// The functions of `code` (production code, as `code_lines` returns it) as `(name, body)`: a
/// body runs from its `fn` line to the next one. Strings and comments are blanked first.
fn functions(code: &str) -> Vec<(String, String)> {
    let syntax = pleochroma_rules::code_view("store.rs", code);
    let mut found: Vec<(String, String)> = Vec::new();
    for line in syntax.lines() {
        let trimmed = line.trim_start();
        let after_vis = if trimmed.starts_with("pub(") {
            trimmed
                .split_once(')')
                .map_or(trimmed, |(_, rest)| rest.trim_start())
        } else {
            trimmed.strip_prefix("pub ").unwrap_or(trimmed)
        };
        let after_kw = ["const ", "async ", "unsafe "]
            .iter()
            .fold(after_vis, |text, kw| text.strip_prefix(kw).unwrap_or(text));
        if let Some(rest) = after_kw.strip_prefix("fn ") {
            let name: String = rest
                .chars()
                .take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '_')
                .collect();
            found.push((name, String::new()));
        }
        if let Some((_, body)) = found.last_mut() {
            body.push_str(line);
            body.push('\n');
        }
    }
    found
}

/// The body text with all whitespace removed, so a call split over lines still reads as one.
fn squeezed(body: &str) -> String {
    body.split_whitespace().collect()
}

/// Whether `body` calls the plain `.prepare(` (the cached form does not count).
fn prepares_plainly(body: &str) -> bool {
    squeezed(body)
        .replace(".prepare_cached(", "")
        .contains(".prepare(")
}

/// The functions of the side stores that may prepare a plain statement, with why: the filter
/// text of `for_each_design_file` is chosen by its caller, and it runs once per migration or
/// open, so the statements are not a set a cache could keep.
const PLAIN_PREPARE_ALLOWED: [(&str, &str); 1] = [("preview_axis", "for_each_design_file")];

/// The structure test behind `caches_statements`. It names the readers one by one, so a
/// reader that goes to a plain `.prepare(` fails on its own row, not only when the whole file
/// loses its last cached call.
#[test]
fn every_side_store_function_that_queries_uses_the_statement_cache() {
    let mut readers = 0_usize;
    for (store, text) in SIDE_STORES {
        for (name, body) in functions(&code_lines(text)) {
            let allowed = PLAIN_PREPARE_ALLOWED.contains(&(store, name.as_str()));
            if !allowed {
                assert!(
                    !prepares_plainly(&body),
                    "{store}::{name} prepares a plain statement"
                );
            }
            if squeezed(&body).contains(".query_map(") {
                readers += 1;
                assert!(
                    allowed || squeezed(&body).contains(".prepare_cached("),
                    "{store}::{name} runs a query without the statement cache"
                );
            }
        }
    }
    assert!(readers >= 10, "the readers were found: {readers}");
}

/// `entries_missing_ri_range` builds its SQL from constants, so
/// the text is the same for the whole run and belongs in the cache.
#[test]
fn the_named_readers_prepare_cached_statements_only() {
    let ri_ranges = SIDE_STORES
        .iter()
        .find(|(store, _)| *store == "ri_ranges")
        .map(|(_, text)| *text)
        .expect("the ri_ranges store is listed");
    let found = functions(&code_lines(ri_ranges));
    let (_, body) = found
        .iter()
        .find(|(name, _)| name == "entries_missing_ri_range")
        .expect("the reader exists");
    assert!(squeezed(body).contains(".prepare_cached("), "{body}");
    assert!(!prepares_plainly(body), "{body}");
}

/// The control of the structure rows: a plain prepare and a cached one are told apart, a call
/// split over lines is seen, and a decoy in a string or comment is not.
#[test]
fn the_structure_rows_tell_a_plain_prepare_from_a_cached_one() {
    let sample = "fn plain(conn: &C) {\n    let s = conn\n        .prepare(&sql)?;\n}\n\
                  fn cached(conn: &C) {\n    let s = conn.prepare_cached(&sql)?;\n}\n\
                  fn decoy(conn: &C) { log(\".prepare(\"); } // conn.prepare(\n";
    let found = functions(sample);
    let names: Vec<&str> = found.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["plain", "cached", "decoy"]);
    assert!(prepares_plainly(&found[0].1));
    assert!(!prepares_plainly(&found[1].1));
    assert!(!prepares_plainly(&found[2].1));
}

/// One definition each of what the stores share: no `ID_CHUNK` and chunk loop, no
/// own "does this table exist" or column reader, and one text of the material orphan test
/// across the pattern and zoning stores.
#[test]
fn the_shared_helpers_are_the_only_copies_of_the_store_logic() {
    for (name, text) in SIDE_STORES {
        let code = code_lines(text);
        for gone in ["ID_CHUNK", "fn table_exists", "fn column_exists"] {
            assert!(!code.contains(gone), "{name} has its own `{gone}` again");
        }
    }
    for (name, text) in [("solid_extents", SOLID_EXTENTS), ("solid_hull", SOLID_HULL)] {
        assert!(
            !code_lines(text).contains("ID_CHUNK"),
            "{name} chunks its id list again"
        );
    }
    let copies: usize = SIDE_STORES
        .iter()
        .map(|(_, text)| {
            code_lines(text)
                .matches("SELECT name FROM custom_gem_materials")
                .count()
        })
        .sum();
    assert_eq!(copies, 1, "the material orphan test is written once");
}
