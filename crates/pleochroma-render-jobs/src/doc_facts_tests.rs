//! Tests that pin facts the crate's documentation and comments state.

const LIB: &str = include_str!("lib.rs");
const JOB: &str = include_str!("job.rs");
const EDIT: &str = include_str!("edit.rs");
const MANIFEST: &str = include_str!("../Cargo.toml");

/// The doc comment lines (without the `///` marker) directly above `anchor`'s line.
fn doc_above(source: &str, anchor: &str) -> String {
    let lines: Vec<&str> = source.lines().collect();
    let at = lines
        .iter()
        .position(|line| line.contains(anchor))
        .unwrap_or_else(|| panic!("`{anchor}` is not in the source"));
    let mut doc = Vec::new();
    for line in lines[..at].iter().rev() {
        let line = line.trim();
        if let Some(text) = line.strip_prefix("///") {
            doc.push(text.trim().to_string());
        } else if !line.starts_with("#[") {
            break;
        }
    }
    doc.reverse();
    doc.join(" ")
}

/// the crate doc names every public module lib.rs declares (the private helper modules
/// are not part of the published docs, so the doc does not list them).
#[test]
fn the_crate_doc_lists_every_public_module() {
    let crate_doc: String = LIB
        .lines()
        .filter(|line| line.starts_with("//!"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut previous = "";
    let mut declared = 0;
    for line in LIB.lines().map(str::trim) {
        let name = line
            .strip_prefix("pub mod ")
            .and_then(|rest| rest.strip_suffix(';'));
        let is_test_module = previous == "#[cfg(test)]";
        if let (Some(name), false) = (name, is_test_module) {
            declared += 1;
            assert!(
                crate_doc.contains(&format!("`{name}`")),
                "the crate doc does not list the module `{name}`"
            );
        }
        previous = line;
    }
    assert!(declared >= 9, "only {declared} modules found in lib.rs");
}

/// the test modules of the job are wired as plain `mod` files, not through `#[path]`.
#[test]
fn the_job_tests_are_not_wired_through_a_path_attribute() {
    assert!(!JOB.contains("#[path"));
    assert!(!LIB.contains("#[path"));
    assert!(!EDIT.contains("#[path"));
}

/// every public field of `OpticalDiagnosticOptions` has a doc comment.
#[test]
fn every_optical_diagnostic_option_field_is_documented() {
    let start = JOB
        .find("pub struct OpticalDiagnosticOptions {")
        .expect("the struct exists");
    let rest = &JOB[start..];
    let body = &rest[..rest.find("\n}").expect("the struct ends")];
    let lines: Vec<&str> = body.lines().map(str::trim).collect();
    let mut fields = 0;
    for (at, line) in lines.iter().enumerate() {
        if !line.starts_with("pub ") || line.starts_with("pub struct") {
            continue;
        }
        fields += 1;
        let documented = lines[..at]
            .iter()
            .rev()
            .find(|above| !above.starts_with("#["))
            .is_some_and(|above| above.starts_with("///"));
        assert!(documented, "the field `{line}` has no doc comment");
    }
    assert_eq!(fields, 6);
}

/// the optical model version comment names the test that keeps it equal to the renderer's.
#[test]
fn the_optical_model_version_comment_names_its_pinning_test() {
    let doc = doc_above(JOB, "pub const SUPPORTED_OPTICAL_MODEL_VERSION");
    assert!(
        doc.contains("diagnostic_presentation_survives_the_job_file"),
        "{doc}"
    );
    assert!(
        doc.contains("apps/pleochroma-cut/src/gui/render_jobs/ui_tests.rs"),
        "{doc}"
    );
    let app_tests = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../apps/pleochroma-cut/src/gui/render_jobs/ui_tests.rs");
    let text = std::fs::read_to_string(&app_tests).unwrap_or_else(|error| {
        panic!(
            "the app test file {} is missing or moved: {error}",
            app_tests.display()
        )
    });
    assert!(
        text.contains("fn diagnostic_presentation_survives_the_job_file"),
        "the named test does not exist"
    );
}

/// the token's random keys are per thread, not per process.
#[test]
fn the_token_comment_says_per_thread() {
    let doc = doc_above(JOB, "pub fn new_job_token");
    assert!(doc.contains("for each thread"), "{doc}");
    assert!(
        !doc.contains("per-process") && !doc.contains("per process"),
        "{doc}"
    );
}

/// the first line of edit.rs fits 100 characters, and the module is not said to edit
/// only queued jobs (every state but `Running` can be edited).
#[test]
fn the_edit_module_headline_is_short_and_true() {
    let first = EDIT.lines().next().expect("edit.rs is not empty");
    assert!(first.chars().count() <= 100, "{first}");
    assert!(!first.contains("queued"), "{first}");
}

/// The lines of the table `[name]` of a manifest that are not comments or blank.
fn table_lines<'a>(manifest: &'a str, name: &str) -> Vec<&'a str> {
    let header = format!("[{name}]");
    manifest
        .lines()
        .map(str::trim)
        .skip_while(|line| *line != header)
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect()
}

/// The manifest at `relative` to this crate.
fn neighbor_manifest(relative: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(relative);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{} cannot be read: {error}", path.display()))
}

/// without the feature `files` this crate has no dependency, and the browser's crates
/// never turn it on. Fails if a dependency stops being optional, or web-core takes the default
/// features.
#[test]
fn the_browser_gets_the_rules_without_any_dependency() {
    let dependencies = table_lines(MANIFEST, "dependencies");
    assert_eq!(dependencies.len(), 4, "{dependencies:?}");
    for line in dependencies {
        assert!(line.contains("optional = true"), "{line}");
    }

    let web_core = neighbor_manifest("../pleochroma-web-core/Cargo.toml");
    let taken: Vec<&str> = web_core
        .lines()
        .filter(|line| line.contains("pleochroma-render-jobs"))
        .collect();
    assert_eq!(taken.len(), 1, "{taken:?}");
    assert!(
        taken[0].contains("default-features = false"),
        "{}",
        taken[0]
    );
    assert!(!taken[0].contains("files"), "{}", taken[0]);

    // The page may name the crate itself (for the row and command types), on the same terms.
    let web_app = neighbor_manifest("../../apps/pleochroma-web/Cargo.toml");
    // Only the declarations (the wasm and the native one) carry the terms: a feature list that
    // names `dep:pleochroma-render-jobs` turns that declaration on as it is written.
    let declared: Vec<&str> = web_app
        .lines()
        .filter(|line| line.starts_with("pleochroma-render-jobs ="))
        .collect();
    assert_eq!(declared.len(), 2, "{declared:?}");
    for line in declared {
        assert!(line.contains("default-features = false"), "{line}");
        assert!(!line.contains("files"), "{line}");
    }

    // No feature of either browser crate turns a feature of this crate on.
    for manifest in [&web_core, &web_app] {
        for spelled in ["pleochroma-render-jobs/", "pleochroma-render-jobs?/"] {
            assert!(!manifest.contains(spelled), "{spelled}");
        }
    }
}

/// the manifest has no two blank lines in a row.
#[test]
fn the_manifest_has_no_double_blank_line() {
    let mut blank_run = 0;
    for line in MANIFEST.lines() {
        if line.trim().is_empty() {
            blank_run += 1;
            assert!(blank_run < 2, "two blank lines in Cargo.toml");
        } else {
            blank_run = 0;
        }
    }
}
