//! Every topic file of a scenario folder is joined to the list of its parent exactly once.

use pleochroma_cut_test_support::app_source::sources;
use pleochroma_rules::SourceText;

use super::Packed;

/// The head of a list of scenarios, packed like [`Packed`] packs it.
const LIST: &str = "fn scenarios()->Vec<Scenario>";

/// The topic files whose parent does not join their list exactly once, as
/// `{path}: joined {n} times by {parent}.rs`.
fn unjoined_topics(files: &[SourceText]) -> Vec<String> {
    let listed: Vec<(&str, String)> = files
        .iter()
        .map(|file| (file.path(), Packed::new(file).text))
        .filter(|(_, code)| code.contains(LIST))
        .collect();
    let mut found = Vec::new();
    for &(path, _) in &listed {
        let Some((folder, topic)) = path
            .strip_suffix(".rs")
            .and_then(|stem| stem.rsplit_once('/'))
        else {
            continue;
        };
        let parent = format!("{folder}.rs");
        let Some((_, code)) = listed.iter().find(|(candidate, _)| *candidate == parent) else {
            continue;
        };
        let call = format!("{topic}::scenarios()");
        let times = code
            .match_indices(&call)
            .filter(|&(at, _)| !code[..at].ends_with(super::name_character))
            .count();
        if times != 1 {
            found.push(format!("{path}: joined {times} times by {parent}"));
        }
    }
    found
}

#[test]
fn every_topic_file_of_scenarios_is_joined_once() {
    const TOPIC: &str = "pub(super) fn scenarios() -> Vec<Scenario> { Vec::new() }";
    let file = |path: &str, text: &str| SourceText::new(path, text).expect("a Rust source sample");
    let parent = |body: &str| format!("fn scenarios() -> Vec<Scenario> {{ {body} }}");
    let joined = |times: usize| vec![format!("tests/a/b.rs: joined {times} times by tests/a.rs")];
    let cases = [
        (parent("let mut all = b::scenarios(); all"), Vec::new()),
        (parent("Vec::new()"), joined(0)),
        (parent("web::scenarios() // b::scenarios()\n"), joined(0)),
        (parent("let mut all = b::scenarios(); all.extend(b::scenarios()); all"), joined(2)),
        ("fn other() { b::scenarios(); }".to_owned(), Vec::new()),
    ];
    for (text, expected) in cases {
        let files = [file("tests/a.rs", &text), file("tests/a/b.rs", TOPIC)];
        assert_eq!(unjoined_topics(&files), expected, "{text}");
    }
    let without_list = [
        file("tests/a.rs", &parent("Vec::new()")),
        file("tests/a/b.rs", "fn run() {}"),
    ];
    assert_eq!(unjoined_topics(&without_list), [] as [String; 0]);
    assert_eq!(unjoined_topics(&[file("tests/a/b.rs", TOPIC)]), [] as [String; 0]);

    let tree = sources("tests/ui_harness/scenarios", "rs");
    for topic in [
        "exports/tilt_video.rs",
        "exports/tilt_chart.rs",
        "exports/script_export.rs",
        "journeys/cutting_table.rs",
        "files/export_opens.rs",
        "files/restore.rs",
        "files/dialogs.rs",
    ] {
        let path = format!("tests/ui_harness/scenarios/{topic}");
        assert!(tree.iter().any(|file| file.path() == path), "{path} is missing");
    }
    assert_eq!(unjoined_topics(&tree), [] as [String; 0]);
}
