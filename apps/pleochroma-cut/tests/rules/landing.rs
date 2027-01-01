//! What a design that lands in the editor is read by: the reconstruction marker and the one-tier
//! sample schedule each have one home, and no shipped code takes the first header line as a
//! design's title. Nothing between a landing and what follows it is put off, and the History
//! panel copies no list of labels.

use pleochroma_cut_test_support::app_source::{production_sources, source, sources};
use pleochroma_rules::SourceText;

use super::hits;

/// The file that holds the sample schedule.
const SAMPLE_HOME: &str = "src/gui/batch/test_records.rs";

/// How the text of the one-tier sample schedule ends.
const SAMPLE_END: &str = "0.64991234 92 n 1 84";

#[test]
fn the_landing_doc_counts_its_points() {
    let file = source("src/gui/editor/landing.rs");
    // The module doc up to its first heading.
    let lines: Vec<String> = file
        .comments()
        .into_iter()
        .filter(|comment| comment.doc)
        .map(|comment| comment.text.trim().to_owned())
        .take_while(|line| !line.starts_with("# "))
        .collect();
    let text = pleochroma_rules::flat(&lines.join(" "));
    let number = text
        .split_once(" things follow:")
        .and_then(|(before, _)| before.rsplit(' ').next());
    assert_eq!(number, Some("Three"));
    let points = lines.iter().filter(|line| line.starts_with("- **")).count();
    assert_eq!(points, 3);
}

#[test]
fn the_marker_and_the_sample_schedule_stand_once() {
    let markers: Vec<String> = production_sources()
        .iter()
        .flat_map(|file| {
            let path = file.path().to_owned();
            file.literals()
                .into_iter()
                .filter(|literal| literal.text == "RECONSTRUCTED")
                .map(move |literal| format!("{path}:{}", literal.line))
        })
        .collect();
    assert_eq!(markers, Vec::<String>::new());

    let samples: Vec<String> = sources("src", "rs")
        .iter()
        .flat_map(|file| {
            let path = file.path().to_owned();
            file.literals()
                .into_iter()
                .filter(|literal| literal.text.trim().ends_with(SAMPLE_END))
                .map(move |_| path.clone())
        })
        .collect();
    assert_eq!(samples, [SAMPLE_HOME]);
}

#[test]
fn a_landing_starts_no_timer_of_its_own() {
    const RULE: &str = "landing_timer";
    const FORMS: [&str; 1] = ["Timer::single_shot("];
    for (text, expected) in [
        ("slint::Timer::single_shot(\n    Duration::ZERO, f);", 1),
        ("// Timer::single_shot(", 0),
    ] {
        let sample = SourceText::new("a.rs", text).unwrap_or_else(|| panic!("read sample"));
        assert_eq!(hits(RULE, &sample, &FORMS).len(), expected, "{text}");
    }

    let found: Vec<String> = [
        "src/gui/editor/landing.rs",
        "src/gui/editor/guide/launch.rs",
        "src/gui/editor/view/viewport.rs",
    ]
    .into_iter()
    .flat_map(|path| hits(RULE, &source(path), &FORMS))
    .map(|hit| format!("{}:{} {}", hit.path, hit.line, hit.text))
    .collect();
    assert_eq!(found, Vec::<String>::new());
}

#[test]
fn the_history_panel_copies_no_list_of_labels() {
    const RULE: &str = "history_copies";
    const FORMS: [&str; 2] = ["history_entries()", ".entries()"];
    for (text, expected) in [
        ("state.history_entries()", 1),
        ("state.history_entries_ref()", 0),
    ] {
        let sample = SourceText::new("a.rs", text).unwrap_or_else(|| panic!("read sample"));
        assert_eq!(hits(RULE, &sample, &FORMS).len(), expected, "{text}");
    }

    let found: Vec<String> = production_sources()
        .iter()
        .filter(|file| file.path().starts_with("src/gui/editor/history_panel/"))
        .flat_map(|file| hits(RULE, file, &FORMS))
        .map(|hit| format!("{}:{} {}", hit.path, hit.line, hit.text))
        .collect();
    assert_eq!(found, Vec::<String>::new());
}

#[test]
fn no_shipped_code_takes_the_first_header_as_the_title() {
    const RULE: &str = "first_header";
    const FORMS: [&str; 3] = ["headers.first()", "headers.split_first()", "headers[0]"];
    for (text, expected) in [
        ("design.meta.headers\n    .first()", 1),
        ("title_header(&meta.headers)", 0),
    ] {
        let sample = SourceText::new("a.rs", text).unwrap_or_else(|| panic!("read sample"));
        assert_eq!(hits(RULE, &sample, &FORMS).len(), expected, "{text}");
    }

    let found: Vec<String> = production_sources()
        .iter()
        .flat_map(|file| hits(RULE, file, &FORMS))
        .map(|hit| format!("{}:{} {}", hit.path, hit.line, hit.text))
        .collect();
    assert_eq!(found, Vec::<String>::new());
}
