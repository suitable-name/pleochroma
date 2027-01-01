//! File publication belongs to the shared writer.

use pleochroma_cut_test_support::app_source::{production_sources, sources};
use pleochroma_rules::{Breach, SourceText};

use super::{hits, known::assert_known, settle::spoken_body};

const OWN_FILE_WRITER: &str = "own_file_writer";
const WRITERS: &[&str] = &[
    "fs::hard_link(",
    "fs::rename(",
    "fs::write(",
    "File::create(",
    "File::create_new(",
    "create_new(true)",
    "NamedTempFile",
    "persist_noclobber(",
];

const ALLOWED: &[(&str, &str)] = &[
    ("src/publish/target.rs", "Moves the previous backup aside while replacing it."),
    ("src/bridge/remote/enroll.rs", "Creates private key files in a staged bundle."),
    ("src/bridge/export_thread/worker/final_picture.rs", "Writes a developer dump requested through an environment variable."),
    ("src/gui/tilt/video_export/ownership.rs", "The exclusively created marker is the lock."),
    ("src/settings/store/recovery.rs", "Creates a verified backup in place."),
    ("src/gui/rough_colour/wizard/report.rs", "Writes into a staged folder."),
    ("src/gui/render_jobs/script_export.rs", "Writes into a staged folder."),
];

fn writers(source: &SourceText) -> Vec<Breach> {
    hits(OWN_FILE_WRITER, source, WRITERS)
}

/// The reads of the variables that name the user's folders.
const FOLDER_VARIABLES: [&str; 3] = [
    "var_os(\"XDG_CONFIG_HOME\")",
    "var_os(\"APPDATA\")",
    "var_os(\"HOME\")",
];

/// How often `needle` stands in `code`, whatever its line breaks.
fn reads(code: &str, needle: &str) -> usize {
    let code: String = code.split_whitespace().collect();
    code.matches(needle).count()
}

#[test]
fn the_settings_module_reads_no_folder_variable_itself() {
    let sample = SourceText::new(
        "example.rs",
        "fn a() { std::env::var_os(\n\"HOME\"); }\n// std::env::var_os(\"HOME\")\n",
    )
    .expect("a Rust sample");
    assert_eq!(reads(&sample.code_and_strings(), FOLDER_VARIABLES[2]), 1);

    let files = sources("src/settings", "rs");
    for needle in FOLDER_VARIABLES {
        let total: usize = files
            .iter()
            .map(|source| reads(&source.code_and_strings(), needle))
            .sum();
        let in_the_reader: usize = files
            .iter()
            .filter(|source| source.path() == "src/settings/store.rs")
            .filter_map(|source| spoken_body(source, "fn platform_config_dir("))
            .map(|body| {
                assert!(body.contains("config_dir_from("), "{body}");
                reads(&body, needle)
            })
            .sum();
        assert!(total <= 1, "{needle} is read {total} times");
        assert_eq!(total, in_the_reader, "{needle} is read elsewhere");
    }
}

/// How often `source` asks whether a text starts with one of the export's failure sentences.
fn reads_the_words(source: &SourceText) -> usize {
    let code = source.code_and_strings();
    [
        concat!("starts_with(\"Couldnotpublish", "stilloutput"),
        concat!("starts_with(\"Couldnotcreate", "outputdirectory"),
    ]
    .into_iter()
    .map(|needle| reads(&code, needle))
    .sum()
}

#[test]
fn no_code_reads_the_words_of_an_export_failure() {
    let sample = SourceText::new(
        "example.rs",
        "fn a(m: &str) { m.starts_with(\n\"Could not create output directory\"); }\n",
    )
    .expect("a Rust sample");
    assert_eq!(reads_the_words(&sample), 1);

    let found: Vec<String> = production_sources()
        .iter()
        .filter(|source| reads_the_words(source) > 0)
        .map(|source| source.path().to_string())
        .collect();
    assert_eq!(found, [] as [String; 0]);
}

/// A video folder is given back at one place, at the end of a run of the dialog; the render
/// queue keeps its folders.
#[test]
fn the_folder_is_given_back_in_one_place() {
    let found: Vec<String> = production_sources()
        .iter()
        .filter(|source| {
            source.path().starts_with("src/gui/tilt/video_export/")
                || source.path().starts_with("src/gui/render_jobs/")
        })
        .flat_map(|source| hits("folder_release", source, &["folder.release("]))
        .map(|breach| breach.path)
        .collect();
    assert_eq!(found, ["src/gui/tilt/video_export/run.rs"]);
}

/// The frames of a video are written by the one writer that ships, so that the tests check it.
#[test]
fn no_writer_of_a_picture_exists_for_tests_only() {
    let files = sources("src/gui/tilt/video_export", "rs");
    let found: Vec<String> = files
        .iter()
        .filter(|source| {
            let path = source.path();
            !path.ends_with("/tests.rs") && !path.contains("/tests/")
        })
        .filter(|source| {
            let code = source.code();
            let outside_tests = code.split("mod tests {").next().unwrap_or_default();
            ["save_png_atomic", "PngEncoder::new("]
                .iter()
                .any(|form| outside_tests.contains(form))
        })
        .map(|source| source.path().to_string())
        .collect();
    assert!(files.len() > 10, "the video export was not read");
    assert_eq!(found, [] as [String; 0]);
}

#[test]
fn only_the_shared_writer_makes_hard_links() {
    let found: Vec<String> = production_sources()
        .iter()
        .flat_map(|source| hits(OWN_FILE_WRITER, source, &["fs::hard_link("]))
        .map(|breach| breach.to_string())
        .collect();
    assert!(
        found.is_empty(),
        "publish through crate::publish, never with a link of your own:\n{}",
        found.join("\n")
    );
}

#[test]
fn no_part_of_the_app_publishes_a_file_on_its_own() {
    let code = r#"
fn write() {
    fs::hard_link("source", "destination");
    fs::rename("old", "new");
    fs::write
        ("path", bytes);
    File::create("old");
    File::create_new("new");
    options.create_new(true);
    tempfile::NamedTempFile::new();
    stage.persist_noclobber("output");
    my_fs::rename("old", "new");
}
"#;
    let sample = SourceText::new("example.rs", code).expect("a Rust writer sample");
    let found = writers(&sample);
    assert_eq!(found.len(), WRITERS.len());
    assert_eq!(found.iter().filter(|hit| hit.text == "fs::write").count(), 1);
    assert!(!found.iter().any(|hit| hit.text.starts_with("my_fs::")));

    let examples = format!(
        "/* {code} */\nconst DOCUMENTED: &str = {code:?};\n#[cfg(test)]\nmod fixtures {{\n{code}\n}}"
    );
    let sample = SourceText::new("example.rs", &examples).expect("a Rust example of exempt text");
    assert_eq!(writers(&sample.without_test_items(&["ui-harness"])), [] as [Breach; 0]);

    let breaches: Vec<_> = production_sources().iter().flat_map(writers).collect();
    for &(path, reason) in ALLOWED {
        assert!(!reason.trim().is_empty(), "{path} needs a reason");
        assert!(breaches.iter().any(|hit| hit.path == path), "{path} no longer needs its allowance");
    }
    let rest: Vec<_> = breaches.into_iter()
        .filter(|hit| !ALLOWED.iter().any(|&(path, _)| hit.path == path))
        .collect();
    assert_known(OWN_FILE_WRITER, &rest);
}
