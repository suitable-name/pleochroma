//! Doc facts of `pleochroma-formats`: the facts the README states, compared with the code.
//!
//! Every row names a text (`README.md`, the manifest), finds a pattern in it, reads the value or
//! the name from the text and compares it with the code: a function, a dependency, the output
//! of a call. A row whose pattern finds nothing fails, so rewording a sentence cannot leave a
//! row passing on nothing. Later leaves add their rows here.

mod support;

use pleochroma_formats::{
    asc::{parse_asc, to_asc_string},
    native::{
        MaterialTable, NativeMeetConstraint, NativePreformShape, PreformTable, TierTable,
        design::{DesignFile, ScheduleTable, parse, to_string},
    },
};

use support::{Doc, backticked, crate_root, manifest, rust_sources};

/// The names of the functions the README's "Public API" section lists.
fn listed_functions(readme: &Doc) -> Vec<(String, bool)> {
    let (_, from_api) = readme
        .text()
        .split_once("## Public API")
        .expect("the README has a Public API section");
    let (api, _) = from_api
        .split_once("## Real usage elsewhere")
        .expect("the Public API section ends at Real usage elsewhere");
    let mut found = Vec::new();
    for line in api.lines().map(str::trim) {
        let (is_const, rest) = if let Some(rest) = line.strip_prefix("pub const fn ") {
            (true, rest)
        } else if let Some(rest) = line.strip_prefix("pub fn ") {
            (false, rest)
        } else {
            continue;
        };
        let name = rest.split('(').next().expect("a function has a name");
        found.push((name.to_owned(), is_const));
    }
    found
}

/// Every function the README's API listing shows is a public function of the crate
/// (with the `const` the listing gives it).
#[test]
fn readme_api_functions_exist_in_the_sources() {
    let readme = Doc::open("README.md");
    let listed = listed_functions(&readme);
    assert_eq!(listed.len(), 26, "the listing shows twenty-six functions");
    let sources = rust_sources("src").join("\n");
    for (name, is_const) in listed {
        let signature = if is_const {
            format!("pub const fn {name}(")
        } else {
            format!("pub fn {name}(")
        };
        assert!(
            sources.contains(&signature),
            "the README lists {signature}, the sources have no such function"
        );
    }
}

/// The README's "Public API" block shows `AscTier` as it is: no public
/// `name` or `index_names` field, the checked constructor and the setters, and the paragraph
/// that says how to build the type.
#[test]
fn the_readme_lists_the_public_api_as_it_is() {
    let readme = Doc::open("README.md");
    assert!(!readme.contains("pub name: String,"));
    assert!(!readme.contains("pub index_names:"));
    readme.require(
        "pub fn new(angle_deg: f64, mast: f64, name: impl Into<String>, indices: Vec<f64>) -> Self",
    );
    readme.require("set_index_names");
    readme.require("build them with their constructors");
}

/// The dependencies the README names for the `.psdd` format are the manifest's
/// `[dependencies]`, and the crate's description is the README's first sentence.
#[test]
fn readme_dependencies_and_description_match_the_manifest() {
    let readme = Doc::open("README.md");
    readme.require("**zero runtime dependencies**");
    let mut named = backticked(readme.between("design file format) pulls in ", ". "));
    named.sort();
    named.dedup();
    let manifest = manifest();
    let mut declared: Vec<String> = manifest
        .get("dependencies")
        .and_then(toml::Value::as_table)
        .expect("the manifest has [dependencies]")
        .keys()
        .cloned()
        .collect();
    declared.sort();
    assert_eq!(named, declared, "README against the manifest");

    let description = manifest
        .get("package")
        .and_then(|package| package.get("description"))
        .and_then(toml::Value::as_str)
        .expect("the manifest has a description");
    readme.require(description);
}

/// The README's modules are the crate's: three public format modules, `native`, and a
/// private `encoding` module.
#[test]
fn readme_modules_are_the_crate_modules() {
    let readme = Doc::open("README.md");
    let lib = Doc::open("src/lib.rs");
    for module in ["asc", "gcs", "gem", "native"] {
        readme.require(&format!("pleochroma_formats::{module}"));
        lib.require(&format!("pub mod {module};"));
    }
    readme.require("lives in a private `encoding` module");
    lib.require(" mod encoding;");
    assert!(!lib.contains("pub mod encoding"));
}

/// The README's Testing section names the test files the crate has, and does not say there
/// is no `tests/` directory.
#[test]
fn readme_testing_section_matches_the_test_files() {
    let readme = Doc::open("README.md");
    assert!(!readme.contains("There is no `tests/` directory"));
    readme.require("`tests/rules/main.rs`");
    assert!(crate_root().join("tests/rules/main.rs").exists());
    readme.require("PLEOCHROMA_FORMAT_CORPUS_DIR=/path/to/corpus");
    let sources = rust_sources("src").join("\n");
    assert!(sources.contains("\"PLEOCHROMA_FORMAT_CORPUS_DIR\""));
}

/// The one-line summary the README prints for a schedule is the `Display` of
/// `AscSchedule`.
#[test]
fn readme_schedule_summary_is_the_display_format() {
    let readme = Doc::open("README.md");
    let (stated, _) = readme
        .after("// AscSchedule(")
        .split_once("tiers=")
        .expect("the README summary ends with tiers=");
    let schedule =
        parse_asc("GemCad 5.0\ng 96 0.0\ny 6 y\nI 1.72\na -41 0.65 92\n").expect("a valid file");
    let shown = schedule.to_string();
    assert_eq!(shown, format!("AscSchedule({stated}tiers=1)"));
}

/// The README says a culet written as `a 0.00 -0.368 0` is stored with a sign-negative
/// zero angle and a positive mast, and written back as `a -0 -<mast> <index>`.
#[test]
fn readme_culet_form_is_what_the_parser_and_writer_do() {
    let readme = Doc::open("README.md");
    readme.require("`a 0.00 -0.368 0`");
    readme.require("`a -0 -<mast> <index>`");
    let schedule = parse_asc("GemCad 5.0\ng 96 0\ny 1 y\nI 1.54\na -41 0.65 92\na 0.00 -0.368 0\n")
        .expect("a valid file");
    let culet = schedule.tiers.get(1).expect("two tiers");
    assert!(
        culet.is_culet(),
        "the zero angle with a negative distance is the culet"
    );
    assert!(culet.mast > 0.0, "the stored mast is positive");
    let written = to_asc_string(&schedule).expect("a writable schedule");
    assert!(
        written.lines().any(|line| line == "a -0 -0.368 0"),
        "the culet is written as a -0 -<mast> <index>: {written}"
    );
}

/// What the comment above `[dependencies]` of `manifest_text` states wrongly: the direct
/// dependencies it lists with their purpose (against `declared`), and which place it gives for
/// which reason.
fn manifest_comment_problems(manifest_text: &str, declared: &[String]) -> Vec<String> {
    let comment = Doc::from_text("Cargo.toml", manifest_text).hash_comment_above("serde = ");
    let mut problems = Vec::new();
    let Some((listed, reasons)) = comment
        .split_once("(`src/native/`): ")
        .and_then(|(_, rest)| rest.split_once(". See "))
    else {
        return vec![format!("no dependency list followed by 'See': {comment}")];
    };
    let mut named = Vec::new();
    for clause in listed.split(", ") {
        let name = backticked(clause).into_iter().next().unwrap_or_default();
        let purpose = match name.as_str() {
            "serde" => "schema",
            "toml" => "text format",
            "sha2" => "SHA-256",
            _ => "",
        };
        if purpose.is_empty() || !clause.contains(purpose) {
            problems.push(format!("dependency clause: {clause}"));
        }
        named.push(name);
    }
    named.sort();
    if named != declared {
        problems.push(format!("listed {named:?}, declared {declared:?}"));
    }
    let reasons = reasons.split_once(". ").map_or(reasons, |(first, _)| first);
    let (format_reason, digest_reason) = reasons.split_once(", and ").unwrap_or((reasons, ""));
    for (part, needles) in [
        (format_reason, ["`native/mod.rs`", "why TOML"].as_slice()),
        (
            digest_reason,
            ["`sha256_hex`", "`native/fingerprint.rs`", "why SHA-256"].as_slice(),
        ),
    ] {
        for needle in needles {
            if !part.contains(needle) {
                problems.push(format!("{needle} is missing from: {part}"));
            }
        }
    }
    problems
}

/// The manifest comment names exactly the direct dependencies, each with
/// its purpose, and points to the two places that hold the reasons; each place holds its reason
/// at its item. Fails for a misspelled dependency or swapped places, also with the dependency
/// table and the README unchanged; other line breaks pass.
#[test]
fn the_manifest_comment_points_to_where_the_reasons_stand() {
    let text = Doc::open("Cargo.toml").text().to_owned();
    let mut declared: Vec<String> = manifest()
        .get("dependencies")
        .and_then(toml::Value::as_table)
        .expect("the manifest has [dependencies]")
        .keys()
        .cloned()
        .collect();
    declared.sort();
    assert_eq!(declared, ["serde", "sha2", "toml"]);
    assert_eq!(
        manifest_comment_problems(&text, &declared),
        [] as [String; 0]
    );

    // Control: the same comment with every word on a line of its own.
    let rewrapped: String = text
        .lines()
        .map(|line| {
            line.strip_prefix("# ").map_or_else(
                || format!("{line}\n"),
                |comment| {
                    comment
                        .split_whitespace()
                        .map(|word| ["# ", word, "\n"].concat())
                        .collect::<String>()
                },
            )
        })
        .collect();
    assert_ne!(rewrapped, text);
    assert_eq!(
        manifest_comment_problems(&rewrapped, &declared),
        [] as [String; 0]
    );

    let misspelled = text.replacen("`sha2` for", "`shaX` for", 1);
    let swapped = text
        .replacen("`native/mod.rs`", "`first`", 1)
        .replacen("`native/fingerprint.rs`", "`native/mod.rs`", 1)
        .replacen("`first`", "`native/fingerprint.rs`", 1);
    for changed in [misspelled, swapped] {
        assert_ne!(changed, text);
        assert_ne!(
            manifest_comment_problems(&changed, &declared),
            [] as [String; 0]
        );
    }

    let native = Doc::open("src/native/mod.rs").head_doc();
    assert!(native.contains("TOML over JSON"), "{native}");
    let fingerprint = Doc::open("src/native/fingerprint.rs").doc_block_above("pub fn sha256_hex");
    for needle in ["SHA-256", "accidental damage", "non-cryptographic"] {
        assert!(fingerprint.contains(needle), "{needle}: {fingerprint}");
    }
}

fn sample_file() -> DesignFile {
    let schedule = ScheduleTable {
        gemcad_version: "GemCad 5.0".to_string(),
        gear_teeth: 96,
        gear_index_offset: 3.5,
        symmetry_order: 4,
        mirror: true,
        refractive_index: 1.62,
        headers: vec!["Round brilliant".to_string()],
        footnotes: vec!["Cut with care".to_string()],
        unknown: toml::Table::new(),
    };
    let tier = |name: &str, id: u64| {
        TierTable::new(name, NativeMeetConstraint::MeetExisting, Vec::new())
            .with_angle_deg(Some(40.0))
            .with_indices(Some(vec![0.0, 24.0]))
            .with_tier_id(Some(id))
    };
    DesignFile::new(
        PreformTable::new(NativePreformShape::Block, 1.0, 1.0, 2.0),
        MaterialTable::new(Some("Diamond".to_string()), None, Some(1.62)),
        schedule,
        Some(6.5),
        vec![tier("A", 0), tier("B", 1)],
    )
}

/// The top-level tables of a TOML text in the reverse order (each table keeps its own lines
/// and the entries of an array of tables keep their order).
fn reverse_top_level_tables(text: &str) -> String {
    let mut head = Vec::new();
    let mut groups: Vec<(String, Vec<&str>)> = Vec::new();
    for line in text.lines() {
        if line.starts_with('[') {
            let key = line
                .trim_matches(|c| c == '[' || c == ']')
                .split('.')
                .next()
                .unwrap_or("")
                .to_owned();
            if groups.last().is_none_or(|(last, _)| *last != key) {
                groups.push((key, Vec::new()));
            }
        }
        match groups.last_mut() {
            Some((_, lines)) => lines.push(line),
            None => head.push(line),
        }
    }
    let mut out = head.join("\n");
    out.push('\n');
    for (_, lines) in groups.iter().rev() {
        out.push_str(&lines.join("\n"));
        out.push('\n');
    }
    out
}

/// The key-order sentence names both orders, and nothing depends on which one a
/// text has: two texts of one design with the tables in different order read and write
/// the same.
#[test]
fn the_key_order_sentence_names_both_orders() {
    let native = Doc::open("src/native/mod.rs").head_doc();
    for needle in [
        "sorted by key",
        "`preserve_order`",
        "Nothing here depends on which of the two it is",
    ] {
        assert!(native.contains(needle), "{needle}: {native}");
    }
    let text = to_string(&sample_file()).expect("serializes");
    let reversed = reverse_top_level_tables(&text);
    assert_ne!(reversed, text, "the tables are in another order");
    let (a, b) = (parse(&text), parse(&reversed));
    let (a, b) = (a.expect("parses"), b.expect("the reordered text parses"));
    assert_eq!(a, b);
    assert_eq!(
        to_string(&a).expect("writes"),
        to_string(&b).expect("writes")
    );
}

/// The `.rs` files under `src`, as `/`-separated paths relative to `src` with their text,
/// without test files.
fn source_files() -> Vec<(String, String)> {
    fn walk(dir: &std::path::Path, root: &std::path::Path, found: &mut Vec<(String, String)>) {
        for entry in std::fs::read_dir(dir).expect("src lists").flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if path.is_dir() {
                if name != "tests" {
                    walk(&path, root, found);
                }
            } else if std::path::Path::new(&name)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("rs"))
                && !name.starts_with("tests")
            {
                let rel = path.strip_prefix(root).expect("under src");
                let rel = rel.to_string_lossy().replace('\\', "/");
                found.push((rel, std::fs::read_to_string(&path).expect("readable")));
            }
        }
    }
    let root = crate_root().join("src");
    let mut found = Vec::new();
    walk(&root, &root, &mut found);
    found
}

/// The encoding module's doc names the three readers, and exactly those three files use it.
#[test]
fn the_encoding_module_names_every_reader_that_uses_it() {
    let head = Doc::open("src/encoding.rs").head_doc();
    for reader in ["`.gem`", "`.gcs`", "`.asc`"] {
        assert!(head.contains(reader), "{reader}: {head}");
    }
    let mut users: Vec<String> = source_files()
        .into_iter()
        .filter(|(rel, text)| rel != "encoding.rs" && text.contains("crate::encoding::"))
        .map(|(rel, _)| rel)
        .collect();
    users.sort();
    assert_eq!(users, ["asc/decode.rs", "gcs/parse.rs", "gem/parse.rs"]);
}

/// The native module doc names the fingerprint helper and the helper exists.
#[test]
fn the_native_module_doc_names_the_fingerprint_helper() {
    let native = Doc::open("src/native/mod.rs").head_doc();
    assert!(native.contains("[`fingerprint`]"), "{native}");
    Doc::open("src/native/fingerprint.rs").require("pub fn sha256_hex");
}
