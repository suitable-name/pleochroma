//! Pins that the solving tutorials' docs and lesson texts call the feature Baseline: only the
//! identifiers, the lesson id and the test names that carry the "snapshot" spelling keep it.

use super::all_guides;
use crate::guide::StepField;

/// Names that keep their "snapshot" spelling.
///
/// They are the event constant and the event name it reports, the highlight target, the lesson
/// id, the two compare test names, and the snapshot module's paths and type.
const KEPT_NAMES: [&str; 9] = [
    "SNAPSHOT_TAKEN",
    "snapshot_taken",
    "snapshot_button",
    "solving-snapshot-compare",
    "the_snapshot_lesson_names_the_grading_tray_in_the_compare_window",
    "the_snapshot_lesson_can_be_played",
    "snapshot::{DesignSnapshot, compare_rows}",
    "snapshot::SnapshotOrigin",
    "DesignSnapshot",
];

/// Every line of `text` that still says "snapshot" once the kept names are taken out.
fn snapshot_lines(text: &str) -> Vec<String> {
    let mut rest = text.to_owned();
    for name in KEPT_NAMES {
        rest = rest.replace(name, "");
    }
    rest.lines()
        .filter(|line| line.to_ascii_lowercase().contains("snapshot"))
        .map(str::to_owned)
        .collect()
}

/// The module docs of the solving tutorials and of the compare tests, and every lesson text, say
/// Baseline; no prose uses the "Snapshot" wording.
#[test]
fn the_solving_docs_and_lessons_say_baseline() {
    let sources = [
        ("solving.rs", include_str!("../solving.rs")),
        ("mod.rs", include_str!("../mod.rs")),
        ("solving_tests/compare.rs", include_str!("compare.rs")),
    ];
    for (name, text) in sources {
        let found = snapshot_lines(text);
        assert!(found.is_empty(), "{name} still says Snapshot: {found:?}");
    }
    let mut guides = 0;
    for guide in all_guides() {
        guides += 1;
        for (what, text) in [
            ("title", guide.title.as_str()),
            ("summary", guide.summary.as_str()),
        ] {
            let found = snapshot_lines(text);
            assert!(
                found.is_empty(),
                "{} {what} still says Snapshot: {found:?}",
                guide.id
            );
        }
        for step in &guide.steps {
            for field in std::iter::once(StepField::Title).chain(step.fields()) {
                let found = snapshot_lines(step.text(field));
                assert!(
                    found.is_empty(),
                    "{} / {:?} {field:?} still says Snapshot: {found:?}",
                    guide.id,
                    step.title
                );
            }
        }
    }
    assert!(guides >= 20, "the solving tutorials were not all found");
}
